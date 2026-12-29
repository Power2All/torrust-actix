// UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//
//   dotnet run SppProxy.cs -- LISTEN TRACKER
//   dotnet run SppProxy.cs -- 0.0.0.0:6969 127.0.0.1:16969
//   dotnet run SppProxy.cs -- [::]:6969 [::1]:16969
//   dotnet run SppProxy.cs -- --self-test
//   dotnet publish SppProxy.cs        (a standalone binary)
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// .NET 10 or newer (it runs a single .cs file), base library only. Spp.Header() and Spp.Parse()
// build and read the header for other C# code.

using System.Buffers.Binary;
using System.Net;
using System.Net.Sockets;

if (args is ["--self-test"])
{
    Spp.SelfTest();
    return 0;
}
if (args.Length != 2 || !IPEndPoint.TryParse(args[0], out var listen) || !IPEndPoint.TryParse(args[1], out var tracker))
{
    Console.Error.WriteLine("usage: dotnet run SppProxy.cs -- LISTEN TRACKER    e.g. dotnet run SppProxy.cs -- 0.0.0.0:6969 127.0.0.1:16969");
    return 2;
}
Spp.Run(listen, tracker);
return 0;

static class Spp
{
    const ushort Magic = 0x56EC;
    public const int HeaderSize = 38;
    // Every client's replies come in on one socket: the default buffer overflows in a burst. The
    // kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
    const int BufferSize = 32 << 20;

    /// <summary>Writes the SPP header for client, reaching the proxy at proxy, into b[..HeaderSize]:
    /// magic, client address, proxy address, client port, proxy port, in network byte order. IPv4
    /// addresses are written IPv4-mapped (::ffff:a.b.c.d).</summary>
    public static void Header(Span<byte> b, IPEndPoint client, IPEndPoint proxy)
    {
        BinaryPrimitives.WriteUInt16BigEndian(b, Magic);
        client.Address.MapToIPv6().TryWriteBytes(b[2..18], out _);
        proxy.Address.MapToIPv6().TryWriteBytes(b[18..34], out _);
        BinaryPrimitives.WriteUInt16BigEndian(b[34..], (ushort)client.Port);
        BinaryPrimitives.WriteUInt16BigEndian(b[36..], (ushort)proxy.Port);
    }

    /// <summary>The client a reply is for, or null without a header. With ipv4, an IPv4-mapped
    /// address comes back as IPv4, and any other address as null.</summary>
    public static IPEndPoint? Parse(ReadOnlySpan<byte> b, bool ipv4)
    {
        if (b.Length < HeaderSize || BinaryPrimitives.ReadUInt16BigEndian(b) != Magic)
        {
            return null;
        }
        var address = new IPAddress(b[2..18]);
        if (ipv4)
        {
            if (!address.IsIPv4MappedToIPv6)
            {
                return null;
            }
            address = address.MapToIPv4();
        }
        return new IPEndPoint(address, BinaryPrimitives.ReadUInt16BigEndian(b[34..]));
    }

    public static void Run(IPEndPoint listen, IPEndPoint tracker)
    {
        var downstream = new Socket(listen.AddressFamily, SocketType.Dgram, ProtocolType.Udp);
        if (listen.Address.Equals(IPAddress.IPv6Any))
        {
            downstream.DualMode = true; // [::] takes IPv4 clients too, as on the other proxies.
        }
        downstream.Bind(listen);
        var upstream = new Socket(tracker.AddressFamily, SocketType.Dgram, ProtocolType.Udp);
        upstream.Connect(tracker);
        foreach (var socket in new[] { downstream, upstream })
        {
            socket.ReceiveBufferSize = BufferSize;
            socket.SendBufferSize = BufferSize;
        }
        var proxy = (IPEndPoint)downstream.LocalEndPoint!;
        var ipv4 = proxy.AddressFamily == AddressFamily.InterNetwork;
        Console.Error.WriteLine($"SPP proxy: {proxy} -> {tracker}");

        // Replies: to the client named in the header the tracker echoes.
        new Thread(() =>
        {
            var buf = new byte[65535];
            while (true)
            {
                try
                {
                    var n = upstream.Receive(buf);
                    var client = Parse(buf.AsSpan(0, n), ipv4);
                    if (client is null)
                    {
                        Console.Error.WriteLine("reply without an SPP header: is simple_proxy_protocol on?");
                        continue;
                    }
                    downstream.SendTo(buf.AsSpan(HeaderSize, n - HeaderSize), client);
                }
                catch (SocketException)
                {
                    // The tracker was down for an earlier datagram, or a client is gone.
                }
            }
        }) { IsBackground = true, Name = "spp-replies" }.Start();

        // Requests: read in right after the header, so nothing is copied.
        var request = new byte[HeaderSize + 65535];
        EndPoint from = new IPEndPoint(ipv4 ? IPAddress.Any : IPAddress.IPv6Any, 0);
        while (true)
        {
            try
            {
                var n = downstream.ReceiveFrom(request, HeaderSize, 65535, SocketFlags.None, ref from);
                Header(request, (IPEndPoint)from, proxy);
                upstream.Send(request.AsSpan(0, HeaderSize + n));
            }
            catch (SocketException)
            {
                // The tracker was down (on Windows, also a client gone): the request is lost, as
                // a datagram can be.
            }
        }
    }

    static void Check(bool ok, string what)
    {
        if (!ok)
        {
            throw new Exception($"FAIL {what}");
        }
    }

    public static void SelfTest()
    {
        var b = new byte[HeaderSize + 5];
        Header(b, IPEndPoint.Parse("10.0.0.1:51413"), IPEndPoint.Parse("192.0.2.7:6969"));
        Check(Convert.ToHexStringLower(b, 0, HeaderSize) == "56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39", "header layout");
        "reply"u8.CopyTo(b.AsSpan(HeaderSize));
        Check(Parse(b, true) is { } v4 && v4.ToString() == "10.0.0.1:51413", "parse IPv4");
        Check(Parse(b, false) is { } mapped && mapped.ToString() == "[::ffff:10.0.0.1]:51413", "parse on an IPv6 socket");
        Header(b, IPEndPoint.Parse("[2001:db8::1]:1"), IPEndPoint.Parse("[::1]:2"));
        Check(Convert.ToHexStringLower(b, 2, 16) == "20010db8000000000000000000000001", "IPv6 address");
        Check(Parse(b, false) is { } v6 && v6.ToString() == "[2001:db8::1]:1", "parse IPv6");
        Check(Parse(b, true) is null, "an IPv6 client cannot be answered from an IPv4 socket");
        Check(Parse(new byte[44], true) is null, "a datagram without header");
        Check(Parse(new byte[] { 0x56, 0xEC }, true) is null, "a short datagram");
        Console.WriteLine("all checks ok");
    }
}
