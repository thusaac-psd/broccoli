import java.io.*;

/** Answers the first number wrongly, then ignores the jury's -1 and keeps answering. */
public class Main {
    public static void main(String[] args) throws IOException {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        in.readLine();
        long x = Long.parseLong(in.readLine().trim());
        System.out.println(x);
        System.out.flush();
        while (true) {
            System.out.println(1);
            System.out.flush();
        }
    }
}
