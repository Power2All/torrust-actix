#!/usr/bin/env ruby
# frozen_string_literal: true

# UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
#
#   ruby spp_proxy.rb LISTEN TRACKER
#   ruby spp_proxy.rb 0.0.0.0:6969 127.0.0.1:16969
#   ruby spp_proxy.rb [::]:6969 [::1]:16969
#
# Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
# tracker sees the client's real address. The tracker sends the same header back on its reply
# (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
# from it, removes it and passes the reply on. One socket to the tracker serves every client.
#
# Standard library only. Importable: SppProxy.header and SppProxy.parse build and read the header.

require 'ipaddr'
require 'socket'

module SppProxy
  MAGIC = "\x56\xEC".b.freeze
  HEADER_SIZE = 38
  MAPPED_PREFIX = ("\0" * 10 + "\xff\xff").b.freeze
  # Every client's replies come in on one socket: the default buffer overflows in a burst. The
  # kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
  BUFFER_SIZE = 32 << 20

  module_function

  # The 16 bytes of an address; IPv4 is written IPv4-mapped (::ffff:a.b.c.d).
  def address_bytes(ip)
    address = IPAddr.new(ip.split('%', 2).first)
    (address.ipv4? ? address.ipv4_mapped : address).hton
  end

  # The SPP header for a client at client_ip:client_port reaching the proxy at proxy_ip:proxy_port:
  # magic, client address, proxy address, client port, proxy port, in network byte order.
  def header(client_ip, client_port, proxy_ip, proxy_port)
    MAGIC + address_bytes(client_ip) + address_bytes(proxy_ip) + [client_port, proxy_port].pack('nn')
  end

  # [client IP, client port, payload] of a datagram with an SPP header, else nil. The IP is IPv4
  # text for an IPv4-mapped address when ipv4 is true, IPv6 text otherwise.
  def parse(datagram, ipv4)
    return nil if datagram.bytesize < HEADER_SIZE || datagram.byteslice(0, 2) != MAGIC

    address = IPAddr.new_ntoh(datagram.byteslice(2, 16))
    if ipv4
      return nil unless address.ipv4_mapped?

      address = address.native
    end
    [address.to_s, datagram.byteslice(34, 2).unpack1('n'), datagram.byteslice(HEADER_SIZE..)]
  end

  # "host:port" or "[v6]:port" to [host, port].
  def split_address(text)
    host, _, port = text.rpartition(':')
    [host.delete('[]'), Integer(port)]
  end

  def join_address(host, port)
    host.include?(':') ? "[#{host}]:#{port}" : "#{host}:#{port}"
  end

  def family(host)
    host.include?(':') ? Socket::AF_INET6 : Socket::AF_INET
  end

  # The 16 address bytes of a packed sockaddr (sockaddr_in and sockaddr_in6 keep the address at
  # the same offsets on every platform), IPv4-mapped for IPv4.
  def sockaddr_address(addrinfo)
    sockaddr = addrinfo.to_sockaddr
    addrinfo.ipv4? ? MAPPED_PREFIX + sockaddr.byteslice(4, 4) : sockaddr.byteslice(8, 16)
  end

  # The client sockaddr a reply goes to, or nil without a header.
  def reply_sockaddr(datagram, ipv4)
    return nil if datagram.bytesize < HEADER_SIZE || datagram.byteslice(0, 2) != MAGIC

    raw = datagram.byteslice(2, 16)
    port = datagram.byteslice(34, 2).unpack1('n')
    if ipv4
      return nil unless raw.start_with?(MAPPED_PREFIX)

      Socket.sockaddr_in(port, raw.byteslice(12, 4).unpack('C4').join('.'))
    else
      Socket.sockaddr_in(port, IPAddr.new_ntoh(raw).to_s)
    end
  end

  def run(listen, tracker)
    listen_host, listen_port = split_address(listen)
    tracker_host, tracker_port = split_address(tracker)
    downstream = Socket.new(family(listen_host), Socket::SOCK_DGRAM)
    downstream.bind(Socket.sockaddr_in(listen_port, listen_host))
    upstream = UDPSocket.new(family(tracker_host))
    upstream.connect(tracker_host, tracker_port)
    [downstream, upstream].each do |socket|
      socket.setsockopt(Socket::SOL_SOCKET, Socket::SO_RCVBUF, BUFFER_SIZE)
      socket.setsockopt(Socket::SOL_SOCKET, Socket::SO_SNDBUF, BUFFER_SIZE)
    end
    proxy = downstream.local_address
    ipv4 = proxy.ipv4?
    # The header's proxy address and port never change.
    proxy_address = sockaddr_address(proxy)
    proxy_port = [proxy.ip_port].pack('n')
    warn "SPP proxy: #{join_address(proxy.ip_address, proxy.ip_port)} -> #{join_address(tracker_host, tracker_port)}"

    # Replies: to the client named in the header the tracker echoes.
    Thread.new do
      loop do
        datagram = upstream.recv(65_535)
        client = reply_sockaddr(datagram, ipv4)
        if client.nil?
          warn 'reply without an SPP header: is simple_proxy_protocol on?'
          next
        end
        downstream.send(datagram.byteslice(HEADER_SIZE..), 0, client)
      rescue SystemCallError
        # The tracker was down for an earlier datagram, or a client is gone.
      end
    end

    loop do
      data, client = downstream.recvfrom(65_535)
      client_port = client.to_sockaddr.byteslice(2, 2) # in network byte order already
      upstream.send(MAGIC + sockaddr_address(client) + proxy_address + client_port + proxy_port + data, 0)
    rescue SystemCallError
      # The tracker was down: the request is lost, as a datagram can be.
    end
  end
end

if __FILE__ == $PROGRAM_NAME
  unless ARGV.size == 2
    abort 'usage: ruby spp_proxy.rb LISTEN TRACKER    e.g. ruby spp_proxy.rb 0.0.0.0:6969 127.0.0.1:16969'
  end
  begin
    SppProxy.run(ARGV[0], ARGV[1])
  rescue Interrupt
    exit 0
  end
end
