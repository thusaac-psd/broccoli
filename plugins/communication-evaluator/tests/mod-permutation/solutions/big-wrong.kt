// Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value.
fun main() {
    val n = readLine()!!.trim().toInt()
    val line = StringBuilder("!")
    for (i in 1..n) line.append(' ').append(i % n + 1)
    println(line)
    System.out.flush()
}
