package main

import (
	"bufio"
	"fmt"
	"os"
	"strconv"
	"strings"
)

var in = bufio.NewReader(os.Stdin)
var out = bufio.NewWriter(os.Stdout)

func ask(i, j int) int {
	fmt.Fprintf(out, "? %d %d\n", i, j)
	out.Flush()
	line, _ := in.ReadString('\n')
	r, _ := strconv.Atoi(strings.TrimSpace(line))
	if r < 0 {
		os.Exit(0)
	}
	return r
}

func main() {
	line, _ := in.ReadString('\n')
	n, _ := strconv.Atoi(strings.TrimSpace(line))
	p := make([]int, n+1)
	a := 1
	for i := 2; i <= n; i++ {
		x, y := ask(a, i), ask(i, a)
		if x > y {
			p[a] = x
			a = i
		} else {
			p[i] = y
		}
	}
	p[a] = n
	out.WriteString("!")
	for i := 1; i <= n; i++ {
		out.WriteString(" " + strconv.Itoa(p[i]))
	}
	out.WriteString("\n")
	out.Flush()
}
