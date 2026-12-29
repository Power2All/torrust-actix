import spp from 'spp.js';
const cases = [
    ['1.2.3.4', '00000000000000000000ffff01020304'],
    ['2001:db8::1', '20010db8000000000000000000000001'],
    ['::1', '00000000000000000000000000000001'],
    ['fe80::1%eth0', 'fe800000000000000000000000000001'],
    ['2a00:1768:1001:26::183', '2a001768100100260000000000000183'],
    ['::ffff:10.0.0.5', '00000000000000000000ffff0a000005'],
    ['1:2:3:4:5:6:7:8', '00010002000300040005000600070008'],
    ['::', '00000000000000000000000000000000'],
];
let failed = 0;
cases.forEach(function (c) { const text = c[0]; const want = c[1];
    const got = spp.addressBytes(text).toString('hex');
    if (got !== want) { failed++; console.log('FAIL', text, got, want); }
});
console.log(failed ? 'FAILED ' + failed : 'all ' + cases.length + ' address cases ok');
