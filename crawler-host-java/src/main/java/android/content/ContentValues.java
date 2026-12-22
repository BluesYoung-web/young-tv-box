package android.content;

import java.util.LinkedHashMap;
import java.util.Map;

public class ContentValues {
    private final Map<String, Object> values = new LinkedHashMap<>();

    public ContentValues() {}
    public ContentValues(ContentValues other) { if (other != null) values.putAll(other.values); }

    public void put(String key, String value) { values.put(key, value); }
    public void put(String key, Byte value) { values.put(key, value); }
    public void put(String key, Short value) { values.put(key, value); }
    public void put(String key, Integer value) { values.put(key, value); }
    public void put(String key, Long value) { values.put(key, value); }
    public void put(String key, Float value) { values.put(key, value); }
    public void put(String key, Double value) { values.put(key, value); }
    public void put(String key, Boolean value) { values.put(key, value); }
    public void put(String key, byte[] value) { values.put(key, value); }
    public void putNull(String key) { values.put(key, null); }

    public void putAll(ContentValues other) { if (other != null) values.putAll(other.values); }
    public String getAsString(String key) { Object v = values.get(key); return v == null ? null : v.toString(); }
    public Long getAsLong(String key) { Object v = values.get(key); return v instanceof Number ? ((Number) v).longValue() : null; }
    public Integer getAsInteger(String key) { Object v = values.get(key); return v instanceof Number ? ((Number) v).intValue() : null; }
    public Double getAsDouble(String key) { Object v = values.get(key); return v instanceof Number ? ((Number) v).doubleValue() : null; }
    public Float getAsFloat(String key) { Object v = values.get(key); return v instanceof Number ? ((Number) v).floatValue() : null; }
    public Boolean getAsBoolean(String key) { Object v = values.get(key); return v == null ? null : Boolean.parseBoolean(v.toString()); }
    public byte[] getAsByteArray(String key) { Object v = values.get(key); return v instanceof byte[] ? (byte[]) v : null; }
    public boolean containsKey(String key) { return values.containsKey(key); }
    public void remove(String key) { values.remove(key); }
    public void clear() { values.clear(); }
    public int size() { return values.size(); }
    public Map<String, Object> valueSet() { return new LinkedHashMap<>(values); }
}
