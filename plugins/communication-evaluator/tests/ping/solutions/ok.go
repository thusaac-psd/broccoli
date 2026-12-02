package main

import (
	"bufio"
	"os"
	"strconv"
	"strings"
)

func main() {
	in := bufio.NewReader(os.Stdin)
	out := bufio.NewWriter(os.Stdout)
	line, _ := in.ReadString('\n')
	k, _ := strconv.Atoi(strings.TrimSpace(line))
	for ; k > 0; k-- {
		line, _ = in.ReadString('\n')
		x, _ := strconv.ParseInt(strings.TrimSpace(line), 10, 64)
		if x < 0 {
			return
		}
		out.WriteString(strconv.FormatInt(x+1, 10) + "\n")
		out.Flush()
	}
}
