// CMS manager for two processes: argv[1], argv[2] are the FIFOs to and from
// machine 0, argv[3], argv[4] to and from machine 1; stdin is the test input
// (both halves); stdout's first line is the score and stderr the message.
#include <algorithm>
#include <csignal>
#include <cstdio>
#include <vector>

static int verdict(double score, const char* message) {
    printf("%g\n", score);
    fprintf(stderr, "%s\n", message);
    return 0;
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 5) return 1;
    FILE* to[2] = {fopen(argv[1], "w"), fopen(argv[3], "w")};
    FILE* from[2] = {fopen(argv[2], "r"), fopen(argv[4], "r")};
    std::vector<long long> half[2];
    for (int r = 0; r < 2; r++) {
        int m;
        if (scanf("%d", &m) != 1) return 1;
        half[r].resize(m);
        for (auto& v : half[r])
            if (scanf("%lld", &v) != 1) return 1;
    }
    for (int r = 0; r < 2; r++) {
        fprintf(to[r], "%zu\n", half[r].size());
        for (size_t i = 0; i < half[r].size(); i++)
            fprintf(to[r], i + 1 == half[r].size() ? "%lld\n" : "%lld ", half[r][i]);
        fflush(to[r]);
    }
    long long top[2];
    for (int r = 0; r < 2; r++) {
        if (fscanf(from[r], "%lld", &top[r]) != 1) return verdict(0, "a machine sent no maximum");
        if (top[r] != *std::max_element(half[r].begin(), half[r].end()))
            return verdict(0, "a machine sent a wrong maximum");
    }
    for (int r = 0; r < 2; r++) {
        fprintf(to[r], "%lld\n", top[1 - r]);
        fflush(to[r]);
    }
    long long best = std::max(top[0], top[1]);
    for (int r = 0; r < 2; r++) {
        long long count;
        if (fscanf(from[r], "%lld", &count) != 1) return verdict(0, "a machine sent no count");
        if (count != std::count(half[r].begin(), half[r].end(), best))
            return verdict(0, "a machine counted wrongly");
    }
    return verdict(1, "both machines agree");
}
