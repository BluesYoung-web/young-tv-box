package android.os;

import java.io.File;

public class Environment {
    public static final String DIRECTORY_MOVIES = "Movies";
    public static final String DIRECTORY_DOWNLOADS = "Download";
    public static final String DIRECTORY_PICTURES = "Pictures";
    public static String getExternalStorageState() { return "mounted"; }
    public static File getExternalStorageDirectory() { return new File(System.getProperty("youngtv.workdir", "/tmp/youngtv-jvm"), "sdcard"); }
    public static File getExternalStoragePublicDirectory(String type) { return new File(getExternalStorageDirectory(), type); }
    public static File getDataDirectory() { return new File(System.getProperty("youngtv.workdir", "/tmp/youngtv-jvm")); }
    public static File getDownloadCacheDirectory() { return new File(getExternalStorageDirectory(), "cache"); }
}
