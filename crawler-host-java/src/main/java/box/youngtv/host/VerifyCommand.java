package box.youngtv.host;

import android.app.Application;
import com.github.catvod.crawler.Spider;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import okhttp3.OkHttpClient;
import okhttp3.Request;
import okhttp3.Response;
import org.json.JSONArray;
import org.json.JSONObject;

import java.io.File;
import java.io.IOException;
import java.net.URLClassLoader;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.HashMap;
import java.util.Locale;
import java.util.concurrent.TimeUnit;

public final class VerifyCommand {
    private static final OkHttpClient HTTP = new OkHttpClient.Builder()
            .connectTimeout(20, TimeUnit.SECONDS)
            .readTimeout(60, TimeUnit.SECONDS)
            .followRedirects(true)
            .build();

    private VerifyCommand() {}

    public static int run(String configSource, File workDir, String preferredApi) {
        try {
            workDir.mkdirs();
            byte[] raw = read(configSource);
            ConfigDecoder.Decoded decoded = ConfigDecoder.decode(raw);
            JsonObject config = ConfigDecoder.parseObject(decoded.text);
            String spiderSpec = config.has("spider") ? config.get("spider").getAsString() : null;
            System.out.println("config format=" + decoded.format + " bytes=" + raw.length
                    + " sites=" + (config.has("sites") ? config.getAsJsonArray("sites").size() : 0)
                    + " spider=" + spiderSpec);
            if (spiderSpec == null || spiderSpec.isBlank()) throw new IllegalStateException("config has no spider");

            SpiderSource source = downloadSpider(spiderSpec, new File(workDir, "spider.zip"));
            File convertedJar = new File(workDir, "spider-converted.jar");
            SpiderPreparer.Prepared prepared = SpiderPreparer.prepare(source.file, new File(workDir, "prepare"), convertedJar);
            System.out.println("prepared dexes=" + prepared.dexes + " jar=" + convertedJar);

            String api = selectApi(config, prepared.jar, preferredApi);
            if (api == null) throw new IllegalStateException("no runnable csp site class found in " + convertedJar);
            JsonObject site = findSite(config, api);
            String className = resolveClassName(prepared.jar, api);
            System.out.println("site api=" + api + " class=" + className + " ext=" + extOf(site));

            URLClassLoader loader = new URLClassLoader(new java.net.URL[]{convertedJar.toURI().toURL()},
                    VerifyCommand.class.getClassLoader());
            Application app = new Application(new File(workDir, "appdata"), "com.github.catvod.spider");
            Class<?> clazz = loader.loadClass(className);
            Object instance = clazz.getDeclaredConstructor().newInstance();
            Spider spider = (Spider) instance;
            spider.init(app, extOf(site));

            String home = spider.homeContent(false);
            if (home == null || home.isBlank()) throw new IllegalStateException("homeContent returned empty");
            Files.writeString(new File(workDir, "home.json").toPath(), home);
            JSONObject homeJson = new JSONObject(home);
            JSONArray classes = homeJson.optJSONArray("class");
            int homeLists = homeJson.optJSONArray("list") == null ? 0 : homeJson.optJSONArray("list").length();
            String tid = null;
            if (classes != null && classes.length() > 0) {
                JSONObject first = classes.getJSONObject(0);
                tid = first.optString("type_id", first.optString("id", null));
            }
            System.out.println("homeContent len=" + home.length() + " classes="
                    + (classes == null ? 0 : classes.length()) + " list=" + homeLists + " firstTid=" + tid);
            if ((classes == null || classes.length() == 0) && homeLists == 0) {
                throw new IllegalStateException("homeContent JSON has neither class nor list");
            }
            if (tid == null || tid.isBlank()) tid = "1";
            String category = spider.categoryContent(tid, "1", false, new HashMap<>());
            if (category == null || category.isBlank()) throw new IllegalStateException("categoryContent returned empty");
            Files.writeString(new File(workDir, "category.json").toPath(), category);
            JSONObject categoryJson = new JSONObject(category);
            JSONArray list = categoryJson.optJSONArray("list");
            int count = list == null ? 0 : list.length();
            System.out.println("categoryContent tid=" + tid + " len=" + category.length() + " list=" + count);
            if (count == 0) throw new IllegalStateException("categoryContent list is empty");
            System.out.println("VERIFY_OK api=" + api + " class=" + className + " list=" + count);
            return 0;
        } catch (Throwable t) {
            System.out.println("VERIFY_FAIL: " + t);
            t.printStackTrace(System.out);
            return 1;
        }
    }

    private static final class SpiderSource {
        final File file;
        final String md5;
        SpiderSource(File file, String md5) { this.file = file; this.md5 = md5; }
    }

    private static SpiderSource downloadSpider(String spec, File target) throws Exception {
        String url = spec;
        String md5 = null;
        int marker = spec.indexOf(";md5;");
        if (marker >= 0) {
            url = spec.substring(0, marker);
            md5 = spec.substring(marker + 5).trim().toLowerCase(Locale.ROOT);
        }
        byte[] data = read(url);
        if (md5 != null) {
            String actual = md5hex(data);
            if (!md5.equals(actual)) {
                throw new IllegalStateException("spider md5 mismatch: expected " + md5 + " got " + actual + " (" + data.length + "B)");
            }
            System.out.println("spider md5 ok " + actual + " bytes=" + data.length);
        }
        Files.write(target.toPath(), data);
        return new SpiderSource(target, md5);
    }

    private static byte[] read(String source) throws IOException {
        if (source.startsWith("http://") || source.startsWith("https://")) {
            Request req = new Request.Builder().url(source).header("User-Agent", "okhttp/3.12.0").build();
            try (Response resp = HTTP.newCall(req).execute()) {
                if (!resp.isSuccessful()) throw new IOException("HTTP " + resp.code() + " for " + source);
                okhttp3.ResponseBody body = resp.body();
                return body == null ? new byte[0] : body.bytes();
            }
        }
        return Files.readAllBytes(new File(source).toPath());
    }

    private static String selectApi(JsonObject config, File jar, String preferred) throws IOException {
        java.util.Set<String> entries;
        try (java.util.zip.ZipFile zf = new java.util.zip.ZipFile(jar)) {
            entries = zf.stream().map(java.util.zip.ZipEntry::getName).collect(java.util.stream.Collectors.toSet());
        }
        JsonArray sites = config.getAsJsonArray("sites");
        for (JsonElement el : sites) {
            JsonObject site = el.getAsJsonObject();
            String api = site.has("api") ? site.get("api").getAsString() : "";
            if (preferred != null && !preferred.isBlank() && !api.equals(preferred)) continue;
            if (!api.startsWith("csp_")) continue;
            if (candidateClassNames(api, entries) != null) return api;
        }
        return null;
    }

    private static String candidateClassNames(String api, java.util.Set<String> entries) {
        String base = api.substring("csp_".length());
        java.util.List<String> names = new java.util.ArrayList<>();
        if (base.endsWith("Guard")) {
            names.add("com/github/catvod/spider/" + base.substring(0, base.length() - "Guard".length()) + ".class");
        }
        names.add("com/github/catvod/spider/" + base + ".class");
        if (!base.endsWith("Guard")) names.add("com/github/catvod/spider/" + base + "Guard.class");
        for (String n : names) if (entries.contains(n)) return n;
        return null;
    }

    private static String resolveClassName(File jar, String api) throws IOException {
        java.util.Set<String> entries;
        try (java.util.zip.ZipFile zf = new java.util.zip.ZipFile(jar)) {
            entries = zf.stream().map(java.util.zip.ZipEntry::getName).collect(java.util.stream.Collectors.toSet());
        }
        String hit = candidateClassNames(api, entries);
        if (hit == null) throw new IllegalStateException("class for " + api + " not found in " + jar);
        return hit.substring(0, hit.length() - ".class".length()).replace('/', '.');
    }

    private static JsonObject findSite(JsonObject config, String api) {
        for (JsonElement el : config.getAsJsonArray("sites")) {
            JsonObject site = el.getAsJsonObject();
            if (api.equals(site.has("api") ? site.get("api").getAsString() : "")) return site;
        }
        return new JsonObject();
    }

    private static String extOf(JsonObject site) {
        if (site == null || !site.has("ext") || site.get("ext").isJsonNull()) return "";
        JsonElement ext = site.get("ext");
        return ext.isJsonPrimitive() ? ext.getAsString() : ext.toString();
    }

    static String md5hex(byte[] data) throws Exception {
        MessageDigest md = MessageDigest.getInstance("MD5");
        byte[] d = md.digest(data);
        StringBuilder sb = new StringBuilder();
        for (byte b : d) sb.append(String.format("%02x", b));
        return sb.toString();
    }
}
