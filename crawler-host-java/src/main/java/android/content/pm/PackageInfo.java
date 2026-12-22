package android.content.pm;

import java.util.Arrays;

public class PackageInfo {
    public String packageName;
    public String versionName = "1.0.0";
    public long versionCode = 1;
    public int versionCodeMajor;
    public ApplicationInfo applicationInfo;
    public Signature[] signatures;
    public int[] requestedPermissions;
}
