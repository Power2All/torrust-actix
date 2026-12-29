//! UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//!
//! ```text
//! spp-proxy LISTEN TRACKER
//! spp-proxy 0.0.0.0:6969 127.0.0.1:16969
//! spp-proxy [::]:6969 [::1]:16969
//! ```
//!
//! Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
//! tracker sees the client's real address. The tracker sends the same header back on its reply
//! (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
//! from it, removes it and passes the reply on. One socket to the tracker serves every client.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::{env, io, process, thread};

const MAGIC: [u8; 2] = [0x56, 0xEC];
const HEADER_SIZE: usize = 38;
/// Every client's replies come in on one socket: the default buffer overflows in a burst. The
/// kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
const BUFFER_SIZE: usize = 32 << 20;

/// IPv4 addresses are written IPv4-mapped (::ffff:a.b.c.d).
fn ipv6(ip: IpAddr) -> Ipv6Addr {
    match ip {
        IpAddr::V4(v4) => v4.to_ipv6_mapped(),
        IpAddr::V6(v6) => v6,
    }
}

/// Writes the SPP header for `client`, reaching the proxy at `proxy`, into `b[..HEADER_SIZE]`:
/// magic, client address, proxy address, client port, proxy port, in network byte order.
fn put_header(b: &mut [u8], client: SocketAddr, proxy: SocketAddr) {
    b[0..2].copy_from_slice(&MAGIC);
    b[2..18].copy_from_slice(&ipv6(client.ip()).octets());
    b[18..34].copy_from_slice(&ipv6(proxy.ip()).octets());
    b[34..36].copy_from_slice(&client.port().to_be_bytes());
    b[36..38].copy_from_slice(&proxy.port().to_be_bytes());
}

/// The client a reply is for and its payload, or `None` without a header.
fn parse_header(b: &[u8]) -> Option<(SocketAddr, &[u8])> {
    if b.len() < HEADER_SIZE || b[..2] != MAGIC {
        return None;
    }
    let ip: [u8; 16] = b[2..18].try_into().ok()?;
    let port = u16::from_be_bytes([b[34], b[35]]);
    Some((
        SocketAddr::new(IpAddr::V6(Ipv6Addr::from(ip)), port),
        &b[HEADER_SIZE..],
    ))
}

fn run(listen: &str, tracker: &str) -> io::Result<()> {
    let downstream = UdpSocket::bind(listen)?;
    let tracker = tracker.to_socket_addrs()?.next().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "the tracker address resolves to nothing",
        )
    })?;
    let upstream = UdpSocket::bind(match tracker {
        SocketAddr::V4(_) => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0),
        SocketAddr::V6(_) => SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0),
    })?;
    upstream.connect(tracker)?;
    for socket in [&downstream, &upstream] {
        let socket = socket2::SockRef::from(socket);
        let _ = socket.set_recv_buffer_size(BUFFER_SIZE);
        let _ = socket.set_send_buffer_size(BUFFER_SIZE);
    }
    let proxy = downstream.local_addr()?;
    eprintln!("SPP proxy: {proxy} -> {tracker}");

    let threads = thread::available_parallelism().map_or(1, |n| n.get());
    thread::scope(|scope| {
        for _ in 0..threads {
            // Replies: to the client named in the header the tracker echoes.
            scope.spawn(|| {
                let mut buf = vec![0u8; 65535];
                loop {
                    // An error is the tracker having been down for an earlier datagram.
                    let Ok(n) = upstream.recv(&mut buf) else {
                        continue;
                    };
                    let Some((client, payload)) = parse_header(&buf[..n]) else {
                        eprintln!("reply without an SPP header: is simple_proxy_protocol on?");
                        continue;
                    };
                    let client = match (proxy, client.ip()) {
                        (SocketAddr::V4(_), IpAddr::V6(ip)) => match ip.to_ipv4_mapped() {
                            Some(v4) => SocketAddr::new(IpAddr::V4(v4), client.port()),
                            None => continue,
                        },
                        _ => client,
                    };
                    let _ = downstream.send_to(payload, client);
                }
            });
            // Requests: read in right after the header, so nothing is copied.
            scope.spawn(|| {
                let mut buf = vec![0u8; HEADER_SIZE + 65535];
                loop {
                    let Ok((n, client)) = downstream.recv_from(&mut buf[HEADER_SIZE..]) else {
                        continue;
                    };
                    put_header(&mut buf, client, proxy);
                    let _ = upstream.send(&buf[..HEADER_SIZE + n]);
                }
            });
        }
    });
    Ok(())
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: spp-proxy LISTEN TRACKER    e.g. spp-proxy 0.0.0.0:6969 127.0.0.1:16969");
        process::exit(2);
    }
    if let Err(e) = run(&args[1], &args[2]) {
        eprintln!("spp-proxy: {e}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER_HEX: &str =
        "56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39";

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn header_layout() {
        let mut b = [0u8; HEADER_SIZE];
        put_header(
            &mut b,
            "10.0.0.1:51413".parse().unwrap(),
            "192.0.2.7:6969".parse().unwrap(),
        );
        assert_eq!(hex(&b), HEADER_HEX);
        put_header(
            &mut b,
            "[2001:db8::1]:1".parse().unwrap(),
            "[::1]:2".parse().unwrap(),
        );
        assert_eq!(hex(&b[2..18]), "20010db8000000000000000000000001");
    }

    #[test]
    fn parse_returns_client_and_payload() {
        let mut b = [0u8; HEADER_SIZE];
        put_header(
            &mut b,
            "10.0.0.1:51413".parse().unwrap(),
            "192.0.2.7:6969".parse().unwrap(),
        );
        let datagram = [&b[..], b"reply"].concat();
        let (client, payload) = parse_header(&datagram).unwrap();
        assert_eq!(client, "[::ffff:10.0.0.1]:51413".parse().unwrap());
        assert_eq!(payload, b"reply");
        assert!(parse_header(&[[0u8, 0, 0, 1].as_slice(), &[0u8; 40]].concat()).is_none());
        assert!(parse_header(&MAGIC).is_none());
    }
}
