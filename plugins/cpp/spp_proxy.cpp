// UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
//
//   g++ -O2 -std=c++17 -pthread -o spp-proxy spp_proxy.cpp          (Linux, macOS: or clang++)
//   g++ -O2 -std=c++17 -o spp-proxy.exe spp_proxy.cpp -lws2_32      (Windows, MinGW)
//   cl /O2 /EHsc /std:c++17 spp_proxy.cpp /Fe:spp-proxy.exe         (Windows, MSVC)
//
//   spp-proxy LISTEN TRACKER
//   spp-proxy 0.0.0.0:6969 127.0.0.1:16969
//   spp-proxy [::]:6969 [::1]:16969
//   spp-proxy --self-test
//
// Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
// tracker sees the client's real address. The tracker sends the same header back on its reply
// (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
// from it, removes it and passes the reply on. One socket to the tracker serves every client.
//
// C++17, standard library and the system's sockets only.

#ifdef _WIN32
#include <winsock2.h>
#include <ws2tcpip.h>
#ifdef _MSC_VER
#pragma comment(lib, "ws2_32")
#endif
using sock_t = SOCKET;
#else
#include <arpa/inet.h>
#include <netdb.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <unistd.h>
using sock_t = int;
#endif

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <vector>

static const uint8_t MAGIC[2] = {0x56, 0xEC};
static const size_t HEADER_SIZE = 38;
static const uint8_t MAPPED_PREFIX[12] = {0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff};
// Every client's replies come in on one socket: the default buffer overflows in a burst. The
// kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
static const int BUFFER_SIZE = 32 << 20;

// Writes the 16 bytes of an address at `ip` (IPv4 written IPv4-mapped, ::ffff:a.b.c.d), then its
// port in network byte order at `port`.
static void put_address(uint8_t* ip, uint8_t* port, const sockaddr* sa) {
    if (sa->sa_family == AF_INET) {
        auto in = reinterpret_cast<const sockaddr_in*>(sa);
        memcpy(ip, MAPPED_PREFIX, 12);
        memcpy(ip + 12, &in->sin_addr, 4);
        memcpy(port, &in->sin_port, 2);
    } else {
        auto in6 = reinterpret_cast<const sockaddr_in6*>(sa);
        memcpy(ip, &in6->sin6_addr, 16);
        memcpy(port, &in6->sin6_port, 2);
    }
}

// Writes the SPP header for `client`, reaching the proxy at `proxy`, into b[0..38): magic, client
// address, proxy address, client port, proxy port.
void put_header(uint8_t* b, const sockaddr* client, const sockaddr* proxy) {
    memcpy(b, MAGIC, 2);
    put_address(b + 2, b + 34, client);
    put_address(b + 18, b + 36, proxy);
}

// The client a reply is for, as an IPv4 address if `ipv4` (the proxy listens on IPv4), into `to`.
// Returns its length, or 0 without a header or for an IPv6 client on an IPv4 proxy.
socklen_t parse_header(const uint8_t* b, size_t n, bool ipv4, sockaddr_storage& to) {
    if (n < HEADER_SIZE || memcmp(b, MAGIC, 2) != 0) return 0;
    memset(&to, 0, sizeof to);
    if (ipv4) {
        if (memcmp(b + 2, MAPPED_PREFIX, 12) != 0) return 0;
        auto& in = reinterpret_cast<sockaddr_in&>(to);
        in.sin_family = AF_INET;
        memcpy(&in.sin_addr, b + 14, 4);
        memcpy(&in.sin_port, b + 34, 2);
        return sizeof in;
    }
    auto& in6 = reinterpret_cast<sockaddr_in6&>(to);
    in6.sin6_family = AF_INET6;
    memcpy(&in6.sin6_addr, b + 2, 16);
    memcpy(&in6.sin6_port, b + 34, 2);
    return sizeof in6;
}

// "host:port" or "[v6]:port" to an address; the host may be a name.
static bool resolve(const std::string& text, bool passive, sockaddr_storage& to, socklen_t& len) {
    auto colon = text.rfind(':');
    if (colon == std::string::npos) return false;
    std::string host = text.substr(0, colon), port = text.substr(colon + 1);
    if (host.size() >= 2 && host.front() == '[' && host.back() == ']') host = host.substr(1, host.size() - 2);
    addrinfo hints{}, *res = nullptr;
    hints.ai_socktype = SOCK_DGRAM;
    hints.ai_flags = passive ? AI_PASSIVE : 0;
    if (getaddrinfo(host.c_str(), port.c_str(), &hints, &res) != 0 || res == nullptr) return false;
    memcpy(&to, res->ai_addr, res->ai_addrlen);
    len = static_cast<socklen_t>(res->ai_addrlen);
    freeaddrinfo(res);
    return true;
}

static std::string text(const sockaddr* sa) {
    char host[INET6_ADDRSTRLEN] = "?";
    if (sa->sa_family == AF_INET) {
        auto in = reinterpret_cast<const sockaddr_in*>(sa);
        inet_ntop(AF_INET, &in->sin_addr, host, sizeof host);
        return std::string(host) + ":" + std::to_string(ntohs(in->sin_port));
    }
    auto in6 = reinterpret_cast<const sockaddr_in6*>(sa);
    inet_ntop(AF_INET6, &in6->sin6_addr, host, sizeof host);
    return "[" + std::string(host) + "]:" + std::to_string(ntohs(in6->sin6_port));
}

static int fail(const char* what) {
    fprintf(stderr, "spp-proxy: %s\n", what);
    return 1;
}

static int run(const std::string& listen, const std::string& tracker) {
    sockaddr_storage listen_addr, tracker_addr, proxy;
    socklen_t listen_len, tracker_len, proxy_len = sizeof proxy;
    if (!resolve(listen, true, listen_addr, listen_len)) return fail("cannot read the listen address");
    if (!resolve(tracker, false, tracker_addr, tracker_len)) return fail("cannot resolve the tracker address");

    sock_t downstream = socket(listen_addr.ss_family, SOCK_DGRAM, 0);
    sock_t upstream = socket(tracker_addr.ss_family, SOCK_DGRAM, 0);
    if (listen_addr.ss_family == AF_INET6) {
        int off = 0;  // [::] takes IPv4 clients too
        setsockopt(downstream, IPPROTO_IPV6, IPV6_V6ONLY, reinterpret_cast<const char*>(&off), sizeof off);
    }
    if (bind(downstream, reinterpret_cast<sockaddr*>(&listen_addr), listen_len) != 0) return fail("cannot listen");
    if (connect(upstream, reinterpret_cast<sockaddr*>(&tracker_addr), tracker_len) != 0) return fail("cannot reach the tracker");
    for (sock_t s : {downstream, upstream}) {
        setsockopt(s, SOL_SOCKET, SO_RCVBUF, reinterpret_cast<const char*>(&BUFFER_SIZE), sizeof BUFFER_SIZE);
        setsockopt(s, SOL_SOCKET, SO_SNDBUF, reinterpret_cast<const char*>(&BUFFER_SIZE), sizeof BUFFER_SIZE);
    }
    getsockname(downstream, reinterpret_cast<sockaddr*>(&proxy), &proxy_len);
    const bool ipv4 = proxy.ss_family == AF_INET;
    fprintf(stderr, "SPP proxy: %s -> %s\n", text(reinterpret_cast<sockaddr*>(&proxy)).c_str(),
            text(reinterpret_cast<sockaddr*>(&tracker_addr)).c_str());

    // Replies: to the client named in the header the tracker echoes.
    auto replies = [&] {
        std::vector<char> buf(65535);
        sockaddr_storage client;
        for (;;) {
            // An error is the tracker having been down for an earlier datagram.
            auto n = recv(upstream, buf.data(), static_cast<int>(buf.size()), 0);
            if (n < 0) continue;
            auto b = reinterpret_cast<const uint8_t*>(buf.data());
            if (n < static_cast<long>(HEADER_SIZE) || memcmp(b, MAGIC, 2) != 0) {
                fprintf(stderr, "reply without an SPP header: is simple_proxy_protocol on?\n");
                continue;
            }
            socklen_t len = parse_header(b, n, ipv4, client);
            if (len == 0) continue;
            sendto(downstream, buf.data() + HEADER_SIZE, static_cast<int>(n - HEADER_SIZE), 0,
                   reinterpret_cast<sockaddr*>(&client), len);
        }
    };
    // Requests: read in right after the header, so nothing is copied.
    auto requests = [&] {
        std::vector<char> buf(HEADER_SIZE + 65535);
        sockaddr_storage client;
        for (;;) {
            socklen_t len = sizeof client;
            auto n = recvfrom(downstream, buf.data() + HEADER_SIZE, 65535, 0, reinterpret_cast<sockaddr*>(&client), &len);
            if (n < 0) continue;
            put_header(reinterpret_cast<uint8_t*>(buf.data()), reinterpret_cast<sockaddr*>(&client),
                       reinterpret_cast<sockaddr*>(&proxy));
            send(upstream, buf.data(), static_cast<int>(HEADER_SIZE + n), 0);
        }
    };
    std::vector<std::thread> threads;
    unsigned count = std::thread::hardware_concurrency();
    for (unsigned i = 0; i < (count ? count : 1); i++) {
        threads.emplace_back(replies);
        threads.emplace_back(requests);
    }
    for (auto& t : threads) t.join();
    return 0;
}

// Unlike assert, also checks in a build with NDEBUG.
#define CHECK(x) \
    if (!(x)) fprintf(stderr, "check failed, line %d: %s\n", __LINE__, #x), exit(1)

static void self_test() {
    auto addr = [](const char* t) {
        sockaddr_storage a;
        socklen_t len;
        CHECK(resolve(t, false, a, len));
        return a;
    };
    auto hex = [](const uint8_t* b, size_t n) {
        std::string s;
        char x[3];
        for (size_t i = 0; i < n; i++) {
            snprintf(x, sizeof x, "%02x", b[i]);
            s += x;
        }
        return s;
    };
    auto sa = [](sockaddr_storage& a) { return reinterpret_cast<sockaddr*>(&a); };
    sockaddr_storage client = addr("10.0.0.1:51413"), proxy = addr("192.0.2.7:6969"), out;
    uint8_t b[HEADER_SIZE + 5];
    put_header(b, sa(client), sa(proxy));
    CHECK(hex(b, HEADER_SIZE) == "56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39");
    memcpy(b + HEADER_SIZE, "reply", 5);
    CHECK(parse_header(b, sizeof b, true, out) == sizeof(sockaddr_in));
    CHECK(text(sa(out)) == "10.0.0.1:51413");
    CHECK(parse_header(b, sizeof b, false, out) == sizeof(sockaddr_in6));
    CHECK(text(sa(out)) == "[::ffff:10.0.0.1]:51413");

    sockaddr_storage v6 = addr("[2001:db8::1]:1"), lo = addr("[::1]:2");
    put_header(b, sa(v6), sa(lo));
    CHECK(hex(b + 2, 16) == "20010db8000000000000000000000001");
    CHECK(parse_header(b, sizeof b, true, out) == 0);  // no IPv6 client on an IPv4 proxy
    CHECK(parse_header(b, sizeof b, false, out) != 0 && text(sa(out)) == "[2001:db8::1]:1");
    CHECK(parse_header(b, HEADER_SIZE - 1, false, out) == 0);  // too short
    b[0] = 0;
    CHECK(parse_header(b, sizeof b, false, out) == 0);  // no magic
    puts("all checks ok");
}

int main(int argc, char** argv) {
#ifdef _WIN32
    WSADATA wsa;
    WSAStartup(MAKEWORD(2, 2), &wsa);
#endif
    if (argc == 2 && std::string(argv[1]) == "--self-test") {
        self_test();
        return 0;
    }
    if (argc != 3) {
        fprintf(stderr, "usage: spp-proxy LISTEN TRACKER    e.g. spp-proxy 0.0.0.0:6969 127.0.0.1:16969\n");
        return 2;
    }
    return run(argv[1], argv[2]);
}
