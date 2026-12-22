package android.widget;

import android.content.Context;

public class Toast {
    public static final int LENGTH_SHORT = 0;
    public static final int LENGTH_LONG = 1;
    private final CharSequence text;

    private Toast(CharSequence text) {
        this.text = text;
    }

    public static Toast makeText(Context context, CharSequence text, int duration) {
        return new Toast(text);
    }

    public static Toast makeText(Context context, int resId, int duration) {
        return new Toast("res:" + resId);
    }

    public void setGravity(int gravity, int xOffset, int yOffset) {
    }

    public void show() {
        if (text != null) box.youngtv.host.LogStore.append("[toast] " + text);
    }

    public void cancel() {
    }

    public void setText(CharSequence text) {
    }
}
