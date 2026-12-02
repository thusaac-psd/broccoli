// Answers the first number wrongly, then ignores the jury's -1 and keeps answering.
#include <iostream>

int main() {
    long long k, x;
    if (!(std::cin >> k >> x)) return 0;
    std::cout << x << std::endl;
    while (true) std::cout << 1 << std::endl;
}
