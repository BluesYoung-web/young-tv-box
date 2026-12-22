package box.youngtv.host;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;

import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.PrintStream;
import java.net.InetSocketAddress;
import java.nio.charset.StandardCharsets;
import java.security.Security;
import java.util.concurrent.Executors;
import org.bouncycastle.jce.provider.BouncyCastleProvider;

/** Loopback HTTP host protocol: READY line, token auth, jar/site RPC and logs. */
public final class HostServer {
    private HostServer() {}

    public static void run(String[] args) throws Exception {
        if (Security.getProvider(BouncyCastleProvider.PROVIDER_NAME) == null) {
            Security.addProvider(new BouncyCastleProvider());
        }
        int port = 0;
        for (int i = 1; i < args.length; i++) {
            if ("--port".equals(args[i]) && i + 1 < args.length) {
                port = Integer.parseInt(args[i + 1]);
                i++;
            }
        }
        String work = System.getProperty("youngtv.workdir");
        if (work == null || work.isBlank()) work = System.getenv("YOUNGTV_WORKDIR");
        if (work == null || work.isBlank()) work = new File(System.getProperty("java.io.tmpdir"), "youngtv-host").getAbsolutePath();
        File workDir = new File(work);
        workDir.mkdirs();
        HostRuntime runtime = new HostRuntime(workDir);
        String token = System.getenv("YOUNGTV_HOST_TOKEN");
        if (token == null) token = "";
        final String expectedToken = token;
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", port), 64);
        server.createContext("/", exchange -> handle(exchange, runtime, expectedToken));
        server.setExecutor(Executors.newFixedThreadPool(8, r -> {
            Thread t = new Thread(r, "host-http");
            t.setDaemon(false);
            return t;
        }));
        server.start();
        int actualPort = server.getAddress().getPort();
        PrintStream protocolOut = System.out;
        protocolOut.println("READY " + actualPort);
        protocolOut.flush();
        // After READY, route all stdio through the in-memory log store so the
        // protocol stream stays clean and /v1/logs sees spider output.
        System.setOut(new PrintStream(new LineLoggingStream(), true, StandardCharsets.UTF_8));
        System.setErr(new PrintStream(new LineLoggingStream(), true, StandardCharsets.UTF_8));
        LogStore.append("[host] listening on 127.0.0.1:" + actualPort + " workdir=" + workDir);
    }

    private static final class LineLoggingStream extends OutputStream {
        private final StringBuilder buf = new StringBuilder();

        @Override
        public synchronized void write(int b) {
            if (b == '\n') {
                flushLine();
            } else if (b != '\r') {
                buf.append((char) b);
            }
        }

        @Override
        public synchronized void write(byte[] b, int off, int len) {
            for (int i = 0; i < len; i++) write(b[off + i] & 0xff);
        }

        private void flushLine() {
            LogStore.append(buf.toString());
            buf.setLength(0);
        }
    }

    private static void handle(HttpExchange ex, HostRuntime runtime, String expectedToken) throws IOException {
        try {
            String path = ex.getRequestURI().getPath();
            if (!path.startsWith("/v1/")) {
                respond(ex, 404, HostRuntime.fail("not found"));
                return;
            }
            if (!expectedToken.isEmpty()) {
                String got = ex.getRequestHeaders().getFirst("X-YoungTV-Token");
                if (!expectedToken.equals(got)) {
                    respond(ex, 401, HostRuntime.fail("unauthorized"));
                    return;
                }
            }
            String method = ex.getRequestMethod();
            if ("/v1/health".equals(path)) {
                HostRuntime.Health h = runtime.health();
                JsonObject out = new JsonObject();
                out.addProperty("ok", true);
                out.addProperty("uptimeMs", System.currentTimeMillis() - h.startedAt);
                out.addProperty("jars", h.jars);
                out.addProperty("sites", h.sites);
                out.addProperty("heapUsedBytes", h.heapUsed);
                out.addProperty("heapMaxBytes", h.heapMax);
                respond(ex, 200, out);
                return;
            }
            if ("/v1/logs".equals(path)) {
                long since = 0;
                int max = 200;
                String query = ex.getRequestURI().getQuery();
                if (query != null) {
                    for (String pair : query.split("&")) {
                        String[] kv = pair.split("=", 2);
                        if (kv.length == 2 && "since".equals(kv[0])) {
                            try { since = Long.parseLong(kv[1]); } catch (NumberFormatException ignored) {}
                        } else if (kv.length == 2 && "max".equals(kv[0])) {
                            try { max = Math.max(1, Math.min(2000, Integer.parseInt(kv[1]))); } catch (NumberFormatException ignored) {}
                        }
                    }
                }
                JsonObject out = new JsonObject();
                out.addProperty("ok", true);
                JsonObject logs = LogStore.since(since, max);
                out.add("lines", logs.get("lines"));
                out.addProperty("next", logs.get("next").getAsLong());
                respond(ex, 200, out);
                return;
            }
            if (!"POST".equals(method)) {
                respond(ex, 405, HostRuntime.fail("POST required"));
                return;
            }
            JsonObject body = readBody(ex);
            switch (path) {
                case "/v1/jar/prepare":
                    respond(ex, 200, runtime.prepareJar(body));
                    return;
                case "/v1/site/open":
                    respond(ex, 200, runtime.openSite(body));
                    return;
                case "/v1/site/call":
                    respond(ex, 200, runtime.callSite(body));
                    return;
                case "/v1/site/close":
                    respond(ex, 200, runtime.closeSite(body));
                    return;
                default:
                    respond(ex, 404, HostRuntime.fail("unknown endpoint: " + path));
            }
        } catch (Throwable t) {
            LogStore.append("[host] request error: " + t);
            try {
                JsonObject out = HostRuntime.fail(HostRuntime.trace(t));
                respond(ex, 500, out);
            } catch (Throwable ignored) {
                ex.close();
            }
        }
    }

    private static JsonObject readBody(HttpExchange ex) throws IOException {
        try (InputStream in = ex.getRequestBody()) {
            byte[] bytes = in.readAllBytes();
            if (bytes.length == 0) return new JsonObject();
            JsonElement parsed = JsonParser.parseString(new String(bytes, StandardCharsets.UTF_8));
            return parsed.isJsonObject() ? parsed.getAsJsonObject() : new JsonObject();
        }
    }

    private static void respond(HttpExchange ex, int status, JsonElement json) throws IOException {
        byte[] bytes = json.toString().getBytes(StandardCharsets.UTF_8);
        ex.getResponseHeaders().set("Content-Type", "application/json; charset=utf-8");
        ex.sendResponseHeaders(status, bytes.length);
        try (OutputStream out = ex.getResponseBody()) {
            out.write(bytes);
        }
    }
}
