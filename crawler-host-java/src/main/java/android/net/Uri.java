package android.net;

import java.io.UnsupportedEncodingException;
import java.net.URI;
import java.net.URLDecoder;
import java.net.URLEncoder;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

public class Uri {
    private final String raw;
    private final Map<String, List<String>> params = new LinkedHashMap<>();

    private Uri(String raw) {
        this.raw = raw == null ? "" : raw;
        int q = this.raw.indexOf('?');
        if (q >= 0) {
            String query = this.raw.substring(q + 1);
            int hash = query.indexOf('#');
            if (hash >= 0) query = query.substring(0, hash);
            for (String pair : query.split("&")) {
                if (pair.isEmpty()) continue;
                int eq = pair.indexOf('=');
                String k = eq < 0 ? pair : pair.substring(0, eq);
                String v = eq < 0 ? "" : pair.substring(eq + 1);
                params.computeIfAbsent(dec(k), x -> new ArrayList<>()).add(dec(v));
            }
        }
    }

    private static String dec(String s) {
        try {
            return URLDecoder.decode(s, "UTF-8");
        } catch (Exception e) {
            return s;
        }
    }

    private static String enc(String s) {
        try {
            return URLEncoder.encode(s, "UTF-8").replace("+", "%20");
        } catch (UnsupportedEncodingException e) {
            return s;
        }
    }

    public static Uri parse(String uriString) {
        return new Uri(uriString);
    }

    public String getQueryParameter(String key) {
        List<String> values = params.get(key);
        return values == null || values.isEmpty() ? null : values.get(0);
    }

    public String getQueryParameter(String key, String def) {
        String v = getQueryParameter(key);
        return v == null ? def : v;
    }

    public String getHost() {
        try {
            return URI.create(raw).getHost();
        } catch (Exception e) {
            return null;
        }
    }

    public String getPath() {
        try {
            return URI.create(raw).getPath();
        } catch (Exception e) {
            return null;
        }
    }

    public String getScheme() {
        int i = raw.indexOf(':');
        return i < 0 ? null : raw.substring(0, i);
    }

    public String getAuthority() {
        int i = raw.indexOf("://");
        if (i < 0) return null;
        String rest = raw.substring(i + 3);
        int end = rest.length();
        for (char c : new char[]{'/', '?', '#'}) {
            int k = rest.indexOf(c);
            if (k >= 0 && k < end) end = k;
        }
        return rest.substring(0, end);
    }

    public String getQuery() {
        int q = raw.indexOf('?');
        if (q < 0) return null;
        String s = raw.substring(q + 1);
        int hash = s.indexOf('#');
        return hash < 0 ? s : s.substring(0, hash);
    }

    public Builder buildUpon() {
        Builder b = new Builder(raw);
        return b;
    }

    public static Builder builder() {
        return new Builder("");
    }

    @Override
    public String toString() {
        return raw;
    }

    public static final class Builder {
        private String base;
        private final Map<String, List<String>> params = new LinkedHashMap<>();

        Builder(String base) {
            this.base = base == null ? "" : base;
            int q = base.indexOf('?');
            if (q >= 0) {
                String query = base.substring(q + 1);
                for (String pair : query.split("&")) {
                    if (pair.isEmpty()) continue;
                    int eq = pair.indexOf('=');
                    String k = eq < 0 ? pair : pair.substring(0, eq);
                    String v = eq < 0 ? "" : pair.substring(eq + 1);
                    params.computeIfAbsent(dec(k), x -> new ArrayList<>()).add(dec(v));
                }
                this.base = base.substring(0, q);
            }
        }

        public Builder scheme(String s) {
            int i = base.indexOf(':');
            base = i < 0 ? s + ":" + base : s + base.substring(i);
            return this;
        }

        public Builder authority(String s) {
            int i = base.indexOf("://");
            String rest = i < 0 ? base : base.substring(i + 3);
            int slash = rest.indexOf('/');
            base = (i < 0 ? "://" : base.substring(0, i + 3)) + s + (slash < 0 ? "" : rest.substring(slash));
            return this;
        }

        public Builder appendPath(String seg) {
            if (base.endsWith("/")) base = base.substring(0, base.length() - 1);
            base = base + "/" + enc(seg);
            return this;
        }

        public Builder appendQueryParameter(String key, String value) {
            params.computeIfAbsent(key, x -> new ArrayList<>()).add(value == null ? "" : value);
            return this;
        }

        public Builder clearQuery() {
            params.clear();
            return this;
        }

        public Uri build() {
            StringBuilder sb = new StringBuilder(base);
            char sep = base.contains("?") ? '&' : '?';
            for (Map.Entry<String, List<String>> e : params.entrySet()) {
                for (String v : e.getValue()) {
                    sb.append(sep).append(enc(e.getKey())).append('=').append(enc(v));
                    sep = '&';
                }
            }
            return new Uri(sb.toString());
        }
    }
}
