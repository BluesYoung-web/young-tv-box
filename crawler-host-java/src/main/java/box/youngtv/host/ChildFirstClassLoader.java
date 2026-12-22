package box.youngtv.host;

import java.net.URL;
import java.net.URLClassLoader;

/**
 * One classloader per prepared jar: platform stubs are parent-first while
 * spider classes and resources are child-first, so separate jars never see
 * each other's classes.
 */
public final class ChildFirstClassLoader extends URLClassLoader {
    private static final String[] PARENT_PREFIXES = {
        "java.",
        "javax.",
        "jdk.",
        "sun.",
        "dalvik.",
        "android.",
        "com.github.catvod.crawler.",
        "com.github.catvod.net.",
        "com.github.catvod.utils.",
        "okhttp3.",
        "okio.",
        "org.json.",
        "com.google.gson.",
        "com.googlecode.",
        "box.youngtv.",
        "kotlin.",
        "kotlinx."
    };

    private static final String[] PARENT_EXACT = {
        "com.github.catvod.spider.Init"
    };

    public ChildFirstClassLoader(URL[] urls, ClassLoader parent) {
        super(urls, parent);
    }

    private static boolean parentFirst(String name) {
        for (String exact : PARENT_EXACT) {
            if (exact.equals(name)) return true;
        }
        for (String prefix : PARENT_PREFIXES) {
            if (name.startsWith(prefix)) return true;
        }
        return false;
    }

    @Override
    protected Class<?> loadClass(String name, boolean resolve) throws ClassNotFoundException {
        synchronized (getClassLoadingLock(name)) {
            Class<?> loaded = findLoadedClass(name);
            if (loaded == null) {
                if (parentFirst(name)) {
                    try {
                        loaded = getParent().loadClass(name);
                    } catch (ClassNotFoundException ignored) {
                        // fall through to the child jar
                    }
                }
                if (loaded == null) {
                    try {
                        loaded = findClass(name);
                    } catch (ClassNotFoundException childFailure) {
                        if (parentFirst(name)) throw childFailure;
                        loaded = getParent().loadClass(name);
                    }
                }
            }
            if (resolve) resolveClass(loaded);
            return loaded;
        }
    }
}
