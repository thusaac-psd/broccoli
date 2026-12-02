#include <iostream>
#include <string>
// Checks every prefix letter by letter: quadratic.
int main() {
    std::string s;
    std::cin >> s;
    int count = 0;
    for (size_t l = 1; l <= s.size(); l++) {
        bool palindrome = true;
        for (size_t i = 0, j = l - 1; i < j; i++, j--)
            if (s[i] != s[j]) {
                palindrome = false;
                break;
            }
        count += palindrome;
    }
    std::cout << count << "\n";
}
