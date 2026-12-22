package android.os;

import java.util.HashMap;
import java.util.Map;

public class Bundle {
    private final Map<String, Object> map = new HashMap<>();
    public void putString(String k, String v) { map.put(k, v); }
    public String getString(String k) { Object v = map.get(k); return v == null ? null : v.toString(); }
    public String getString(String k, String def) { Object v = map.get(k); return v == null ? def : v.toString(); }
    public void putInt(String k, int v) { map.put(k, v); }
    public int getInt(String k) { Object v = map.get(k); return v instanceof Number ? ((Number) v).intValue() : 0; }
    public void putBoolean(String k, boolean v) { map.put(k, v); }
    public boolean getBoolean(String k) { Object v = map.get(k); return v instanceof Boolean && (Boolean) v; }
    public void putSerializable(String k, java.io.Serializable v) { map.put(k, v); }
    public Object get(String k) { return map.get(k); }
}
