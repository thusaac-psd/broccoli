import java.io.*;

public class Main {
    public static void main(String[] args) throws IOException {
        String s = new BufferedReader(new InputStreamReader(System.in)).readLine().trim();
        String u = s + "#" + new StringBuilder(s).reverse();
        int[] pi = new int[u.length()];
        for (int i = 1; i < u.length(); i++) {
            int k = pi[i - 1];
            while (k > 0 && u.charAt(i) != u.charAt(k)) k = pi[k - 1];
            if (u.charAt(i) == u.charAt(k)) k++;
            pi[i] = k;
        }
        int count = 0;
        for (int k = pi[u.length() - 1]; k > 0; k = pi[k - 1]) count++;
        System.out.println(count);
    }
}
