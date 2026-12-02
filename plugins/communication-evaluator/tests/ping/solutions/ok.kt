fun main() {
    val k = readLine()!!.trim().toLong()
    for (i in 0 until k) {
        val x = readLine()!!.trim().toLong()
        if (x < 0) return
        println(x + 1)
        System.out.flush()
    }
}
