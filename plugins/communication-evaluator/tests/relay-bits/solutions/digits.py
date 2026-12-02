# Four bits per decimal digit: up to 76 bits for the largest numbers.
def encode(x):
    return "".join(format(int(d), "04b") for d in str(x))


def decode(bits):
    return int("".join(str(int(bits[i : i + 4], 2)) for i in range(0, len(bits), 4)))
