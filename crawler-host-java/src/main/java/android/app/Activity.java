package android.app;

import android.content.Context;

public class Activity extends Context {
    public Activity() { super(); }
    public void runOnUiThread(Runnable r) { r.run(); }
    public void finish() {}
    public boolean isFinishing() { return false; }
    public void setTitle(CharSequence title) {}
    public android.view.Window getWindow() { return new android.view.Window(); }
    public android.content.Intent getIntent() { return new android.content.Intent(); }
}
