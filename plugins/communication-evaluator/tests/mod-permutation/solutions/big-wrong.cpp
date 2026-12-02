// Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
#include <iostream>
#include <string>

int main() {
    int n;
    if (!(std::cin >> n)) return 0;
    std::string line = "!";
    for (int i = 1; i <= n; i++) line += " " + std::to_string(i % n + 1);
    std::cout << line << std::endl;
}
