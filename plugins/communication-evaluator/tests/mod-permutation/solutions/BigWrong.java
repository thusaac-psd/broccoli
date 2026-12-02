import java.io.*;

/** Asks nothing and answers p_i = i + 1 (and p_n = 1) in one line of up to 600 KB: wrong, and the interactor stops reading at the first wrong value. */
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        int n = Integer.parseInt(in.readLine().trim());
        StringBuilder line = new StringBuilder("!");
        for (int i = 1; i <= n; i++) line.append(' ').append(i % n + 1);
        System.out.println(line);
        System.out.flush();
    }
}
