package android.content;

import android.net.Uri;
import java.util.HashMap;
import java.util.Map;

public class Intent {
    private final Map<String, Object> extras = new HashMap<>();
    private String action;
    private Uri data;
    public Intent() {}
    public Intent(String action) { this.action = action; }
    public Intent(String action, Uri uri) { this.action = action; this.data = uri; }
    public String getAction() { return action; }
    public Uri getData() { return data; }
    public Intent putExtra(String k, String v) { extras.put(k, v); return this; }
    public Intent putExtra(String k, int v) { extras.put(k, v); return this; }
    public Intent putExtra(String k, boolean v) { extras.put(k, v); return this; }
    public String getStringExtra(String k) { Object v = extras.get(k); return v == null ? null : v.toString(); }
    public int getIntExtra(String k, int def) { Object v = extras.get(k); return v instanceof Number ? ((Number) v).intValue() : def; }
    public boolean getBooleanExtra(String k, boolean def) { Object v = extras.get(k); return v instanceof Boolean ? (Boolean) v : def; }
    public void setAction(String a) { this.action = a; }
    public void setData(Uri u) { this.data = u; }
}
