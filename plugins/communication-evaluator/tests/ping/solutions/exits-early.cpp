// Answers half the numbers, then exits.
#include <iostream>

int main() {
    long long k, x;
    if (!(std::cin >> k)) return 0;
    for (long long i = 0; i < (k + 1) / 2; i++) {
        if (!(std::cin >> x)) return 0;
        std::cout << x + 1 << std::endl;
    }
}
