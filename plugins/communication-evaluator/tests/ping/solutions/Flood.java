import java.io.*;

/** Writes answers as fast as it can without ever reading. */
public class Main {
    public static void main(String[] args) throws IOException {
        OutputStream out = new BufferedOutputStream(System.out, 1 << 16);
        byte[] block = "1\n".repeat(4096).getBytes();
        while (true) out.write(block);
    }
}
