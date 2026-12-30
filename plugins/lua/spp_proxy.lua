-- UDP proxy that adds the Cloudflare Simple Proxy Protocol (SPP) header, for torrust-actix.
--
--   lua spp_proxy.lua LISTEN TRACKER
--   lua spp_proxy.lua 0.0.0.0:6969 127.0.0.1:16969
--   lua spp_proxy.lua [::]:6969 [::1]:16969
--
-- Every datagram a client sends goes to the tracker with the 38-byte SPP header in front, so the
-- tracker sees the client's real address. The tracker sends the same header back on its reply
-- (with simple_proxy_protocol on, as Cloudflare requires); the proxy reads the client's address
-- from it, removes it and passes the reply on. One socket to the tracker serves every client.
--
-- Lua 5.1 or newer, or LuaJIT, with LuaSocket (luarocks install luasocket). Importable:
-- require("spp_proxy") gives header() and parse() to build and read the header.

local socket = require("socket")

local byte, char, sub, find, format = string.byte, string.char, string.sub, string.find, string.format
local floor, concat, tonumber = math.floor, table.concat, tonumber

local M = {}

local MAGIC = "\86\236" -- 0x56 0xEC
local HEADER_SIZE = 38
local MAPPED_PREFIX = string.rep("\0", 10) .. "\255\255"
-- Every client's replies come in on one socket: the default buffer overflows in a burst. The
-- kernel caps the size (on Linux at net.core.rmem_max / wmem_max).
local BUFFER_SIZE = 32 * 1024 * 1024

local function u16(n)
    return char(floor(n / 256), n % 256)
end

-- The 16 bytes of an address; IPv4 is written IPv4-mapped (::ffff:a.b.c.d).
function M.address_bytes(text)
    local address = text:gsub("%%.*$", "")
    if not find(address, ":", 1, true) then
        local a, b, c, d = address:match("^(%d+)%.(%d+)%.(%d+)%.(%d+)$")
        return MAPPED_PREFIX .. char(tonumber(a), tonumber(b), tonumber(c), tonumber(d))
    end
    local function groups(part)
        local out = {}
        for group in part:gmatch("[^:]+") do
            local a, b, c, d = group:match("^(%d+)%.(%d+)%.(%d+)%.(%d+)$")
            if a then
                out[#out + 1] = tonumber(a) * 256 + tonumber(b)
                out[#out + 1] = tonumber(c) * 256 + tonumber(d)
            else
                out[#out + 1] = tonumber(group, 16)
            end
        end
        return out
    end
    local split = find(address, "::", 1, true)
    local head, tail
    if split then
        head, tail = groups(sub(address, 1, split - 1)), groups(sub(address, split + 2))
    else
        head, tail = groups(address), {}
    end
    local bytes = {}
    for _, group in ipairs(head) do
        bytes[#bytes + 1] = u16(group)
    end
    for _ = 1, 8 - #head - #tail do
        bytes[#bytes + 1] = "\0\0"
    end
    for _, group in ipairs(tail) do
        bytes[#bytes + 1] = u16(group)
    end
    return concat(bytes)
end

-- The SPP header for a client at client_ip:client_port reaching the proxy at proxy_ip:proxy_port:
-- magic, client address, proxy address, client port, proxy port, in network byte order.
function M.header(client_ip, client_port, proxy_ip, proxy_port)
    return MAGIC .. M.address_bytes(client_ip) .. M.address_bytes(proxy_ip) .. u16(client_port) .. u16(proxy_port)
end

-- client IP, client port, payload of a datagram with an SPP header, else nil. The IP is IPv4
-- text for an IPv4-mapped address when ipv4 is true, IPv6 text otherwise.
function M.parse(datagram, ipv4)
    if #datagram < HEADER_SIZE or sub(datagram, 1, 2) ~= MAGIC then
        return nil
    end
    local raw = sub(datagram, 3, 18)
    local ip
    if ipv4 then
        if sub(raw, 1, 12) ~= MAPPED_PREFIX then
            return nil
        end
        ip = format("%d.%d.%d.%d", byte(raw, 13, 16))
    else
        local groups = {}
        for i = 1, 16, 2 do
            local hi, lo = byte(raw, i, i + 1)
            groups[#groups + 1] = format("%x", hi * 256 + lo)
        end
        ip = concat(groups, ":")
    end
    local hi, lo = byte(datagram, 35, 36)
    return ip, hi * 256 + lo, sub(datagram, HEADER_SIZE + 1)
end

-- "host:port" or "[v6]:port" to host, port.
function M.split_address(text)
    local host, port = text:match("^%[?(.-)%]?:(%d+)$")
    return host, tonumber(port)
end

local function udp_for(host)
    return assert(find(host, ":", 1, true) and socket.udp6() or socket.udp())
end

function M.run(listen, tracker)
    local listen_host, listen_port = M.split_address(listen)
    local tracker_host, tracker_port = M.split_address(tracker)
    local downstream = udp_for(listen_host)
    if listen_host == "::" then
        downstream:setoption("ipv6-v6only", false) -- [::] takes IPv4 clients too.
    end
    assert(downstream:setsockname(listen_host, listen_port))
    local upstream = udp_for(tracker_host)
    assert(upstream:setpeername(tracker_host, tracker_port))
    for _, s in ipairs({ downstream, upstream }) do
        -- Not every LuaSocket version has these options: then the system's size is kept.
        pcall(s.setoption, s, "recv-buffer-size", BUFFER_SIZE)
        pcall(s.setoption, s, "send-buffer-size", BUFFER_SIZE)
        s:settimeout(0)
    end
    local proxy_ip, proxy_port = downstream:getsockname()
    local ipv4 = not find(proxy_ip, ":", 1, true)
    -- The header's proxy address and port never change.
    local proxy_address, proxy_port_bytes = M.address_bytes(proxy_ip), u16(tonumber(proxy_port))
    io.stderr:write(format("SPP proxy: %s -> %s\n", listen, tracker))

    local sockets = { downstream, upstream }
    while true do
        local readable = socket.select(sockets, nil)
        -- Each socket is read until it is empty, at most 64 datagrams a round so a flood on one
        -- side cannot starve the other. A failed read or send (the tracker down, a client gone)
        -- is not a reason to stop.
        if readable[downstream] then
            for _ = 1, 64 do
                local data, ip, port = downstream:receivefrom(65535)
                if not data then
                    break
                end
                upstream:send(MAGIC .. M.address_bytes(ip) .. proxy_address .. u16(port) .. proxy_port_bytes .. data)
            end
        end
        if readable[upstream] then
            for _ = 1, 64 do
                local datagram = upstream:receive(65535)
                if not datagram then
                    break
                end
                local ip, port, payload = M.parse(datagram, ipv4)
                if ip then
                    downstream:sendto(payload, ip, port)
                else
                    io.stderr:write("reply without an SPP header: is simple_proxy_protocol on?\n")
                end
            end
        end
    end
end

local script = arg and arg[0]
if script and (script == "spp_proxy.lua" or script:match("[/\\]spp_proxy%.lua$")) then
    if #arg ~= 2 then
        io.stderr:write("usage: lua spp_proxy.lua LISTEN TRACKER    e.g. lua spp_proxy.lua 0.0.0.0:6969 127.0.0.1:16969\n")
        os.exit(2)
    end
    M.run(arg[1], arg[2])
end

return M
