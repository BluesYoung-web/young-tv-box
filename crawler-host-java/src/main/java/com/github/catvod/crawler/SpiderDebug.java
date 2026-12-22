package com.github.catvod.crawler;

/** Host logger the CatVod crawler API exposes to spiders. */
public final class SpiderDebug {
    private static volatile boolean enabled = Boolean.getBoolean("youngtv.debug");

    private SpiderDebug() {}

    public static void log(String msg) {
        if (enabled) box.youngtv.host.LogStore.append("[spider] " + msg);
    }

    public static void log(Throwable t) {
        if (enabled) {
            java.io.StringWriter sw = new java.io.StringWriter();
            t.printStackTrace(new java.io.PrintWriter(sw));
            box.youngtv.host.LogStore.append("[spider] " + sw);
        }
    }

    public static void log(String tag, String msg) {
        if (enabled) box.youngtv.host.LogStore.append("[spider:" + tag + "] " + msg);
    }

    public static void setDebug(boolean on) {
        enabled = on;
    }

    public static boolean isDebug() {
        return enabled;
    }
}
