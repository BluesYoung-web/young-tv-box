package android.content.pm;

import android.os.Bundle;

public class ApplicationInfo extends PackageItemInfo {
    public String sourceDir;
    public String dataDir;
    public String processName;
    public int targetSdkVersion = 33;
    public int minSdkVersion = 21;
    public int uid;
    public int flags;
    public Bundle metaData;
    public int theme;
}
