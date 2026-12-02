import java.io.*;
import java.util.*;

public class Main {
    public static void main(String[] args) throws IOException {
        DataInputStream in = new DataInputStream(new BufferedInputStream(System.in, 1 << 16));
        int n = next(in), m = next(in);
        int[] from = new int[2 * m], to = new int[2 * m], head = new int[n + 1], link = new int[2 * m];
        Arrays.fill(head, -1);
        for (int i = 0; i < m; i++) {
            int a = next(in), b = next(in);
            from[2 * i] = a; to[2 * i] = b; link[2 * i] = head[a]; head[a] = 2 * i;
            from[2 * i + 1] = b; to[2 * i + 1] = a; link[2 * i + 1] = head[b]; head[b] = 2 * i + 1;
        }
        int[] dist = new int[n + 1];
        Arrays.fill(dist, -1);
        int[] queue = new int[n];
        int front = 0, back = 0;
        dist[1] = 0;
        queue[back++] = 1;
        while (front < back) {
            int v = queue[front++];
            for (int e = head[v]; e >= 0; e = link[e]) {
                int w = to[e];
                if (dist[w] < 0) {
                    dist[w] = dist[v] + 1;
                    queue[back++] = w;
                }
            }
        }
        System.out.println(dist[n]);
    }

    static int next(DataInputStream in) throws IOException {
        int c = in.read();
        while (c < '0' || c > '9') c = in.read();
        int value = 0;
        while (c >= '0' && c <= '9') {
            value = value * 10 + (c - '0');
            c = in.read();
        }
        return value;
    }
}
