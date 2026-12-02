/* Writes answers as fast as it can without ever reading. */
#include <stdio.h>

int main(void) {
    for (;;) fputs("1\n", stdout);
}
