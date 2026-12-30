#!/usr/bin/env php
<?php
// UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//
//   php spp-proxy.php LISTEN TRACKER
//   php spp-proxy.php 0.0.0.0:6969 127.0.0.1:16969
//   php spp-proxy.php [::]:6969 [::1]:16969
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// PHP 8.0 or newer, built-in stream functions only. With the sockets extension it also raises
// the socket buffer sizes. Importable: spp_header() and spp_parse() build and read the header.

declare(strict_types=1);

const SPP_MAGIC = "\x56\xEC";
const SPP_HEADER_SIZE = 38;
const SPP_MAPPED_PREFIX = "\0\0\0\0\0\0\0\0\0\0\xff\xff";
// Every client's replies come in on one socket: the default buffer overflows in a burst. The
// kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
const SPP_BUFFER_SIZE = 32 << 20;

/** The 16 bytes of an address; IPv4 is written IPv4-mapped (::ffff:a.b.c.d). */
function spp_address_bytes(string $ip): string
{
    $packed = inet_pton(explode('%', $ip, 2)[0]);
    if ($packed === false) {
        throw new InvalidArgumentException("not an IP address: $ip");
    }
    return strlen($packed) === 4 ? SPP_MAPPED_PREFIX . $packed : $packed;
}

/** The SPP header for a client at $clientIp:$clientPort reaching the proxy at $proxyIp:$proxyPort. */
function spp_header(string $clientIp, int $clientPort, string $proxyIp, int $proxyPort): string
{
    return SPP_MAGIC . spp_address_bytes($clientIp) . spp_address_bytes($proxyIp) . pack('nn', $clientPort, $proxyPort);
}

/**
 * [client IP, client port, payload] of a datagram with an SPP header, else null. The IP is IPv4
 * text for an IPv4-mapped address when $ipv4 is true, IPv6 text otherwise.
 */
function spp_parse(string $datagram, bool $ipv4): ?array
{
    if (strlen($datagram) < SPP_HEADER_SIZE || substr($datagram, 0, 2) !== SPP_MAGIC) {
        return null;
    }
    $raw = substr($datagram, 2, 16);
    $mapped = str_starts_with($raw, SPP_MAPPED_PREFIX);
    if ($ipv4 && !$mapped) {
        return null;
    }
    $ip = inet_ntop($ipv4 ? substr($raw, 12) : $raw);
    return [$ip, unpack('n', $datagram, 34)[1], substr($datagram, SPP_HEADER_SIZE)];
}

/** "host:port" or "[v6]:port" to [host, port]. */
function spp_split_address(string $text): array
{
    $i = strrpos($text, ':');
    return [trim(substr($text, 0, $i), '[]'), (int) substr($text, $i + 1)];
}

function spp_join_address(string $ip, int $port): string
{
    return str_contains($ip, ':') ? "[$ip]:$port" : "$ip:$port";
}

function spp_run(string $listen, string $tracker): void
{
    [$listenHost, $listenPort] = spp_split_address($listen);
    [$trackerHost, $trackerPort] = spp_split_address($tracker);
    $downstream = stream_socket_server('udp://' . spp_join_address($listenHost, $listenPort), $errno, $error, STREAM_SERVER_BIND);
    if ($downstream === false) {
        fwrite(STDERR, "cannot listen on $listen: $error\n");
        exit(1);
    }
    $upstream = stream_socket_client('udp://' . spp_join_address($trackerHost, $trackerPort), $errno, $error);
    if ($upstream === false) {
        fwrite(STDERR, "cannot reach the tracker at $tracker: $error\n");
        exit(1);
    }
    foreach ([$downstream, $upstream] as $stream) {
        stream_set_blocking($stream, false);
        if (function_exists('socket_import_stream')) {
            $socket = socket_import_stream($stream);
            @socket_set_option($socket, SOL_SOCKET, SO_RCVBUF, SPP_BUFFER_SIZE);
            @socket_set_option($socket, SOL_SOCKET, SO_SNDBUF, SPP_BUFFER_SIZE);
        }
    }
    [$proxyIp, $proxyPort] = spp_split_address(stream_socket_get_name($downstream, false));
    $ipv4 = !str_contains($proxyIp, ':');
    fwrite(STDERR, 'SPP proxy: ' . spp_join_address($proxyIp, $proxyPort) . " -> $tracker\n");

    while (true) {
        $read = [$downstream, $upstream];
        $write = $except = null;
        if (@stream_select($read, $write, $except, null) === false) {
            continue;
        }
        // Each socket is read until it is empty, at most 64 datagrams a round so a flood on one
        // side cannot starve the other. A failed read or send (the tracker down, a client gone)
        // is not a reason to stop.
        if (in_array($downstream, $read, true)) {
            for ($i = 0; $i < 64 && ($data = @stream_socket_recvfrom($downstream, 65535, 0, $peer)) !== false && $data !== ''; $i++) {
                [$clientIp, $clientPort] = spp_split_address($peer);
                @stream_socket_sendto($upstream, spp_header($clientIp, $clientPort, $proxyIp, $proxyPort) . $data);
            }
        }
        if (in_array($upstream, $read, true)) {
            for ($i = 0; $i < 64 && ($data = @stream_socket_recvfrom($upstream, 65535)) !== false && $data !== ''; $i++) {
                $reply = spp_parse($data, $ipv4);
                if ($reply === null) {
                    fwrite(STDERR, "reply without an SPP header: is simple_proxy_protocol on?\n");
                    continue;
                }
                @stream_socket_sendto($downstream, $reply[2], 0, spp_join_address($reply[0], $reply[1]));
            }
        }
    }
}

if (PHP_SAPI === 'cli' && isset($argv[0]) && realpath($argv[0]) === __FILE__) {
    if ($argc !== 3) {
        fwrite(STDERR, "usage: php spp-proxy.php LISTEN TRACKER    e.g. php spp-proxy.php 0.0.0.0:6969 127.0.0.1:16969\n");
        exit(2);
    }
    spp_run($argv[1], $argv[2]);
}
