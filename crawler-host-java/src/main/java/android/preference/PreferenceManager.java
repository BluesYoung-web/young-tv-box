package android.preference;

import android.content.Context;
import android.content.SharedPreferences;

public class PreferenceManager {
    public static final String KEY_HAS_SET_DEFAULT_VALUES = "_has_set_default_values";

    public static SharedPreferences getDefaultSharedPreferences(Context context) {
        return context.getSharedPreferences(context.getPackageName() + "_preferences", Context.MODE_PRIVATE);
    }

    public static void setDefaultValues(Context context, int resId, boolean readAgain) {
    }

    public static void setDefaultValues(Context context, String packageName, int resId, boolean readAgain) {
    }
}
