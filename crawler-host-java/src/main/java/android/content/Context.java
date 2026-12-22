package android.content;

import java.io.File;

public class Context {
    public static final int MODE_PRIVATE = 0;
    private final File baseDir;
    private final String packageName;
    private final File assetsDir;

    public Context() {
        this(new File(System.getProperty("youngtv.workdir", "/tmp/youngtv-jvm")), "com.github.catvod.spider");
    }

    public Context(File baseDir, String packageName) {
        this(baseDir, packageName, null);
    }

    public Context(File baseDir, String packageName, File assetsDir) {
        this.baseDir = baseDir;
        this.packageName = packageName;
        this.assetsDir = assetsDir;
        baseDir.mkdirs();
    }

    public File getCacheDir() {
        File f = new File(baseDir, "cache");
        f.mkdirs();
        System.out.println("[stub] Context.getCacheDir -> " + f);
        return f;
    }

    public File getCodeCacheDir() {
        File f = new File(baseDir, "code_cache");
        f.mkdirs();
        System.out.println("[stub] Context.getCodeCacheDir -> " + f);
        return f;
    }

    public File getFilesDir() {
        File f = new File(baseDir, "files");
        f.mkdirs();
        return f;
    }

    public File getExternalCacheDir() {
        return getCacheDir();
    }

    public File getExternalFilesDir(String type) {
        return getFilesDir();
    }

    public File getDir(String name, int mode) {
        File f = new File(baseDir, "app_" + name);
        f.mkdirs();
        return f;
    }

    public String getPackageName() {
        return packageName;
    }

    public Context getApplicationContext() {
        return this;
    }

    public ClassLoader getClassLoader() {
        return Context.class.getClassLoader();
    }

    public android.content.res.AssetManager getAssets() {
        if (assetsDir != null) return new android.content.res.AssetManager(assetsDir);
        return new android.content.res.AssetManager(baseDir);
    }

    public SharedPreferences getSharedPreferences(String name, int mode) {
        return new SharedPreferencesImpl(new File(getFilesDir(), "shared_" + name + ".properties"));
    }

    public android.content.pm.PackageManager getPackageManager() {
        return new android.content.pm.PackageManager();
    }

    public android.content.pm.ApplicationInfo getApplicationInfo() {
        try {
            return getPackageManager().getApplicationInfo(packageName, 0);
        } catch (android.content.pm.PackageManager.NameNotFoundException e) {
            return new android.content.pm.ApplicationInfo();
        }
    }

    public android.content.ComponentName getComponentName() {
        return new android.content.ComponentName(packageName, packageName + ".MainActivity");
    }

    public java.io.File getDatabasePath(String name) {
        java.io.File dir = new java.io.File(baseDir, "databases");
        dir.mkdirs();
        return new java.io.File(dir, name);
    }

    public String getString(int resId) { return ""; }
    public String getPackageResourcePath() { return ""; }
    public String getPackageCodePath() { return ""; }
}
