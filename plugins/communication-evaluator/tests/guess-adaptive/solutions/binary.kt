import java.io.BufferedReader
import java.io.InputStreamReader
import kotlin.system.exitProcess

fun main() {
    val input = BufferedReader(InputStreamReader(System.`in`))
    val t = input.readLine().trim().toInt()
    repeat(t) {
        val n = input.readLine().trim().toLong()
        var lo = 1L
        var hi = n
        while (lo < hi) {
            val mid = (lo + hi + 1) / 2
            println("? $mid")
            System.out.flush()
            val reply = input.readLine().trim()
            if (reply == "-1") exitProcess(0)
            if (reply == ">=") lo = mid else hi = mid - 1
        }
        println("! $lo")
        System.out.flush()
        if (input.readLine().trim() != "1") exitProcess(0)
    }
}
