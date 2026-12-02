// Calls the contestant's init and query: argv[1] is the file the questions
// come from, argv[2] the one the answers go to.
#include <cstdio>
#include <vector>

void init(std::vector<long long> a);
long long query(int l, int r);

int main(int argc, char** argv) {
    if (argc < 3) return 1;
    FILE* in = fopen(argv[1], "r");
    FILE* out = fopen(argv[2], "w");
    if (!in || !out) return 1;
    int n, q;
    if (fscanf(in, "%d", &n) != 1) return 0;
    std::vector<long long> a(n);
    for (auto& x : a) fscanf(in, "%lld", &x);
    if (fscanf(in, "%d", &q) != 1) return 0;
    init(a);
    for (int k = 0; k < q; k++) {
        int l, r;
        if (fscanf(in, "%d %d", &l, &r) != 2) return 0;
        fprintf(out, "%lld\n", query(l, r));
        fflush(out);
    }
}
