// Reads the first number, then sends itself SIGKILL before answering it.
#include <csignal>
#include <iostream>

int main() {
    long long k, x;
    if (!(std::cin >> k >> x)) return 0;
    raise(SIGKILL);
}
