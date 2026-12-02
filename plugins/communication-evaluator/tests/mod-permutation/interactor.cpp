#include "testlib.h"

#include <iostream>
#include <vector>

using namespace std;

int main(int argc, char* argv[]) {
    registerInteraction(argc, argv);
    int n = inf.readInt();
    vector<int> p(n + 1);
    for (int i = 1; i <= n; i++) p[i] = inf.readInt();
    cout << n << endl;
    long long limit = 2LL * n, asked = 0;
    while (true) {
        string op = ouf.readToken("[?!]", "op");
        if (op == "!") {
            vector<bool> seen(n + 1);
            for (int i = 1; i <= n; i++) {
                int v = ouf.readInt(1, n, "p_i");
                if (seen[v]) quitf(_wa, "%d appears twice in the answer", v);
                seen[v] = true;
                if (v != p[i]) quitf(_wa, "p_%d is %d, not %d", i, p[i], v);
            }
            quitf(_ok, "n = %d, %lld questions", n, asked);
        }
        int i = ouf.readInt(1, n, "i");
        int j = ouf.readInt(1, n, "j");
        if (i == j || ++asked > limit) {
            cout << -1 << endl;
            quitf(_wa, i == j ? "asked about i = j = %d" : "more than %lld questions",
                  i == j ? (long long)i : limit);
        }
        cout << p[i] % p[j] << endl;
    }
}
