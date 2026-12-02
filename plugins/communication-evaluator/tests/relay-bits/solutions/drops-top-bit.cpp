// Sends only the low 59 bits: wrong for every number of 2^59 or more.
#include <string>

std::string encode(unsigned long long x) {
    std::string bits;
    for (int i = 58; i >= 0; i--) bits += (x >> i & 1) ? '1' : '0';
    return bits;
}

unsigned long long decode(const std::string& bits) {
    unsigned long long x = 0;
    for (char bit : bits) x = x * 2 + (bit == '1');
    return x;
}
