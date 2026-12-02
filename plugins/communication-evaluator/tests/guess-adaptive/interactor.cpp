#include "testlib.h"

#include <iostream>
#include <string>

using namespace std;

// The game's question limit: ceil(log2 n) + 1.
static int question_limit(long long n) {
    int bits = 0;
    while ((1LL << bits) < n) bits++;
    return bits + 1;
}

int main(int argc, char* argv[]) {
    registerInteraction(argc, argv);
    int t = inf.readInt();
    cout << t << endl;
    long long questions = 0;
    for (int game = 1; game <= t; game++) {
        long long n = inf.readLong();
        string kind = inf.readToken();
        long long x = inf.readLong();
        bool adaptive = kind == "adaptive";
        int limit = question_limit(n);
        cout << n << endl;
        // Every x in [lo, hi] is consistent with the answers so far.
        long long lo = 1, hi = n;
        int asked = 0;
        while (true) {
            string op = ouf.readToken("[?!]", "op");
            long long y = ouf.readLong(1, n, "y");
            if (op == "!") {
                bool right = adaptive ? (lo == hi && y == lo) : y == x;
                if (!right) {
                    cout << -1 << endl;
                    quitf(_wa, "game %d: %lld is not the number", game, y);
                }
                cout << 1 << endl;
                break;
            }
            if (++asked > limit) {
                cout << -1 << endl;
                quitf(_wa, "game %d: more than %d questions", game, limit);
            }
            bool less;
            if (adaptive) {
                // Keep the larger side consistent.
                long long below = max(0LL, min(hi, y - 1) - lo + 1);
                long long above = max(0LL, hi - max(lo, y) + 1);
                less = below > above;
            } else {
                less = x < y;
            }
            if (less) hi = min(hi, y - 1); else lo = max(lo, y);
            cout << (less ? "<" : ">=") << endl;
        }
        questions += asked;
    }
    quitf(_ok, "%d games, %lld questions", t, questions);
}
