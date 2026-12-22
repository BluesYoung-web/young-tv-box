package android.content.res;

import java.io.*;
import java.util.ArrayList;
import java.util.List;

public class AssetManager {
    private final File root;
    public AssetManager(File root) { this.root = root; }
    public InputStream open(String name) throws IOException {
        File f = new File(root, "assets/" + name);
        System.out.println("[stub] AssetManager.open " + name + " -> " + f + " exists=" + f.exists());
        return new FileInputStream(f);
    }
    public String[] list(String path) throws IOException {
        File dir = new File(root, "assets/" + path);
        String[] n = dir.list();
        return n == null ? new String[0] : n;
    }
}
