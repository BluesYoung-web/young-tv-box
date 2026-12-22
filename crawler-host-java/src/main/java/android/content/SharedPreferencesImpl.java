package android.content;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Properties;
import java.util.Set;

/** File-backed SharedPreferences implementation used by the Android context stub. */
public final class SharedPreferencesImpl implements SharedPreferences {
    private final File file;
    private final Map<String, String> values = new HashMap<>();
    private final Set<OnSharedPreferenceChangeListener> listeners = new HashSet<>();

    public SharedPreferencesImpl(File file) {
        this.file = file;
        load();
    }

    private synchronized void load() {
        values.clear();
        if (file == null || !file.isFile()) return;
        Properties props = new Properties();
        try (FileInputStream in = new FileInputStream(file)) {
            props.load(in);
        } catch (Exception ignored) {
            return;
        }
        for (String key : props.stringPropertyNames()) {
            values.put(key, props.getProperty(key));
        }
    }

    private synchronized void save() {
        if (file == null) return;
        File parent = file.getParentFile();
        if (parent != null) parent.mkdirs();
        Properties props = new Properties();
        props.putAll(values);
        try (FileOutputStream out = new FileOutputStream(file)) {
            props.store(out, "youngtv");
        } catch (Exception ignored) {
        }
    }

    private synchronized String raw(String key) {
        return values.get(key);
    }

    @Override
    public Map<String, ?> getAll() {
        synchronized (this) {
            return new HashMap<>(values);
        }
    }

    @Override
    public String getString(String key, String defValue) {
        String value = raw(key);
        return value == null ? defValue : value;
    }

    @Override
    public Set<String> getStringSet(String key, Set<String> defValues) {
        return defValues;
    }

    @Override
    public int getInt(String key, int defValue) {
        try {
            String v = raw(key);
            return v == null ? defValue : Integer.parseInt(v);
        } catch (Exception e) {
            return defValue;
        }
    }

    @Override
    public long getLong(String key, long defValue) {
        try {
            String v = raw(key);
            return v == null ? defValue : Long.parseLong(v);
        } catch (Exception e) {
            return defValue;
        }
    }

    @Override
    public float getFloat(String key, float defValue) {
        try {
            String v = raw(key);
            return v == null ? defValue : Float.parseFloat(v);
        } catch (Exception e) {
            return defValue;
        }
    }

    @Override
    public boolean getBoolean(String key, boolean defValue) {
        String v = raw(key);
        return v == null ? defValue : Boolean.parseBoolean(v);
    }

    @Override
    public boolean contains(String key) {
        return raw(key) != null;
    }

    @Override
    public Editor edit() {
        return new EditorImpl();
    }

    @Override
    public void registerOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener listener) {
        synchronized (listeners) {
            listeners.add(listener);
        }
    }

    @Override
    public void unregisterOnSharedPreferenceChangeListener(OnSharedPreferenceChangeListener listener) {
        synchronized (listeners) {
            listeners.remove(listener);
        }
    }

    private final class EditorImpl implements Editor {
        private final Map<String, String> pending = new HashMap<>();
        private final Set<String> removed = new HashSet<>();
        private boolean clear;

        private Editor set(String key, String value) {
            if (value == null) {
                removed.add(key);
                pending.remove(key);
            } else {
                pending.put(key, value);
                removed.remove(key);
            }
            return this;
        }

        @Override public Editor putString(String key, String value) { return set(key, value); }
        @Override public Editor putStringSet(String key, Set<String> values) { return this; }
        @Override public Editor putInt(String key, int value) { return set(key, Integer.toString(value)); }
        @Override public Editor putLong(String key, long value) { return set(key, Long.toString(value)); }
        @Override public Editor putFloat(String key, float value) { return set(key, Float.toString(value)); }
        @Override public Editor putBoolean(String key, boolean value) { return set(key, Boolean.toString(value)); }
        @Override public Editor remove(String key) { removed.add(key); pending.remove(key); return this; }
        @Override public Editor clear() { clear = true; pending.clear(); removed.clear(); return this; }

        @Override
        public boolean commit() {
            synchronized (SharedPreferencesImpl.this) {
                if (clear) values.clear();
                for (String key : removed) values.remove(key);
                values.putAll(pending);
                save();
            }
            return true;
        }

        @Override
        public void apply() {
            commit();
        }
    }
}
