# Writes answers as fast as it can without ever reading.
import sys

block = "1\n" * 4096
while True:
    sys.stdout.write(block)
