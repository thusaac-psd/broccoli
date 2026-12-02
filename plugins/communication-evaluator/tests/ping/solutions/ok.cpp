#include <iostream>

int main() {
    long long k, x;
    if (!(std::cin >> k)) return 0;
    while (k--) {
        if (!(std::cin >> x) || x < 0) return 0;
        std::cout << x + 1 << std::endl;
    }
}
