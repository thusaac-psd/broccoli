// Runs Alice (argv[3] is 0) or Bob (1): argv[1] is the file numbers or bits
// come from, argv[2] the one the bits or numbers go to.
#include <cstdio>
#include <cstdlib>
#include <string>

std::string encode(unsigned long long x);
unsigned long long decode(const std::string& bits);

int main(int argc, char** argv) {
    if (argc < 4) return 1;
    FILE* in = fopen(argv[1], "r");
    FILE* out = fopen(argv[2], "w");
    int role = atoi(argv[3]);
    if (!in || !out) return 1;
    int k;
    if (fscanf(in, "%d", &k) != 1) return 0;
    static char bits[8192];
    for (int i = 0; i < k; i++) {
        if (role == 0) {
            unsigned long long x;
            if (fscanf(in, "%llu", &x) != 1) return 0;
            fprintf(out, "%s\n", encode(x).c_str());
        } else {
            if (fscanf(in, "%8191s", bits) != 1) return 0;
            fprintf(out, "%llu\n", decode(bits));
        }
        fflush(out);
    }
}
