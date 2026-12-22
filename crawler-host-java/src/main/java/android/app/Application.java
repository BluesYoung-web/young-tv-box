package android.app;

import android.content.Context;
import android.os.Bundle;
import java.io.File;

public class Application extends Context {
    public interface ActivityLifecycleCallbacks {
        void onActivityCreated(Activity activity, Bundle savedInstanceState);
        void onActivityStarted(Activity activity);
        void onActivityResumed(Activity activity);
        void onActivityPaused(Activity activity);
        void onActivityStopped(Activity activity);
        void onActivitySaveInstanceState(Activity activity, Bundle outState);
        void onActivityDestroyed(Activity activity);
    }

    public Application() { super(); }
    public Application(File baseDir, String pkg) { super(baseDir, pkg); }
    public Application(File baseDir, String pkg, File assetsDir) { super(baseDir, pkg, assetsDir); }

    public void registerActivityLifecycleCallbacks(ActivityLifecycleCallbacks callback) {}
    public void unregisterActivityLifecycleCallbacks(ActivityLifecycleCallbacks callback) {}
    public void onTerminate() {}
}
