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
	q, _ := strconv.Atoi(strings.TrimSpace(line))
	for ; q > 0; q-- {
		line, err := in.ReadString('\n')
		if err != nil {
			return
		}
		fields := strings.Fields(line)
		a, _ := strconv.ParseUint(fields[0], 10, 64)
		b, _ := strconv.ParseUint(fields[1], 10, 64)
		out.WriteString(strconv.FormatUint(a^b, 10))
		out.WriteByte('\n')
		out.Flush()
	}
}
