"""python3 -m unittest test_spp_proxy  (from this directory)"""

import ipaddress
import unittest

from spp_proxy import address_bytes, header, parse

HEADER_HEX = ("56ec" "00000000000000000000ffff0a000001" "00000000000000000000ffffc0000207" "c8d5" "1b39")


class SppTest(unittest.TestCase):
    def test_header_layout(self):
        self.assertEqual(header(("10.0.0.1", 51413), ("192.0.2.7", 6969)).hex(), HEADER_HEX)

    def test_addresses(self):
        for text, want in [
            ("1.2.3.4", "00000000000000000000ffff01020304"),
            ("2001:db8::1", "20010db8000000000000000000000001"),
            ("fe80::1%eth0", "fe800000000000000000000000000001"),
            ("::ffff:10.0.0.5", "00000000000000000000ffff0a000005"),
        ]:
            self.assertEqual(address_bytes(text).hex(), want, text)

    def test_parse_returns_client_and_payload(self):
        ip, port, payload = parse(bytes.fromhex(HEADER_HEX) + b"reply")
        self.assertEqual((ip.ipv4_mapped, port, payload), (ipaddress.IPv4Address("10.0.0.1"), 51413, b"reply"))

    def test_parse_rejects_a_datagram_without_header(self):
        self.assertIsNone(parse(b"\0\0\0\1" + b"x" * 40))
        self.assertIsNone(parse(b"\x56\xec"))


if __name__ == "__main__":
    unittest.main()
