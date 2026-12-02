// Reads the first number, then aborts before answering it.
#include <cstdlib>
#include <iostream>

int main() {
    long long k, x;
    if (!(std::cin >> k >> x)) return 0;
    std::abort();
}
