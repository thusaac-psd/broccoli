// CMS manager for two processes: argv[1] and argv[2] are the FIFOs to and
// from Alice (process 0), argv[3] and argv[4] to and from Bob (process 1);
// stdin is the test input (k, then k numbers); stdout's first line is the
// score and stderr the message.
#include <csignal>
#include <cstdio>
#include <cstring>

static int verdict(double score, const char* message) {
    printf("%g\n", score);
    fprintf(stderr, "%s\n", message);
    return 0;
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 5) return 1;
    FILE* to_alice = fopen(argv[1], "w");
    FILE* from_alice = fopen(argv[2], "r");
    FILE* to_bob = fopen(argv[3], "w");
    FILE* from_bob = fopen(argv[4], "r");
    int k;
    if (scanf("%d", &k) != 1) return 1;
    fprintf(to_alice, "%d\n", k);
    fflush(to_alice);
    fprintf(to_bob, "%d\n", k);
    fflush(to_bob);
    static char bits[8192];
    size_t longest = 0;
    for (int i = 1; i <= k; i++) {
        unsigned long long x;
        if (scanf("%llu", &x) != 1) return 1;
        fprintf(to_alice, "%llu\n", x);
        fflush(to_alice);
        if (fscanf(from_alice, "%8191s", bits) != 1) return verdict(0, "Alice sent nothing");
        size_t length = strlen(bits);
        if (length > 4000 || strspn(bits, "01") != length)
            return verdict(0, "Alice sent something other than 1 to 4000 bits");
        if (length > longest) longest = length;
        fprintf(to_bob, "%s\n", bits);
        fflush(to_bob);
        unsigned long long got;
        if (fscanf(from_bob, "%llu", &got) != 1) return verdict(0, "Bob answered nothing");
        if (got != x) return verdict(0, "Bob decoded another number");
    }
    char message[64];
    snprintf(message, sizeof message, "the longest message has %zu bits", longest);
    return verdict(longest <= 60 ? 1 : longest <= 64 ? 0.5 : 0, message);
}
