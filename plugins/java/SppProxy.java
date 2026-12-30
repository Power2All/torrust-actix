// UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//
//   java SppProxy.java LISTEN TRACKER          (Java 11 or newer runs the source file directly)
//   javac SppProxy.java && java SppProxy LISTEN TRACKER     (Java 8)
//   java SppProxy.java 0.0.0.0:6969 127.0.0.1:16969
//   java SppProxy.java [::]:6969 [::1]:16969
//   java SppProxy.java --self-test
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// Java 8 or newer, standard library only. header() and parse() build and read the header for
// other Java code.

import java.io.IOException;
import java.net.DatagramPacket;
import java.net.DatagramSocket;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.UnknownHostException;
import java.util.Arrays;

public final class SppProxy {
    static final int MAGIC = 0x56EC;
    static final int HEADER_SIZE = 38;
    // Every client's replies come in on one socket: the default buffer overflows in a burst. The
    // kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
    static final int BUFFER_SIZE = 32 << 20;

    private SppProxy() {
    }

    /** Writes the 16 bytes of an address at b[at]; IPv4 is written IPv4-mapped (::ffff:a.b.c.d). */
    static void putAddress(byte[] b, int at, InetAddress address) {
        byte[] raw = address.getAddress();
        if (raw.length == 4) {
            Arrays.fill(b, at, at + 10, (byte) 0);
            b[at + 10] = (byte) 0xff;
            b[at + 11] = (byte) 0xff;
            System.arraycopy(raw, 0, b, at + 12, 4);
        } else {
            System.arraycopy(raw, 0, b, at, 16);
        }
    }

    static void putPort(byte[] b, int at, int port) {
        b[at] = (byte) (port >> 8);
        b[at + 1] = (byte) port;
    }

    /**
     * Writes the SPP header for client, reaching the proxy at proxy, into b[0..HEADER_SIZE]: magic,
     * client address, proxy address, client port, proxy port, in network byte order.
     */
    static void header(byte[] b, InetSocketAddress client, InetSocketAddress proxy) {
        putPort(b, 0, MAGIC);
        putAddress(b, 2, client.getAddress());
        putAddress(b, 18, proxy.getAddress());
        putPort(b, 34, client.getPort());
        putPort(b, 36, proxy.getPort());
    }

    /** The client a reply of length bytes is for, or null without a header. */
    static InetSocketAddress parse(byte[] b, int length) {
        if (length < HEADER_SIZE || (b[0] & 0xff) != 0x56 || (b[1] & 0xff) != 0xEC) {
            return null;
        }
        try {
            // An IPv4-mapped address comes back as an Inet4Address.
            InetAddress address = InetAddress.getByAddress(Arrays.copyOfRange(b, 2, 18));
            return new InetSocketAddress(address, ((b[34] & 0xff) << 8) | (b[35] & 0xff));
        } catch (UnknownHostException e) {
            return null;
        }
    }

    /** "host:port" or "[v6]:port". */
    static InetSocketAddress address(String text) {
        int i = text.lastIndexOf(':');
        String host = text.substring(0, i).replaceAll("^\\[|\\]$", "");
        return new InetSocketAddress(host, Integer.parseInt(text.substring(i + 1)));
    }

    static String text(InetSocketAddress a) {
        String host = a.getAddress().getHostAddress();
        return (host.contains(":") ? "[" + host + "]" : host) + ":" + a.getPort();
    }

    static void run(InetSocketAddress listen, InetSocketAddress tracker) throws IOException {
        final DatagramSocket downstream = new DatagramSocket(listen);
        final DatagramSocket upstream = new DatagramSocket();
        upstream.connect(tracker);
        for (DatagramSocket socket : new DatagramSocket[] {downstream, upstream}) {
            socket.setReceiveBufferSize(BUFFER_SIZE);
            socket.setSendBufferSize(BUFFER_SIZE);
        }
        final InetSocketAddress proxy = (InetSocketAddress) downstream.getLocalSocketAddress();
        System.err.println("SPP proxy: " + text(proxy) + " -> " + text(tracker));

        // Replies: to the client named in the header the tracker echoes.
        Thread replies = new Thread(() -> {
            byte[] buf = new byte[65535];
            DatagramPacket in = new DatagramPacket(buf, buf.length);
            while (true) {
                try {
                    in.setLength(buf.length);
                    upstream.receive(in);
                    InetSocketAddress client = parse(buf, in.getLength());
                    if (client == null) {
                        System.err.println("reply without an SPP header: is simple_proxy_protocol on?");
                        continue;
                    }
                    downstream.send(new DatagramPacket(buf, HEADER_SIZE, in.getLength() - HEADER_SIZE, client));
                } catch (IOException | RuntimeException e) {
                    // The tracker was down for an earlier datagram, or a client is gone, or the
                    // client's address family cannot be sent to (IPv6 on an IPv4-only JVM).
                }
            }
        }, "spp-replies");
        replies.setDaemon(true);
        replies.start();

        // Requests: read in right after the header, so nothing is copied.
        byte[] buf = new byte[HEADER_SIZE + 65535];
        DatagramPacket in = new DatagramPacket(buf, HEADER_SIZE, 65535);
        DatagramPacket out = new DatagramPacket(buf, 0);
        while (true) {
            try {
                in.setData(buf, HEADER_SIZE, 65535);
                downstream.receive(in);
                header(buf, (InetSocketAddress) in.getSocketAddress(), proxy);
                out.setData(buf, 0, HEADER_SIZE + in.getLength());
                upstream.send(out);
            } catch (IOException e) {
                // The tracker was down: the request is lost, as a datagram can be.
            }
        }
    }

    static String hex(byte[] b, int from, int to) {
        StringBuilder s = new StringBuilder();
        for (int i = from; i < to; i++) {
            s.append(String.format("%02x", b[i] & 0xff));
        }
        return s.toString();
    }

    static void check(boolean ok, String what) {
        if (!ok) {
            throw new AssertionError(what);
        }
    }

    static void selfTest() {
        byte[] b = new byte[HEADER_SIZE + 5];
        header(b, address("10.0.0.1:51413"), address("192.0.2.7:6969"));
        check(hex(b, 0, HEADER_SIZE).equals("56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39"), "header layout");
        System.arraycopy("reply".getBytes(), 0, b, HEADER_SIZE, 5);
        InetSocketAddress client = parse(b, b.length);
        check(client != null && client.getAddress().getHostAddress().equals("10.0.0.1") && client.getPort() == 51413, "parse IPv4");
        header(b, address("[2001:db8::1]:1"), address("[::1]:2"));
        check(hex(b, 2, 18).equals("20010db8000000000000000000000001"), "IPv6 address");
        client = parse(b, HEADER_SIZE);
        check(client != null && client.getAddress().getHostAddress().equals("2001:db8:0:0:0:0:0:1"), "parse IPv6");
        check(parse(new byte[44], 44) == null, "a datagram without header");
        check(parse(new byte[] {0x56, (byte) 0xEC}, 2) == null, "a short datagram");
        System.out.println("all checks ok");
    }

    public static void main(String[] args) throws IOException {
        if (args.length == 1 && args[0].equals("--self-test")) {
            selfTest();
            return;
        }
        if (args.length != 2) {
            System.err.println("usage: java SppProxy.java LISTEN TRACKER    e.g. java SppProxy.java 0.0.0.0:6969 127.0.0.1:16969");
            System.exit(2);
        }
        run(address(args[0]), address(args[1]));
    }
}
