package box.youngtv.host;

import com.github.catvod.crawler.Spider;
import android.app.Application;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.lang.reflect.Method;
import java.net.URLClassLoader;
import java.util.HashMap;

public final class SpiderProbe {
    public static void main(String[] args) throws Exception {
        File dex = new File(args[0]);
        File jar = new File(args[1]);
        if (!Boolean.getBoolean("youngtv.skipConvert") && (!jar.isFile() || jar.lastModified() < dex.lastModified())) {
            DexConverter.convert(dex, jar);
            System.out.println("converted " + dex + " -> " + jar + " (" + jar.length() + "B)");
        }
        String className = args[2];
        String mode = args[3];
        File work = new File(args[4]);
        work.mkdirs();

        URLClassLoader cl = new URLClassLoader(new java.net.URL[]{ jar.toURI().toURL() }, SpiderProbe.class.getClassLoader());
        Class<?> clazz = cl.loadClass(className);
        Object spider = clazz.getDeclaredConstructor().newInstance();
        Spider s = (Spider) spider;
        Application app = new Application(work, "com.github.catvod.spider");
        s.init(app, "");

        String home = s.homeContent(false);
        System.out.println("HOME len=" + home.length());
        if (mode.equals("home")) {
            System.out.println(home);
            return;
        }
        JSONObject homeJson = new JSONObject(home);
        JSONArray classes = homeJson.optJSONArray("class");
        if (classes == null || classes.length() == 0) {
            System.out.println("no classes in home: " + home.substring(0, Math.min(300, home.length())));
            return;
        }
        JSONObject first = classes.getJSONObject(0);
        String tid = first.optString("id", first.optString("type_id", "1"));
        System.out.println("first class: " + first);
        String cat = s.categoryContent(tid, "1", false, new HashMap<>());
        System.out.println("CATEGORY len=" + cat.length());
        JSONObject catJson = new JSONObject(cat);
        JSONArray list = catJson.optJSONArray("list");
        System.out.println("CATEGORY list size=" + (list == null ? -1 : list.length()));
        if (list != null && list.length() > 0) {
            System.out.println("first item: " + list.getJSONObject(0));
        }
        if (mode.equals("search")) {
            JSONArray cls2 = homeJson.optJSONArray("class");
            String keyword = args.length > 5 ? args[5] : "庆余年";
            String search = s.searchContent(keyword, false);
            System.out.println("SEARCH len=" + search.length());
            JSONObject sj = new JSONObject(search);
            JSONArray sl = sj.optJSONArray("list");
            System.out.println("SEARCH list size=" + (sl == null ? -1 : sl.length()));
            if (sl != null && sl.length() > 0) System.out.println("first search item: " + sl.getJSONObject(0));
        }
    }
}
