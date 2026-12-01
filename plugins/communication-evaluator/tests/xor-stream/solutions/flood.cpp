// Writes answers as fast as it can without ever reading a question.
#include <cstdio>

int main() {
    static char block[1 << 16];
    for (size_t i = 0; i < sizeof block; i += 2) {
        block[i] = '0';
        block[i + 1] = '\n';
    }
    while (true) fwrite(block, 1, sizeof block, stdout);
}
