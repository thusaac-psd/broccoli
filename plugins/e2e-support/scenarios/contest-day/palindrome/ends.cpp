#include <iostream>
#include <string>
// Counts the prefixes whose first and last letters match: necessary, not
// sufficient.
int main() {
    std::string s;
    std::cin >> s;
    int count = 0;
    for (size_t l = 1; l <= s.size(); l++)
        if (s[0] == s[l - 1]) count++;
    std::cout << count << "\n";
}
