package android.webkit;

public class WebSettings {
    private String userAgent = "Mozilla/5.0 (Linux; Android 11; Pixel 5) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/110.0.0.0 Mobile Safari/537.36";
    private boolean javaScriptEnabled = true;

    public String getUserAgentString() { return userAgent; }
    public void setUserAgentString(String ua) { if (ua != null) userAgent = ua; }
    public void setJavaScriptEnabled(boolean enabled) { javaScriptEnabled = enabled; }
    public boolean getJavaScriptEnabled() { return javaScriptEnabled; }
    public void setDomStorageEnabled(boolean enabled) {}
    public void setDatabaseEnabled(boolean enabled) {}
    public void setAllowFileAccess(boolean enabled) {}
    public void setAllowContentAccess(boolean enabled) {}
    public void setLoadsImagesAutomatically(boolean enabled) {}
    public void setBlockNetworkImage(boolean enabled) {}
    public void setMediaPlaybackRequiresUserGesture(boolean enabled) {}
    public void setSupportZoom(boolean enabled) {}
    public void setBuiltInZoomControls(boolean enabled) {}
    public void setUseWideViewPort(boolean enabled) {}
    public void setLoadWithOverviewMode(boolean enabled) {}
    public void setCacheMode(int mode) {}
    public void setJavaScriptCanOpenWindowsAutomatically(boolean enabled) {}
}
