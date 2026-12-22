package android.util;

public class Base64 {
    public static final int DEFAULT = 0;
    public static final int NO_PADDING = 1;
    public static final int NO_WRAP = 2;
    public static final int CRLF = 4;
    public static final int URL_SAFE = 8;
    public static final int NO_CLOSE = 16;

    public static byte[] decode(String str, int flags) {
        return decode(str.getBytes(java.nio.charset.StandardCharsets.UTF_8), flags);
    }

    public static byte[] decode(byte[] input, int flags) {
        boolean urlSafe = (flags & URL_SAFE) != 0;
        String s = new String(input, java.nio.charset.StandardCharsets.UTF_8);
        s = s.replaceAll("\\s", "");
        if (urlSafe) s = s.replace('-', '+').replace('_', '/');
        int pad = (4 - s.length() % 4) % 4;
        s = s + "=".repeat(pad);
        return java.util.Base64.getDecoder().decode(s);
    }

    public static byte[] decode(byte[] input) {
        return decode(input, DEFAULT);
    }

    public static String encodeToString(byte[] input, int flags) {
        String s;
        if ((flags & URL_SAFE) != 0) {
            s = java.util.Base64.getUrlEncoder().encodeToString(input);
            if ((flags & NO_PADDING) != 0) s = s.replace("=", "");
        } else {
            s = java.util.Base64.getEncoder().encodeToString(input);
            if ((flags & NO_PADDING) != 0) s = s.replace("=", "");
        }
        if ((flags & NO_WRAP) == 0) {
            s = s.replaceAll("(.{76})", "$1\r\n");
        }
        return s;
    }

    public static String encodeToString(byte[] input, int offset, int len, int flags) {
        byte[] slice = java.util.Arrays.copyOfRange(input, offset, offset + len);
        return encodeToString(slice, flags);
    }

    public static byte[] encode(byte[] input, int flags) {
        return encodeToString(input, flags).getBytes(java.nio.charset.StandardCharsets.UTF_8);
    }
}
