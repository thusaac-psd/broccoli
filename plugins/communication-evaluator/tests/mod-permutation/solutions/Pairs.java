import java.io.*;

public class Main {
    static BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
    static PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out)));

    static int ask(int i, int j) throws IOException {
        out.println("? " + i + " " + j);
        out.flush();
        int r = Integer.parseInt(in.readLine().trim());
        if (r < 0) System.exit(0);
        return r;
    }

    public static void main(String[] args) throws IOException {
        int n = Integer.parseInt(in.readLine().trim());
        int[] p = new int[n + 1];
        int a = 1;
        for (int i = 2; i <= n; i++) {
            int x = ask(a, i), y = ask(i, a);
            if (x > y) {
                p[a] = x;
                a = i;
            } else {
                p[i] = y;
            }
        }
        p[a] = n;
        StringBuilder line = new StringBuilder("!");
        for (int i = 1; i <= n; i++) line.append(' ').append(p[i]);
        out.println(line);
        out.flush();
    }
}
