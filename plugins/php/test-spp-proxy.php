<?php
// php test-spp-proxy.php   (exits 1 on a failure)
declare(strict_types=1);

require __DIR__ . '/spp-proxy.php';

$failed = 0;
function check(bool $ok, string $what): void
{
    global $failed;
    if (!$ok) {
        $failed++;
        echo "FAIL $what\n";
    }
}

$headerHex = '56ec' . '00000000000000000000ffff0a000001' . '00000000000000000000ffffc0000207' . 'c8d5' . '1b39';
check(bin2hex(spp_header('10.0.0.1', 51413, '192.0.2.7', 6969)) === $headerHex, 'header layout');

foreach ([
    '1.2.3.4' => '00000000000000000000ffff01020304',
    '2001:db8::1' => '20010db8000000000000000000000001',
    'fe80::1%eth0' => 'fe800000000000000000000000000001',
    '::ffff:10.0.0.5' => '00000000000000000000ffff0a000005',
    '::' => '00000000000000000000000000000000',
] as $text => $want) {
    check(bin2hex(spp_address_bytes($text)) === $want, "address $text");
}

$datagram = hex2bin($headerHex) . 'reply';
check(spp_parse($datagram, true) === ['10.0.0.1', 51413, 'reply'], 'parse IPv4');
check(spp_parse($datagram, false) === ['::ffff:10.0.0.1', 51413, 'reply'], 'parse on an IPv6 socket');
$v6 = spp_header('2001:db8::1', 1, '::1', 2) . 'x';
check(spp_parse($v6, false) === ['2001:db8::1', 1, 'x'], 'parse IPv6');
check(spp_parse($v6, true) === null, 'an IPv6 client cannot be answered from an IPv4 socket');
check(spp_parse("\0\0\0\1" . str_repeat("\0", 40), true) === null, 'a datagram without header');
check(spp_parse("\x56\xEC", true) === null, 'a short datagram');
check(spp_split_address('[::1]:6969') === ['::1', 6969] && spp_split_address('1.2.3.4:80') === ['1.2.3.4', 80], 'split address');

if ($failed > 0) {
    echo "FAILED $failed\n";
    exit(1);
}
echo "all checks ok\n";
