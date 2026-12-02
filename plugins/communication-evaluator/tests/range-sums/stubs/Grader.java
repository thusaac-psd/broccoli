import java.io.*;

/** Calls the contestant's init and query: args[0] is the file the questions
 * come from, args[1] the one the answers go to. Reads bytes as they come, so
 * a question is answered as soon as its line arrives. */
public class Grader {
    private static InputStream in;
    private static final byte[] buffer = new byte[1 << 16];
    private static int length, position;

    private static int read() throws IOException {
        if (position == length) {
            length = in.read(buffer, 0, buffer.length);
            position = 0;
            if (length <= 0) return -1;
        }
        return buffer[position++];
    }

    /** The next non-negative number, or -1 at the end of the input. */
    private static long next() throws IOException {
        int c = read();
        while (c != -1 && (c < '0' || c > '9')) c = read();
        if (c == -1) return -1;
        long value = 0;
        while (c >= '0' && c <= '9') {
            value = value * 10 + (c - '0');
            c = read();
        }
        return value;
    }

    public static void main(String[] args) throws IOException {
        in = new FileInputStream(args[0]);
        OutputStream out = new FileOutputStream(args[1]);
        int n = (int) next();
        long[] a = new long[n];
        for (int i = 0; i < n; i++) a[i] = next();
        int q = (int) next();
        Solution solution = new Solution();
        solution.init(a);
        for (int k = 0; k < q; k++) {
            long l = next(), r = next();
            if (r < 0) return;
            out.write((solution.query((int) l, (int) r) + "\n").getBytes());
            out.flush();
        }
    }
}
