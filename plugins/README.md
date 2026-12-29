# Plugins

Add-ons that live outside the tracker: nothing here is compiled into it, and nothing here needs
a proxy rebuilt from source.

## Cloudflare Simple Proxy Protocol (SPP) for UDP

A UDP proxy in front of the tracker hides the client's address: every datagram arrives from the
proxy. Cloudflare Spectrum solves this by putting a 38-byte
[Simple Proxy Protocol header](https://developers.cloudflare.com/spectrum/reference/simple-proxy-protocol-header/)
in front of each datagram, carrying the client's address and port. The tracker reads that
header, and the plugins here make your own proxy write it, so the tracker records real clients
behind your proxy too.

| Proxy | Plugin | How |
|-------|--------|-----|
| NGINX, Angie | [`nginx/`](nginx/) | An njs script on the stream module. Works with the official nginx.org and Angie packages and Docker images, which ship njs as a loadable module: no rebuild. |
| none (Rust) | [`rust/`](rust/) | A standalone proxy, one file; its only dependency is `socket2`, for the socket buffer sizes. Builds for Linux, Windows and macOS. |
| none (C#) | [`csharp/`](csharp/) | The same proxy in one C# file, base library only. .NET 10 and newer run the file directly, no project file. `dotnet publish` makes a 2 MB native binary (it needs `clang` or `gcc`; `-p:PublishAot=false` builds an ordinary .NET app instead). |
| none (C++) | [`cpp/`](cpp/) | The same proxy in one C++17 file, standard library and system sockets only. Builds with g++, clang++ or MSVC for Linux, Windows and macOS. |
| none (Go) | [`go/`](go/) | A standalone proxy, one file, standard library only. Builds for Linux, Windows and macOS. |
| none (Java) | [`java/`](java/) | The same proxy in one Java 8+ file, standard library only. Java 11 and newer run the source file directly, no build. |
| none (Lua) | [`lua/`](lua/) | The same proxy in one file for Lua 5.1 or newer, or LuaJIT, with [LuaSocket](https://lunarmodules.github.io/luasocket/) (`luarocks install luasocket`, or your distribution's `lua-socket` package). About the Python proxy's speed. |
| none (Node.js) | [`node/`](node/) | The same proxy in one Node.js 18+ file, built-in modules only, nothing to build. Runs on one thread: about the Python proxy's speed. |
| none (PHP) | [`php/`](php/) | The same proxy in one PHP 8.0+ file, built-in stream functions only. Enable the `sockets` extension: without it the socket buffers stay at the system default, and in a test 0.3% of datagrams overflowed them under load; with it, none did. |
| none (Ruby) | [`ruby/`](ruby/) | The same proxy in one Ruby 2.6+ file, standard library only, nothing to build. About the Python proxy's speed. |
| none (Python) | [`python/`](python/) | The same proxy in one Python 3.8+ file, standard library only, nothing to build. About half the speed of the Rust and Go proxies. |

### Rust, C#, C++, Go, Java, Lua, Node.js, PHP, Python and Ruby proxies

```sh
# Rust: build once, then run the binary (spp-proxy.exe on Windows)
cd rust && cargo build --release && ./target/release/spp-proxy 0.0.0.0:6969 127.0.0.1:16969

# C# (.NET 10 or newer)
dotnet run csharp/SppProxy.cs -- 0.0.0.0:6969 127.0.0.1:16969

# C++: build once, then run the binary (Windows: see the top of the file)
cd cpp && g++ -O2 -std=c++17 -pthread -o spp-proxy spp_proxy.cpp && ./spp-proxy 0.0.0.0:6969 127.0.0.1:16969

# Go: build once, then run the binary (spp-proxy.exe on Windows)
cd go && go build -o spp-proxy . && ./spp-proxy -listen 0.0.0.0:6969 -tracker 127.0.0.1:16969

# Java 11 or newer (on Java 8: javac SppProxy.java && java SppProxy ...)
java java/SppProxy.java 0.0.0.0:6969 127.0.0.1:16969

# Lua (with LuaSocket)
lua lua/spp_proxy.lua 0.0.0.0:6969 127.0.0.1:16969

# Node.js
node node/spp-proxy.mjs 0.0.0.0:6969 127.0.0.1:16969

# PHP (official Docker image: docker-php-ext-install sockets)
php php/spp-proxy.php 0.0.0.0:6969 127.0.0.1:16969

# Python
python3 python/spp_proxy.py 0.0.0.0:6969 127.0.0.1:16969

# Ruby
ruby ruby/spp_proxy.rb 0.0.0.0:6969 127.0.0.1:16969
```

Use `[::]:6969` to listen on IPv6. All ten keep no state per client: they send every client
datagram to the tracker through one socket, and send each reply to the client named in the
header the tracker echoes. So the tracker's `simple_proxy_protocol` must be on: without it a
reply has no header, and the proxy logs `reply without an SPP header` and drops it.

The Python and Node.js files can also be imported: `header()` builds the header, `parse()` reads it; in PHP, `require` the file for `spp_header()` and `spp_parse()`; in Java, `SppProxy.header()` and `SppProxy.parse()`; in C#, `Spp.Header()` and `Spp.Parse()`; in C++, `put_header()` and `parse_header()`; in Ruby, `require` the file for `SppProxy.header` and `SppProxy.parse`; in Lua, `require("spp_proxy")` for `header()` and `parse()`. Tests:
`cargo test` in `rust/`, `dotnet run SppProxy.cs -- --self-test` in `csharp/`, `./spp-proxy --self-test` in `cpp/`, `go test` in `go/`, `java SppProxy.java --self-test` in `java/`, `lua test_spp_proxy.lua` in `lua/`, `node --test` in `node/`, `php test-spp-proxy.php` in `php/`, `python3 -m unittest test_spp_proxy` in `python/`, `ruby test_spp_proxy.rb` in `ruby/`.

### The tracker side

On the `[[udp_server]]` the proxy sends to:

```toml
simple_proxy_protocol = true
# The addresses or CIDR ranges the proxy connects to the tracker from. Only these may send the
# header: it is not authenticated. Required with simple_proxy_protocol: the tracker refuses to
# start with an empty list. Behind Cloudflare, list https://www.cloudflare.com/ips/.
proxy_addresses = ["127.0.0.1"]
```

A datagram without the header is handled as coming straight from its sender, so clients may
still reach the tracker directly next to the proxy. Replies to a datagram that had the header
start with the same header, as Cloudflare requires; the plugin removes it before the reply goes
back to the client, as Cloudflare does.
