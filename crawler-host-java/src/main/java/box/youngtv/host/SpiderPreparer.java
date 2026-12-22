package box.youngtv.host;

import java.io.*;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;
import java.util.zip.ZipOutputStream;

/**
 * Turns a downloaded plain spider jar (class jar or dex jar) into an ordinary JVM jar whose classes
 * can be loaded by a URLClassLoader. Guarded or obfuscated native payloads are intentionally rejected.
 */
public final class SpiderPreparer {
    private SpiderPreparer() {}

    public static final class Prepared {
        public final File jar;
        public final List<String> dexes;

        Prepared(File jar, List<String> dexes) {
            this.jar = jar;
            this.dexes = dexes;
        }
    }

    public static Prepared prepare(File spiderJar, File workDir, File convertedJar) throws IOException {
        if (workDir.exists()) deleteRecursively(workDir);
        workDir.mkdirs();
        File unpacked = new File(workDir, "spider");
        unpacked.mkdirs();
        unzip(spiderJar, unpacked);

        File assets = new File(unpacked, "assets");
        if (assets.isDirectory() && findGuard(assets) != null) {
            throw new IOException("guarded spider jars are not supported; provide a plain class/dex jar");
        }
        List<File> dexSources = new ArrayList<>();
        collectDexes(unpacked, dexSources);
        if (dexSources.isEmpty()) {
            // Plain class jar (synthetic tests / non-dex spiders): copy as-is.
            boolean hasClasses = zipHasClasses(spiderJar);
            if (hasClasses) {
                if (convertedJar.getParentFile() != null) convertedJar.getParentFile().mkdirs();
                Files.copy(spiderJar.toPath(), convertedJar.toPath(), java.nio.file.StandardCopyOption.REPLACE_EXISTING);
                return new Prepared(convertedJar, List.of("classes"));
            }
            throw new IOException("no classes.dex or classes in " + spiderJar);
        }

        List<String> converted = new ArrayList<>();
        File tmp = new File(workDir, "converted");
        tmp.mkdirs();
        List<File> tempJars = new ArrayList<>();
        int index = 0;
        for (File dex : dexSources) {
            File jar = new File(tmp, "dex" + (index++) + ".jar");
            DexConverter.convert(dex, jar);
            tempJars.add(jar);
            converted.add(dex.getName());
        }
        mergeJars(tempJars, convertedJar);
        return new Prepared(convertedJar, converted);
    }

    private static boolean zipHasClasses(File jar) throws IOException {
        try (ZipInputStream in = new ZipInputStream(new BufferedInputStream(new FileInputStream(jar)))) {
            ZipEntry e;
            while ((e = in.getNextEntry()) != null) {
                if (!e.isDirectory() && e.getName().endsWith(".class")) return true;
            }
        }
        return false;
    }

    private static File findGuard(File assets) {
        File[] files = assets.listFiles((d, n) -> n.endsWith(".guard"));
        return files != null && files.length > 0 ? files[0] : null;
    }

    private static void collectDexes(File dir, List<File> out) {
        File[] direct = dir.listFiles((d, n) -> n.matches("classes\\d*\\.dex"));
        if (direct != null) {
            java.util.Arrays.sort(direct, Comparator.comparing(File::getName));
            for (File f : direct) if (!out.contains(f)) out.add(f);
        }
    }

    private static void mergeJars(List<File> jars, File target) throws IOException {
        if (target.getParentFile() != null) target.getParentFile().mkdirs();
        try (ZipOutputStream out = new ZipOutputStream(new BufferedOutputStream(new FileOutputStream(target)))) {
            java.util.Set<String> seen = new java.util.HashSet<>();
            byte[] buf = new byte[8192];
            for (File jar : jars) {
                try (ZipInputStream in = new ZipInputStream(new BufferedInputStream(new FileInputStream(jar)))) {
                    ZipEntry e;
                    while ((e = in.getNextEntry()) != null) {
                        if (e.isDirectory() || !seen.add(e.getName())) continue;
                        out.putNextEntry(new ZipEntry(e.getName()));
                        int n;
                        while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                        out.closeEntry();
                    }
                }
            }
        }
    }

    public static void unzip(File zip, File dir) throws IOException {
        dir.mkdirs();
        try (ZipInputStream in = new ZipInputStream(new BufferedInputStream(new FileInputStream(zip)))) {
            ZipEntry e;
            byte[] buf = new byte[8192];
            byte[] copy = new byte[8192];
            while ((e = in.getNextEntry()) != null) {
                File dest = new File(dir, e.getName());
                if (!dest.getCanonicalPath().startsWith(dir.getCanonicalPath() + File.separator) && !dest.equals(dir)) {
                    throw new IOException("zip entry escapes directory: " + e.getName());
                }
                if (e.isDirectory()) {
                    dest.mkdirs();
                    continue;
                }
                dest.getParentFile().mkdirs();
                try (OutputStream out = new BufferedOutputStream(new FileOutputStream(dest))) {
                    int n;
                    while ((n = in.read(copy)) > 0) out.write(copy, 0, n);
                }
            }
        }
    }

    static void deleteRecursively(File f) {
        if (f.isDirectory()) {
            File[] kids = f.listFiles();
            if (kids != null) for (File k : kids) deleteRecursively(k);
        }
        f.delete();
    }
}
