package com.github.catvod.spider;

/** Minimal CatVod compatibility stub for plain Java spiders. */
public final class Init {
    private Init() {}

    public static ClassLoader classLoader() {
        return Init.class.getClassLoader();
    }
}
