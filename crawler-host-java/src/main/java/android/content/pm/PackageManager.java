package android.content.pm;

import java.util.ArrayList;
import java.util.List;

public class PackageManager {
    public static final int GET_META_DATA = 128;
    public static final int GET_SIGNATURES = 64;
    public static final int GET_SIGNING_CERTIFICATES = 0x08000000;
    public static final int GET_ACTIVITIES = 1;

    public static class NameNotFoundException extends Exception {
        public NameNotFoundException() { super(); }
        public NameNotFoundException(String name) { super(name); }
    }

    public ApplicationInfo getApplicationInfo(String packageName, int flags) throws NameNotFoundException {
        ApplicationInfo info = new ApplicationInfo();
        info.packageName = packageName;
        info.name = packageName;
        info.sourceDir = "";
        info.dataDir = "";
        info.nonLocalizedLabel = "TVBox";
        return info;
    }

    public PackageInfo getPackageInfo(String packageName, int flags) throws NameNotFoundException {
        PackageInfo info = new PackageInfo();
        info.packageName = packageName;
        info.applicationInfo = getApplicationInfo(packageName, flags);
        info.signatures = new Signature[]{new Signature(new byte[]{1, 2, 3, 4})};
        return info;
    }

    public CharSequence getApplicationLabel(ApplicationInfo info) {
        return info == null || info.nonLocalizedLabel == null ? "TVBox" : info.nonLocalizedLabel;
    }

    public List<ApplicationInfo> getInstalledApplications(int flags) {
        return new ArrayList<>();
    }

    public String[] getPackagesForUid(int uid) {
        return new String[0];
    }

    public int checkPermission(String permName, String pkgName) {
        return 0;
    }
}
