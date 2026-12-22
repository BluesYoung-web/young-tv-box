package com.github.catvod.crawler;

import android.content.Context;
import okhttp3.Dns;
import okhttp3.OkHttpClient;

import java.util.HashMap;
import java.util.List;
import java.util.concurrent.TimeUnit;

public class Spider {
    private static volatile OkHttpClient sharedClient;

    public static OkHttpClient client() {
        OkHttpClient c = sharedClient;
        if (c == null) {
            synchronized (Spider.class) {
                if (sharedClient == null) {
                    sharedClient = new OkHttpClient.Builder()
                            .connectTimeout(15, TimeUnit.SECONDS)
                            .readTimeout(20, TimeUnit.SECONDS)
                            .writeTimeout(20, TimeUnit.SECONDS)
                            .followRedirects(true)
                            .build();
                }
                c = sharedClient;
            }
        }
        return c;
    }

    public static Dns safeDns() {
        return Dns.SYSTEM;
    }

    public void init(Context context) {
    }

    public void init(Context context, String ext) {
    }

    public String homeContent(boolean filter) {
        return "";
    }

    public String homeVideoContent() {
        return "";
    }

    public String categoryContent(String tid, String pg, boolean filter, HashMap<String, String> extend) {
        return "";
    }

    public String detailContent(List<String> ids) {
        return "";
    }

    public String searchContent(String key, boolean quick) {
        return "";
    }

    public String searchContent(String key, boolean quick, String pg) {
        return "";
    }

    public String liveContent(String url) {
        return "";
    }

    public String playerContent(String flag, String id, List<String> vipFlags) {
        return "";
    }

    public String action(String action) {
        return "";
    }

    public Object[] proxyLocal(HashMap<String, String> params) {
        return null;
    }

    public void destroy() {
    }
}
