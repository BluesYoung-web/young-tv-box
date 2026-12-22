package android.content.pm;

public class PackageItemInfo {
    public String name;
    public String packageName;
    public int labelRes;
    public int icon;
    public String nonLocalizedLabel;

    public CharSequence loadLabel(PackageManager pm) {
        if (nonLocalizedLabel != null) return nonLocalizedLabel;
        return name == null ? "" : name;
    }
}
