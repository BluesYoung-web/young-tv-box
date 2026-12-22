package android.webkit;

import android.content.Context;
import android.view.View;

/** Minimal WebView stand-in: enough for spiders that touch settings or load URLs. */
public class WebView extends View {
    private final WebSettings settings = new WebSettings();
    private String url = "";
    private WebViewClient client;

    public WebView(Context context) {
        super();
    }

    public WebSettings getSettings() {
        return settings;
    }

    public void loadUrl(String url) {
        this.url = url;
        System.out.println("[stub] WebView.loadUrl " + url);
    }

    public void loadUrl(String url, java.util.Map<String, String> headers) {
        loadUrl(url);
    }

    public void loadData(String data, String mimeType, String encoding) {
    }

    public void evaluateJavascript(String script, ValueCallback<String> result) {
        if (result != null) result.onReceiveValue("null");
    }

    public void setWebViewClient(WebViewClient client) {
        this.client = client;
    }

    public void setWebChromeClient(WebChromeClient client) {
    }

    public void addJavascriptInterface(Object object, String name) {
    }

    public void destroy() {
    }

    public void stopLoading() {
    }

    public void reload() {
    }

    public String getUrl() {
        return url;
    }

    public void setVisibility(int visibility) {
    }
}
