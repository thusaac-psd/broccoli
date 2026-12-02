#include <iostream>
#include <string>
#include <vector>
// A prefix of s is a palindrome when it equals the suffix of reverse(s) of
// its length: the borders of s + '#' + reverse(s).
int main() {
    std::ios::sync_with_stdio(false);
    std::string s;
    std::cin >> s;
    std::string u = s + "#" + std::string(s.rbegin(), s.rend());
    std::vector<int> pi(u.size(), 0);
    for (size_t i = 1; i < u.size(); i++) {
        int k = pi[i - 1];
        while (k && u[i] != u[k]) k = pi[k - 1];
        if (u[i] == u[k]) k++;
        pi[i] = k;
    }
    int count = 0;
    for (int k = pi.back(); k; k = pi[k - 1]) count++;
    std::cout << count << "\n";
}
