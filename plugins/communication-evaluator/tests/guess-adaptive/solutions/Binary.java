import java.io.*;

public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        PrintWriter out = new PrintWriter(new BufferedWriter(new OutputStreamWriter(System.out)));
        int t = Integer.parseInt(in.readLine().trim());
        for (int game = 0; game < t; game++) {
            long n = Long.parseLong(in.readLine().trim());
            long lo = 1, hi = n;
            while (lo < hi) {
                long mid = (lo + hi + 1) / 2;
                out.println("? " + mid);
                out.flush();
                String reply = in.readLine().trim();
                if (reply.equals("-1")) return;
                if (reply.equals(">=")) lo = mid; else hi = mid - 1;
            }
            out.println("! " + lo);
            out.flush();
            if (!in.readLine().trim().equals("1")) return;
        }
    }
}
