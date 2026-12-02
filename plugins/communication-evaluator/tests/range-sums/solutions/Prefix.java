public class Solution {
    private long[] prefix;

    public void init(long[] a) {
        prefix = new long[a.length + 1];
        for (int i = 0; i < a.length; i++) prefix[i + 1] = prefix[i] + a[i];
    }

    public long query(int l, int r) {
        return prefix[r] - prefix[l - 1];
    }
}
