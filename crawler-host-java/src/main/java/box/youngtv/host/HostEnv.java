package box.youngtv.host;

import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.Map;

/** Process-wide environment values injected by the host for spiders and stubs. */
public final class HostEnv {
    private static volatile String proxyBase = "";
    private static volatile Map<String, String> defaultHeaders = Collections.emptyMap();

    private HostEnv() {}

    public static void setProxyBase(String base) {
        proxyBase = base == null ? "" : base.trim();
        System.setProperty("youngtv.proxyBase", proxyBase);
    }

    public static String proxyBase() {
        return proxyBase;
    }

    public static void setDefaultHeaders(Map<String, String> headers) {
        defaultHeaders = headers == null
                ? Collections.emptyMap()
                : Collections.unmodifiableMap(new LinkedHashMap<>(headers));
    }

    public static Map<String, String> defaultHeaders() {
        return defaultHeaders;
    }
}
