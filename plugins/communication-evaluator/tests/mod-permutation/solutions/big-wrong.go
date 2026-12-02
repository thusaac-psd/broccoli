// Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
package main

import (
	"bufio"
	"os"
	"strconv"
	"strings"
)

func main() {
	line, _ := bufio.NewReader(os.Stdin).ReadString('\n')
	n, _ := strconv.Atoi(strings.TrimSpace(line))
	var answer strings.Builder
	answer.WriteString("!")
	for i := 1; i <= n; i++ {
		answer.WriteString(" " + strconv.Itoa(i%n+1))
	}
	answer.WriteString("\n")
	os.Stdout.WriteString(answer.String())
}
