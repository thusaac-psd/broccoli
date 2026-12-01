def encode(x):
    return format(x, "060b")


def decode(bits):
    return int(bits, 2)
