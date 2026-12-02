import java.io.*;

public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        long k = Long.parseLong(in.readLine().trim());
        for (long i = 0; i < k; i++) {
            long x = Long.parseLong(in.readLine().trim());
            if (x < 0) return;
            System.out.println(x + 1);
            System.out.flush();
        }
    }
}
