package android.webkit;

import java.util.HashMap;
import java.util.Map;

public class CookieManager {
    private static final CookieManager INSTANCE = new CookieManager();
    private final Map<String, String> cookies = new HashMap<>();

    public static CookieManager getInstance() { return INSTANCE; }
    public void setAcceptCookie(boolean accept) {}
    public void setCookie(String url, String value) { if (url != null) cookies.put(url, value); }
    public String getCookie(String url) { return url == null ? null : cookies.get(url); }
    public void removeAllCookies(ValueCallback<Boolean> callback) {
        cookies.clear();
        if (callback != null) callback.onReceiveValue(true);
    }
    public void flush() {}
}
