// Writes answers as fast as it can without ever reading.
fun main() {
    val out = System.out
    val block = "1\n".repeat(4096).toByteArray()
    while (true) out.write(block)
}
