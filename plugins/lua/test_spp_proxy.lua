-- lua test_spp_proxy.lua   (from this directory; exits 1 on a failure)
package.path = "./?.lua;" .. package.path
local spp = require("spp_proxy")

local function hex(s)
    return (s:gsub(".", function(c) return string.format("%02x", c:byte()) end))
end

local failed = 0
local function check(ok, what)
    if not ok then
        failed = failed + 1
        print("FAIL " .. what)
    end
end

local HEADER_HEX = "56ec00000000000000000000ffff0a00000100000000000000000000ffffc0000207c8d51b39"
check(hex(spp.header("10.0.0.1", 51413, "192.0.2.7", 6969)) == HEADER_HEX, "header layout")

local cases = {
    { "1.2.3.4", "00000000000000000000ffff01020304" },
    { "2001:db8::1", "20010db8000000000000000000000001" },
    { "::1", "00000000000000000000000000000001" },
    { "fe80::1%eth0", "fe800000000000000000000000000001" },
    { "::ffff:10.0.0.5", "00000000000000000000ffff0a000005" },
    { "1:2:3:4:5:6:7:8", "00010002000300040005000600070008" },
    { "::", "00000000000000000000000000000000" },
}
for _, case in ipairs(cases) do
    check(hex(spp.address_bytes(case[1])) == case[2], "address " .. case[1])
end

local datagram = spp.header("10.0.0.1", 51413, "192.0.2.7", 6969) .. "reply"
local ip, port, payload = spp.parse(datagram, true)
check(ip == "10.0.0.1" and port == 51413 and payload == "reply", "parse IPv4")
ip = spp.parse(datagram, false)
check(ip == "0:0:0:0:0:ffff:a00:1", "parse on an IPv6 socket")
local v6 = spp.header("2001:db8::1", 1, "::1", 2) .. "x"
ip, port, payload = spp.parse(v6, false)
check(ip == "2001:db8:0:0:0:0:0:1" and port == 1 and payload == "x", "parse IPv6")
check(spp.parse(v6, true) == nil, "an IPv6 client cannot be answered from an IPv4 socket")
check(spp.parse("\0\0\0\1" .. string.rep("\0", 40), true) == nil, "a datagram without header")
check(spp.parse("\86\236", true) == nil, "a short datagram")
local host, p = spp.split_address("[::1]:6969")
check(host == "::1" and p == 6969, "split [::1]:6969")
host, p = spp.split_address("1.2.3.4:80")
check(host == "1.2.3.4" and p == 80, "split 1.2.3.4:80")

if failed > 0 then
    print("FAILED " .. failed)
    os.exit(1)
end
print("all checks ok")
