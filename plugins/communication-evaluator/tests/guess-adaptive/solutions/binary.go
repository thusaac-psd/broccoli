package main

import (
	"bufio"
	"fmt"
	"os"
	"strconv"
	"strings"
)

func main() {
	in := bufio.NewReader(os.Stdin)
	out := bufio.NewWriter(os.Stdout)
	read := func() string {
		line, _ := in.ReadString('\n')
		return strings.TrimSpace(line)
	}
	t, _ := strconv.Atoi(read())
	for ; t > 0; t-- {
		n, _ := strconv.ParseInt(read(), 10, 64)
		lo, hi := int64(1), n
		for lo < hi {
			mid := (lo + hi + 1) / 2
			fmt.Fprintf(out, "? %d\n", mid)
			out.Flush()
			switch read() {
			case "-1":
				return
			case ">=":
				lo = mid
			default:
				hi = mid - 1
			}
		}
		fmt.Fprintf(out, "! %d\n", lo)
		out.Flush()
		if read() != "1" {
			return
		}
	}
}
