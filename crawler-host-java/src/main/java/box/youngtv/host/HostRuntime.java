package box.youngtv.host;

import android.app.Application;
import com.github.catvod.crawler.Spider;
import com.google.gson.Gson;
import com.google.gson.JsonArray;
import com.google.gson.JsonElement;
import com.google.gson.JsonNull;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.InvocationTargetException;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Base64;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.concurrent.Callable;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicLong;
import java.util.concurrent.locks.ReentrantLock;
import java.util.zip.ZipFile;

/** Jar preparation and site instance registry behind the HTTP host protocol. */
final class HostRuntime {
    private static final Gson GSON = new Gson();
    private static final long DEFAULT_TIMEOUT_MS = 30_000L;

    private final File workDir;
    private final File jarsDir;
    private final Map<String, PreparedJar> jars = new ConcurrentHashMap<>();
    private final Map<String, SiteEntry> sites = new ConcurrentHashMap<>();
    private final Map<String, Object> jarLocks = new ConcurrentHashMap<>();
    private final AtomicLong handleSeq = new AtomicLong();
    private final ExecutorService pool = Executors.newCachedThreadPool(r -> {
        Thread t = new Thread(r, "site-call");
        t.setDaemon(true);
        return t;
    });
    private final long startedAt = System.currentTimeMillis();

    HostRuntime(File workDir) {
        this.workDir = workDir;
        this.jarsDir = new File(workDir, "jars");
        workDir.mkdirs();
        jarsDir.mkdirs();
    }

    Health health() {
        Runtime rt = Runtime.getRuntime();
        return new Health(startedAt, jars.size(), sites.size(), rt.totalMemory() - rt.freeMemory(), rt.maxMemory());
    }

    static final class Health {
        final long startedAt;
        final int jars;
        final int sites;
        final long heapUsed;
        final long heapMax;

        Health(long startedAt, int jars, int sites, long heapUsed, long heapMax) {
            this.startedAt = startedAt;
            this.jars = jars;
            this.sites = sites;
            this.heapUsed = heapUsed;
            this.heapMax = heapMax;
        }
    }

    static final class PreparedJar {
        final String jarKey;
        final File convertedJar;
        final List<String> dexes;
        final Set<String> entries;
        ChildFirstClassLoader loader;

        PreparedJar(String jarKey, File convertedJar, List<String> dexes, Set<String> entries) {
            this.jarKey = jarKey;
            this.convertedJar = convertedJar;
            this.dexes = dexes;
            this.entries = entries;
        }
    }

    static final class SiteEntry {
        final String handle;
        final String jarKey;
        final String api;
        final String className;
        final PreparedJar jar;
        final Spider spider;
        final Application app;
        final String proxyBase;
        final ReentrantLock lock = new ReentrantLock();

        SiteEntry(String handle, String jarKey, String api, String className, PreparedJar jar,
                  Spider spider, Application app, String proxyBase) {
            this.handle = handle;
            this.jarKey = jarKey;
            this.api = api;
            this.className = className;
            this.jar = jar;
            this.spider = spider;
            this.app = app;
            this.proxyBase = proxyBase;
        }
    }

    // ---- /v1/jar/prepare ----

    JsonObject prepareJar(JsonObject req) {
        String path = optString(req, "path", "");
        if (path.isBlank()) return fail("missing path");
        File input = new File(path);
        if (!input.isFile()) return fail("jar not found: " + input);
        String converterVersion = optString(req, "converterVersion", "2");
        String jarKey;
        try {
            jarKey = optString(req, "jarKey", "");
            if (jarKey.isBlank()) jarKey = sha256(input) + "-" + converterVersion;
            if (!jarKey.matches("[A-Za-z0-9._+-]+")) return fail("invalid jarKey");
        } catch (Exception e) {
            return fail("jarKey calculation failed: " + e);
        }
        Object sync = jarLocks.computeIfAbsent(jarKey, k -> new Object());
        synchronized (sync) {
            PreparedJar cached = jars.get(jarKey);
            File cacheRoot = new File(jarsDir, jarKey);
            File converted = new File(cacheRoot, "converted.jar");
            File meta = new File(cacheRoot, "meta.json");
            if (cached != null && converted.isFile()) {
                JsonObject out = preparedJson(cached, true);
                out.addProperty("reused", true);
                return out;
            }
            if (converted.isFile() && meta.isFile()) {
                try {
                    JsonObject m = JsonParser.parseString(Files.readString(meta.toPath())).getAsJsonObject();
                    PreparedJar pj = loadPrepared(jarKey, converted, m);
                    jars.put(jarKey, pj);
                    JsonObject out = preparedJson(pj, true);
                    out.addProperty("reused", true);
                    return out;
                } catch (Throwable t) {
                    LogStore.append("[host] cached jar metadata unusable, rebuilding: " + t);
                }
            }
            try {
                if (cacheRoot.exists()) SpiderPreparer.deleteRecursively(cacheRoot);
                cacheRoot.mkdirs();
                File inputCopy = new File(cacheRoot, "input.zip");
                Files.copy(input.toPath(), inputCopy.toPath());
                File prepareDir = new File(cacheRoot, "prepare");
                SpiderPreparer.Prepared prepared = SpiderPreparer.prepare(inputCopy, prepareDir, converted);
                if (!converted.isFile()) throw new IOException("converted jar missing after prepare");
                JsonObject m = new JsonObject();
                JsonArray dexes = new JsonArray();
                for (String dex : prepared.dexes) dexes.add(dex);
                m.add("dexes", dexes);
                Files.writeString(meta.toPath(), m.toString());
                PreparedJar pj = loadPrepared(jarKey, converted, m);
                jars.put(jarKey, pj);
                LogStore.append("[host] prepared jar " + jarKey + " dexes=" + prepared.dexes);
                JsonObject out = preparedJson(pj, false);
                out.addProperty("reused", false);
                return out;
            } catch (Throwable t) {
                LogStore.append("[host] prepare failed for " + jarKey + ": " + t);
                return fail(trace(t));
            }
        }
    }

    private PreparedJar loadPrepared(String jarKey, File converted, JsonObject meta) throws IOException {
        List<String> dexes = new ArrayList<>();
        if (meta.has("dexes") && meta.get("dexes").isJsonArray()) {
            for (JsonElement e : meta.getAsJsonArray("dexes")) dexes.add(e.getAsString());
        }
        Set<String> entries;
        try (ZipFile zf = new ZipFile(converted)) {
            entries = new java.util.HashSet<>();
            zf.stream().forEach(e -> entries.add(e.getName()));
        }
        return new PreparedJar(jarKey, converted, dexes, entries);
    }

    private JsonObject preparedJson(PreparedJar pj, boolean reused) {
        JsonObject out = new JsonObject();
        out.addProperty("ok", true);
        out.addProperty("jarKey", pj.jarKey);
        out.addProperty("convertedJar", pj.convertedJar.getAbsolutePath());
        JsonArray dexes = new JsonArray();
        for (String dex : pj.dexes) dexes.add(dex);
        out.add("dexes", dexes);
        out.addProperty("reused", reused);
        return out;
    }

    // ---- /v1/site/open ----

    JsonObject openSite(JsonObject req) {
        String jarKey = optString(req, "jarKey", "");
        String api = optString(req, "api", "");
        String ext = optString(req, "ext", "");
        String proxyBase = optString(req, "proxyBase", "");
        if (jarKey.isBlank()) return fail("missing jarKey");
        if (api.isBlank()) return fail("missing api");
        PreparedJar pj = jars.get(jarKey);
        if (pj == null) {
            File converted = new File(new File(jarsDir, jarKey), "converted.jar");
            File meta = new File(new File(jarsDir, jarKey), "meta.json");
            if (!converted.isFile() || !meta.isFile()) return fail("jar not prepared: " + jarKey);
            try {
                pj = loadPrepared(jarKey, converted, JsonParser.parseString(Files.readString(meta.toPath())).getAsJsonObject());
                jars.put(jarKey, pj);
            } catch (Throwable t) {
                return fail("jar load failed: " + trace(t));
            }
        }
        PreparedJar jar = pj;
        synchronized (jarLocks.computeIfAbsent(jarKey, k -> new Object())) {
            try {
                if (jar.loader == null) {
                    jar.loader = new ChildFirstClassLoader(new URL[]{jar.convertedJar.toURI().toURL()}, HostServer.class.getClassLoader());
                }
                String classPath = resolveClassEntry(jar.entries, api);
                String className = classPath.substring(0, classPath.length() - ".class".length()).replace('/', '.');
                String handle = "site-" + handleSeq.incrementAndGet();
                File appData = new File(workDir, "appdata/" + handle);
                appData.mkdirs();
                Application app = new Application(appData, "com.github.catvod.spider");
                HostEnv.setProxyBase(proxyBase);
                Class<?> clazz = jar.loader.loadClass(className);
                Object instance = clazz.getDeclaredConstructor().newInstance();
                if (!(instance instanceof Spider)) {
                    return fail("class " + className + " does not extend com.github.catvod.crawler.Spider");
                }
                Spider spider = (Spider) instance;
                spider.init(app, ext);
                sites.put(handle, new SiteEntry(handle, jarKey, api, className, jar, spider, app, proxyBase));
                JsonObject out = new JsonObject();
                out.addProperty("ok", true);
                out.addProperty("handle", handle);
                out.addProperty("className", className);
                out.addProperty("jarKey", jarKey);
                return out;
            } catch (Throwable t) {
                LogStore.append("[host] site/open failed api=" + api + ": " + t);
                return fail(trace(t));
            }
        }
    }

    static String resolveClassEntry(Set<String> entries, String api) {
        String base = api.startsWith("csp_") ? api.substring(4) : api;
        List<String> names = new ArrayList<>();
        if (base.endsWith("Guard")) {
            names.add("com/github/catvod/spider/" + base.substring(0, base.length() - 5) + ".class");
        }
        names.add("com/github/catvod/spider/" + base + ".class");
        if (!base.endsWith("Guard")) {
            names.add("com/github/catvod/spider/" + base + "Guard.class");
        }
        for (String n : names) {
            if (entries.contains(n)) return n;
        }
        throw new IllegalStateException("class for " + api + " not found in jar");
    }

    // ---- /v1/site/call ----

    JsonObject callSite(JsonObject req) {
        String handle = optString(req, "handle", "");
        String method = optString(req, "method", "");
        JsonObject args = req.has("args") && req.get("args").isJsonObject()
                ? req.getAsJsonObject("args")
                : new JsonObject();
        long timeoutMs = req.has("timeoutMs") ? req.get("timeoutMs").getAsLong() : DEFAULT_TIMEOUT_MS;
        timeoutMs = Math.max(100L, Math.min(timeoutMs, 600_000L));
        SiteEntry site = sites.get(handle);
        if (site == null) return fail("unknown site handle: " + handle);
        if (method.isBlank()) return fail("missing method");
        final long timeoutFinal = timeoutMs;
        long begun = System.currentTimeMillis();
        Callable<JsonElement> task = () -> {
            site.lock.lockInterruptibly();
            try {
                return invoke(site, method, args);
            } finally {
                site.lock.unlock();
            }
        };
        Future<JsonElement> future = pool.submit(task);
        try {
            JsonElement result = future.get(timeoutMs, TimeUnit.MILLISECONDS);
            JsonObject out = new JsonObject();
            out.addProperty("ok", true);
            out.add("result", result == null ? JsonNull.INSTANCE : result);
            out.addProperty("elapsedMs", System.currentTimeMillis() - begun);
            return out;
        } catch (TimeoutException e) {
            future.cancel(true);
            LogStore.append("[host] timeout " + method + " site=" + handle + " after " + timeoutFinal + "ms");
            JsonObject out = fail("timeout after " + timeoutFinal + "ms (" + method + ")");
            out.addProperty("code", "timeout");
            out.addProperty("elapsedMs", System.currentTimeMillis() - begun);
            return out;
        } catch (ExecutionException e) {
            Throwable cause = e.getCause() == null ? e : e.getCause();
            LogStore.append("[host] call failed " + method + " site=" + handle + ": " + cause);
            JsonObject out = fail(trace(cause));
            out.addProperty("elapsedMs", System.currentTimeMillis() - begun);
            return out;
        } catch (Throwable t) {
            LogStore.append("[host] call errored " + method + " site=" + handle + ": " + t);
            JsonObject out = fail(trace(t));
            out.addProperty("elapsedMs", System.currentTimeMillis() - begun);
            return out;
        }
    }

    private JsonElement invoke(SiteEntry site, String method, JsonObject args) throws Exception {
        Spider spider = site.spider;
        switch (method) {
            case "home": {
                boolean filter = optBoolean(args, "filter", false);
                return stringResult(spider.homeContent(filter));
            }
            case "homeVideo": {
                return stringResult(spider.homeVideoContent());
            }
            case "category": {
                String tid = optString(args, "tid", "");
                String pg = optString(args, "pg", "1");
                boolean filter = optBoolean(args, "filter", false);
                HashMap<String, String> extend = stringMap(args.get("extend"));
                return stringResult(spider.categoryContent(tid, pg, filter, extend));
            }
            case "detail": {
                List<String> ids = new ArrayList<>();
                if (args.has("ids") && args.get("ids").isJsonArray()) {
                    for (JsonElement e : args.getAsJsonArray("ids")) ids.add(e.getAsString());
                } else if (args.has("id")) {
                    ids.add(optString(args, "id", ""));
                }
                return stringResult(spider.detailContent(ids));
            }
            case "search": {
                String key = optString(args, "key", "");
                boolean quick = optBoolean(args, "quick", false);
                String pg = optString(args, "pg", "");
                if (!pg.isBlank()) return stringResult(spider.searchContent(key, quick, pg));
                return stringResult(spider.searchContent(key, quick));
            }
            case "play": {
                String flag = optString(args, "flag", "");
                String id = optString(args, "id", "");
                List<String> vipFlags = new ArrayList<>();
                if (args.has("vipFlags") && args.get("vipFlags").isJsonArray()) {
                    for (JsonElement e : args.getAsJsonArray("vipFlags")) vipFlags.add(e.getAsString());
                }
                return stringResult(spider.playerContent(flag, id, vipFlags));
            }
            case "proxy": {
                JsonElement p = args.get("params");
                HashMap<String, String> params = stringMap(p != null && p.isJsonObject() ? p.getAsJsonObject() : args);
                Object[] result = spider.proxyLocal(params);
                return serializeProxy(result);
            }
            case "action": {
                return stringResult(spider.action(optString(args, "action", "")));
            }
            default:
                throw new IllegalArgumentException("unknown method: " + method);
        }
    }

    JsonObject closeSite(JsonObject req) {
        String handle = optString(req, "handle", "");
        SiteEntry site = sites.remove(handle);
        if (site == null) return fail("unknown site handle: " + handle);
        try {
            site.spider.destroy();
        } catch (Throwable t) {
            LogStore.append("[host] destroy failed for " + handle + ": " + t);
        }
        JsonObject out = new JsonObject();
        out.addProperty("ok", true);
        return out;
    }

    private static JsonElement stringResult(String value) {
        return value == null ? JsonNull.INSTANCE : new com.google.gson.JsonPrimitive(value);
    }

    private static JsonElement serializeProxy(Object[] result) {
        if (result == null) return JsonNull.INSTANCE;
        JsonArray arr = new JsonArray();
        for (Object o : result) {
            if (o == null) arr.add(JsonNull.INSTANCE);
            else if (o instanceof Number) arr.add((Number) o);
            else if (o instanceof Boolean) arr.add((Boolean) o);
            else if (o instanceof String) arr.add((String) o);
            else if (o instanceof Map) arr.add(GSON.toJsonTree(o));
            else if (o instanceof byte[]) {
                JsonObject obj = new JsonObject();
                obj.addProperty("__base64", Base64.getEncoder().encodeToString((byte[]) o));
                arr.add(obj);
            } else if (o instanceof InputStream) {
                try {
                    byte[] bytes = readLimited((InputStream) o, 32 * 1024 * 1024);
                    JsonObject obj = new JsonObject();
                    obj.addProperty("__base64", Base64.getEncoder().encodeToString(bytes));
                    arr.add(obj);
                } catch (IOException e) {
                    arr.add("stream error: " + e);
                }
            } else {
                arr.add(String.valueOf(o));
            }
        }
        return arr;
    }

    private static byte[] readLimited(InputStream in, int max) throws IOException {
        ByteArrayOutputStream out = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n, total = 0;
        while ((n = in.read(buf)) > 0) {
            total += n;
            if (total > max) throw new IOException("stream exceeds " + max + " bytes");
            out.write(buf, 0, n);
        }
        return out.toByteArray();
    }

    private static String sha256(File file) throws Exception {
        MessageDigest md = MessageDigest.getInstance("SHA-256");
        try (InputStream in = Files.newInputStream(file.toPath())) {
            byte[] buf = new byte[8192];
            int n;
            while ((n = in.read(buf)) > 0) md.update(buf, 0, n);
        }
        StringBuilder sb = new StringBuilder();
        for (byte b : md.digest()) sb.append(String.format("%02x", b));
        return sb.toString();
    }

    static String optString(JsonObject obj, String key, String fallback) {
        if (obj == null || !obj.has(key) || obj.get(key).isJsonNull()) return fallback;
        JsonElement el = obj.get(key);
        return el.isJsonPrimitive() ? el.getAsString() : el.toString();
    }

    static boolean optBoolean(JsonObject obj, String key, boolean fallback) {
        if (obj == null || !obj.has(key) || obj.get(key).isJsonNull()) return fallback;
        JsonElement el = obj.get(key);
        if (el.isJsonPrimitive()) {
            try { return el.getAsBoolean(); } catch (Throwable ignored) {}
        }
        return fallback;
    }

    static HashMap<String, String> stringMap(JsonElement el) {
        HashMap<String, String> map = new HashMap<>();
        if (el != null && el.isJsonObject()) {
            for (Map.Entry<String, JsonElement> e : el.getAsJsonObject().entrySet()) {
                JsonElement v = e.getValue();
                map.put(e.getKey(), v.isJsonPrimitive() ? v.getAsString() : v.toString());
            }
        }
        return map;
    }

    static JsonObject fail(String error) {
        JsonObject out = new JsonObject();
        out.addProperty("ok", false);
        out.addProperty("error", error);
        return out;
    }

    static String trace(Throwable t) {
        String head = t.toString();
        if (t instanceof InvocationTargetException && t.getCause() != null) head = t.getCause().toString();
        StringBuilder sb = new StringBuilder(head);
        StackTraceElement[] frames = t.getStackTrace();
        for (int i = 0; i < Math.min(frames.length, 12); i++) {
            sb.append("\n  at ").append(frames[i]);
        }
        if (sb.length() > 3000) sb.setLength(3000);
        return sb.toString();
    }
}
