// CMS manager: argv[1] is the FIFO to the contestant, argv[2] the one from
// it; stdin is the test input (n, and how long to wait in ms before writing
// and before reading); stdout's first line is the score and stderr the
// message. It sends n, then waits before it reads the n numbers back, so a
// contestant that writes them all at once fills the channel while the
// manager still waits.
#include <csignal>
#include <cstdio>
#include <ctime>

static void wait_ms(long ms) {
    timespec span{ms / 1000, (ms % 1000) * 1000000L};
    while (nanosleep(&span, &span) != 0) {}
}

int main(int argc, char** argv) {
    signal(SIGPIPE, SIG_IGN);
    if (argc < 3) return 1;
    FILE* to = fopen(argv[1], "w");
    FILE* from = fopen(argv[2], "r");
    long long n;
    long before_write, before_read;
    if (scanf("%lld %ld %ld", &n, &before_write, &before_read) != 3 || !to || !from) return 1;
    wait_ms(before_write);
    fprintf(to, "%lld\n", n);
    fflush(to);
    wait_ms(before_read);
    for (long long i = 1; i <= n; i++) {
        long long got;
        if (fscanf(from, "%lld", &got) != 1) {
            printf("0\n");
            fprintf(stderr, "no number %lld\n", i);
            return 0;
        }
        if (got != i) {
            printf("0\n");
            fprintf(stderr, "number %lld is %lld\n", i, got);
            return 0;
        }
    }
    printf("1\n");
    fprintf(stderr, "%lld numbers\n", n);
    return 0;
}
