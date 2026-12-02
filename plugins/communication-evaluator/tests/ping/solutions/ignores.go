// Answers the first number wrongly, then ignores the jury's -1 and keeps answering.
package main

import (
	"bufio"
	"os"
	"strings"
)

func main() {
	in := bufio.NewReader(os.Stdin)
	in.ReadString('\n')
	x, _ := in.ReadString('\n')
	os.Stdout.WriteString(strings.TrimSpace(x) + "\n")
	for {
		os.Stdout.WriteString("1\n")
	}
}
