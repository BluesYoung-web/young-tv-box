package box.youngtv.host;

import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.google.gson.JsonSyntaxException;

import java.nio.charset.StandardCharsets;
import java.util.Base64;

/** Decodes a TVBox config payload: plain JSON/JSON5, JPEG-header + base64 tail, or hex. */
public final class ConfigDecoder {
    private ConfigDecoder() {}

    public static final class Decoded {
        public final String text;
        public final String format;

        Decoded(String text, String format) {
            this.text = text;
            this.format = format;
        }
    }

    public static Decoded decode(byte[] bytes) {
        String raw = new String(bytes, StandardCharsets.UTF_8);
        String trimmed = raw.strip();
        if (trimmed.startsWith("\uFEFF")) trimmed = trimmed.substring(1).strip();
        if (trimmed.startsWith("{")) {
            return new Decoded(trimmed, "json");
        }
        int marker = raw.lastIndexOf("**");
        if (marker >= 0) {
            String tail = raw.substring(marker + 2).replaceAll("[^A-Za-z0-9+/=]", "");
            try {
                String text = new String(Base64.getDecoder().decode(pad(tail)), StandardCharsets.UTF_8);
                if (text.strip().startsWith("{")) return new Decoded(text, "jpeg-tail-base64");
            } catch (IllegalArgumentException ignored) {
            }
        }
        if (trimmed.matches("(?is)[0-9a-f\\s]{100,}")) {
            String hex = trimmed.replaceAll("\\s", "");
            byte[] out = new byte[hex.length() / 2];
            for (int i = 0; i < out.length; i++) {
                out[i] = (byte) Integer.parseInt(hex.substring(i * 2, i * 2 + 2), 16);
            }
            String text = new String(out, StandardCharsets.UTF_8);
            if (text.strip().startsWith("{")) return new Decoded(text, "hex");
        }
        // Bare base64 body.
        String compact = trimmed.replaceAll("\\s", "");
        if (compact.length() > 16 && compact.matches("[A-Za-z0-9+/=]+")) {
            try {
                String text = new String(Base64.getDecoder().decode(pad(compact)), StandardCharsets.UTF_8);
                if (text.strip().startsWith("{")) return new Decoded(text, "base64");
            } catch (IllegalArgumentException ignored) {
            }
        }
        throw new IllegalArgumentException("unrecognized config payload: " + bytes.length + "B, head="
                + hex(bytes, Math.min(32, bytes.length)));
    }

    private static String pad(String s) {
        int rem = s.length() % 4;
        return rem == 0 ? s : s + "=".repeat(4 - rem);
    }

    private static String hex(byte[] b, int n) {
        StringBuilder sb = new StringBuilder();
        for (int i = 0; i < n; i++) sb.append(String.format("%02x", b[i]));
        return sb.toString();
    }

    public static JsonObject parseObject(String text) {
        String cleaned = stripComments(text).replaceAll(",(\\s*[}\\]])", "$1").strip();
        if (cleaned.startsWith("\uFEFF")) cleaned = cleaned.substring(1).strip();
        try {
            return JsonParser.parseString(cleaned).getAsJsonObject();
        } catch (JsonSyntaxException e) {
            throw new IllegalArgumentException("invalid config JSON: " + e.getMessage(), e);
        }
    }

    static String stripComments(String text) {
        StringBuilder out = new StringBuilder(text.length());
        boolean inString = false, escape = false;
        int i = 0;
        while (i < text.length()) {
            char c = text.charAt(i);
            if (inString) {
                out.append(c);
                if (escape) escape = false;
                else if (c == '\\') escape = true;
                else if (c == '"') inString = false;
                i++;
                continue;
            }
            if (c == '"') {
                inString = true;
                out.append(c);
                i++;
                continue;
            }
            if (c == '/' && i + 1 < text.length() && text.charAt(i + 1) == '/') {
                while (i < text.length() && text.charAt(i) != '\n') i++;
                continue;
            }
            if (c == '/' && i + 1 < text.length() && text.charAt(i + 1) == '*') {
                i += 2;
                while (i + 1 < text.length() && !(text.charAt(i) == '*' && text.charAt(i + 1) == '/')) i++;
                i = Math.min(text.length(), i + 2);
                continue;
            }
            out.append(c);
            i++;
        }
        return out.toString();
    }
}
