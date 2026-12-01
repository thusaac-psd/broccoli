// Writes answers as fast as it can without ever reading.
package main

import (
	"os"
	"strings"
)

func main() {
	block := []byte(strings.Repeat("1\n", 4096))
	for {
		os.Stdout.Write(block)
	}
}
