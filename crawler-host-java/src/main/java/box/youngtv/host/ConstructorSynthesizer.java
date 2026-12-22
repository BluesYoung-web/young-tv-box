package box.youngtv.host;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

import java.io.*;
import java.nio.file.Files;
import java.util.*;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;
import java.util.zip.ZipOutputStream;

/**
 * DEX resolves constructor calls to the declaring class of &lt;init&gt;, while the JVM requires the
 * uninitialized object's own class. dex2jar's NewTransformer rewrites such a pair into
 * {@code new X; invokespecial X.<init>(desc)} where X inherits the constructor from an ancestor.
 * The JVM then throws NoSuchMethodError. This pass sees every constructor reference to a class in the
 * converted jar that the class does not declare, and synthesizes forwarding constructors down the
 * class chain ({@code super(desc)}), so the calls resolve at runtime.
 */
public final class ConstructorSynthesizer {
    private ConstructorSynthesizer() {}

    private static final class ClassInfo {
        String name;
        String superName;
        final Set<String> methods = new HashSet<>();
        byte[] bytes;
    }

    public static void patch(File jarFile) throws IOException {
        Map<String, byte[]> entries = new LinkedHashMap<>();
        try (ZipInputStream in = new ZipInputStream(new BufferedInputStream(new FileInputStream(jarFile)))) {
            ZipEntry e;
            byte[] buf = new byte[8192];
            while ((e = in.getNextEntry()) != null) {
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                int n;
                while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                entries.put(e.getName(), out.toByteArray());
            }
        }

        Map<String, ClassInfo> classes = new LinkedHashMap<>();
        for (Map.Entry<String, byte[]> e : entries.entrySet()) {
            if (!e.getKey().endsWith(".class")) continue;
            ClassReader cr = new ClassReader(e.getValue());
            ClassInfo info = new ClassInfo();
            info.bytes = e.getValue();
            cr.accept(new ClassVisitor(Opcodes.ASM9) {
                @Override
                public void visit(int version, int access, String name, String signature, String superName, String[] interfaces) {
                    info.name = name;
                    info.superName = superName;
                }
                @Override
                public MethodVisitor visitMethod(int access, String name, String descriptor, String signature, String[] exceptions) {
                    info.methods.add(name + descriptor);
                    return null;
                }
            }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES | ClassReader.SKIP_CODE);
            classes.put(info.name, info);
        }

        // Collect every invokespecial <init> whose owner is a class in this jar.
        Map<String, Set<String>> required = new HashMap<>();
        for (ClassInfo info : classes.values()) {
            new ClassReader(info.bytes).accept(new ClassVisitor(Opcodes.ASM9) {
                @Override
                public MethodVisitor visitMethod(int access, String name, String descriptor, String signature, String[] exceptions) {
                    return new MethodVisitor(Opcodes.ASM9) {
                        @Override
                        public void visitMethodInsn(int opcode, String owner, String mname, String mdesc, boolean itf) {
                            if (opcode == Opcodes.INVOKESPECIAL && "<init>".equals(mname) && classes.containsKey(owner)) {
                                required.computeIfAbsent(owner, k -> new LinkedHashSet<>()).add(mdesc);
                            }
                        }
                    };
                }
            }, ClassReader.SKIP_DEBUG | ClassReader.SKIP_FRAMES);
        }

        // Decide which classes need synthesized constructors and which descriptor each one forwards.
        Map<String, Map<String, String>> additions = new LinkedHashMap<>();
        Deque<Map.Entry<String, String>> todo = new ArrayDeque<>();
        for (Map.Entry<String, Set<String>> e : required.entrySet()) {
            for (String desc : e.getValue()) todo.add(new AbstractMap.SimpleEntry<>(e.getKey(), desc));
        }
        while (!todo.isEmpty()) {
            Map.Entry<String, String> item = todo.poll();
            String cls = item.getKey();
            String desc = item.getValue();
            ClassInfo info = classes.get(cls);
            if (info == null) continue;
            if (info.methods.contains("<init>" + desc)) continue;
            if ((info.bytes[0] & 0xff) == 0xca) { /* class */ }
            Map<String, String> add = additions.computeIfAbsent(cls, k -> new LinkedHashMap<>());
            if (add.containsKey(desc)) continue;
            String superName = info.superName;
            if (superName == null) superName = "java/lang/Object";
            add.put(desc, superName);
            ClassInfo superInfo = classes.get(superName);
            if (superInfo != null && !superInfo.methods.contains("<init>" + desc)) {
                todo.add(new AbstractMap.SimpleEntry<>(superName, desc));
            }
        }

        Map<String, byte[]> result = new LinkedHashMap<>();
        for (Map.Entry<String, byte[]> e : entries.entrySet()) {
            String path = e.getKey();
            if (!path.endsWith(".class")) {
                result.put(path, e.getValue());
                continue;
            }
            String clsName = path.substring(0, path.length() - ".class".length());
            Map<String, String> add = additions.get(clsName);
            if (add == null || add.isEmpty()) {
                result.put(path, e.getValue());
                continue;
            }
            ClassReader cr = new ClassReader(e.getValue());
            ClassWriter cw = new ClassWriter(cr, 0);
            cr.accept(new ClassVisitor(Opcodes.ASM9, cw) {
                @Override
                public void visitEnd() {
                    for (Map.Entry<String, String> ctor : add.entrySet()) {
                        addForwardingConstructor(cw, ctor.getKey(), ctor.getValue());
                    }
                    super.visitEnd();
                }
            }, 0);
            result.put(path, cw.toByteArray());
        }

        try (ZipOutputStream out = new ZipOutputStream(new BufferedOutputStream(new FileOutputStream(jarFile)))) {
            for (Map.Entry<String, byte[]> e : result.entrySet()) {
                out.putNextEntry(new ZipEntry(e.getKey()));
                out.write(e.getValue());
                out.closeEntry();
            }
        }
        Files.deleteIfExists(new File(jarFile.getParentFile(), jarFile.getName() + ".raw").toPath());
    }

    private static void addForwardingConstructor(ClassWriter cw, String desc, String superName) {
        Type[] args = Type.getArgumentTypes(desc);
        int slots = 1;
        for (Type t : args) slots += t.getSize();
        MethodVisitor mv = cw.visitMethod(Opcodes.ACC_PUBLIC, "<init>", desc, null, null);
        mv.visitCode();
        mv.visitVarInsn(Opcodes.ALOAD, 0);
        int slot = 1;
        for (Type t : args) {
            mv.visitVarInsn(t.getOpcode(Opcodes.ILOAD), slot);
            slot += t.getSize();
        }
        mv.visitMethodInsn(Opcodes.INVOKESPECIAL, superName, "<init>", desc, false);
        mv.visitInsn(Opcodes.RETURN);
        mv.visitMaxs(slots, slots);
        mv.visitEnd();
    }
}
