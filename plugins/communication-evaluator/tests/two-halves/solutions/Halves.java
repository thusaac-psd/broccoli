import java.io.*;
import java.util.*;

public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        int m = Integer.parseInt(in.readLine().trim());
        StringTokenizer st = new StringTokenizer(in.readLine());
        long[] v = new long[m];
        long mine = 0;
        for (int i = 0; i < m; i++) mine = Math.max(mine, v[i] = Long.parseLong(st.nextToken()));
        System.out.println(mine);
        System.out.flush();
        long best = Math.max(mine, Long.parseLong(in.readLine().trim()));
        int count = 0;
        for (long x : v) if (x == best) count++;
        System.out.println(count);
        System.out.flush();
    }
}
