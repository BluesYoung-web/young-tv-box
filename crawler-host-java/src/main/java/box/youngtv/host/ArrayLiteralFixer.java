package box.youngtv.host;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.util.Enumeration;
import java.util.List;
import java.util.jar.JarEntry;
import java.util.jar.JarFile;
import java.util.jar.JarOutputStream;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.tree.AbstractInsnNode;
import org.objectweb.asm.tree.ClassNode;
import org.objectweb.asm.tree.InsnList;
import org.objectweb.asm.tree.InsnNode;
import org.objectweb.asm.tree.IntInsnNode;
import org.objectweb.asm.tree.LdcInsnNode;
import org.objectweb.asm.tree.MethodInsnNode;
import org.objectweb.asm.tree.MethodNode;
import org.objectweb.asm.tree.VarInsnNode;

/**
 * dex2jar 2.4.x emits the wrong operand order for large constant arrays assigned to a local:
 *
 *   newarray T; astore v
 *   aload v; iconst_0; ldc hex; invokestatic decode_T; iconst_0; sipush len; static System.arraycopy
 *
 * System.arraycopy takes (src, srcPos, dest, destPos, len), so that zeroes the freshly decoded
 * array into the empty one and stores the empty array. Swap the two references back.
 */
final class ArrayLiteralFixer {
    private ArrayLiteralFixer() {}

    static void fix(File jar) throws IOException {
        File tmp = new File(jar.getParentFile(), jar.getName() + ".fixed");
        boolean changed = false;
        try (JarFile in = new JarFile(jar);
             JarOutputStream out = new JarOutputStream(new FileOutputStream(tmp))) {
            Enumeration<JarEntry> entries = in.entries();
            while (entries.hasMoreElements()) {
                JarEntry entry = entries.nextElement();
                if (entry.isDirectory()) continue;
                byte[] data;
                try (InputStream is = in.getInputStream(entry)) {
                    data = readAll(is);
                }
                if (entry.getName().endsWith(".class")) {
                    byte[] patched = patchClass(data);
                    if (patched != null) {
                        data = patched;
                        changed = true;
                    }
                }
                JarEntry copy = new JarEntry(entry.getName());
                copy.setTime(entry.getTime());
                out.putNextEntry(copy);
                out.write(data);
                out.closeEntry();
            }
        }
        if (changed) {
            if (!jar.delete() || !tmp.renameTo(jar)) {
                try (FileInputStream is = new FileInputStream(tmp);
                     FileOutputStream os = new FileOutputStream(jar)) {
                    is.transferTo(os);
                }
                tmp.delete();
            }
        } else {
            tmp.delete();
        }
    }

    private static byte[] readAll(InputStream is) throws IOException {
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        byte[] buf = new byte[8192];
        int n;
        while ((n = is.read(buf)) >= 0) bos.write(buf, 0, n);
        return bos.toByteArray();
    }

    private static byte[] patchClass(byte[] bytes) {
        ClassNode cn = new ClassNode();
        new ClassReader(bytes).accept(cn, 0);
        boolean changed = false;
        for (MethodNode m : cn.methods) {
            if (m.instructions == null || m.instructions.size() == 0) continue;
            if (fixMethod(m.instructions)) changed = true;
        }
        if (!changed) return null;
        ClassWriter cw = new ClassWriter(0);
        cn.accept(cw);
        return cw.toByteArray();
    }

    private static boolean fixMethod(InsnList insns) {
        boolean changed = false;
        AbstractInsnNode n = insns.getFirst();
        while (n != null) {
            AbstractInsnNode next = n.getNext();
            if (n instanceof MethodInsnNode mi && isArrayCopy(mi)) {
                if (tryFixAt(insns, n)) {
                    changed = true;
                    next = n.getNext();
                }
            }
            n = next;
        }
        return changed;
    }

    private static boolean isArrayCopy(MethodInsnNode mi) {
        return mi.getOpcode() == Opcodes.INVOKESTATIC
                && "java/lang/System".equals(mi.owner)
                && "arraycopy".equals(mi.name);
    }

    private static boolean isDecodeCall(AbstractInsnNode n) {
        if (!(n instanceof MethodInsnNode mi)) return false;
        if (mi.getOpcode() != Opcodes.INVOKESTATIC) return false;
        return mi.name.contains("$d2j$hex$") && mi.name.contains("$decode_");
    }

    private static boolean isZero(AbstractInsnNode n) {
        if (n instanceof InsnNode in) return in.getOpcode() == Opcodes.ICONST_0;
        if (n instanceof LdcInsnNode ldc) return Integer.valueOf(0).equals(ldc.cst);
        return false;
    }

    private static boolean isLengthPush(AbstractInsnNode n) {
        if (n instanceof IntInsnNode in) return in.getOpcode() == Opcodes.SIPUSH || in.getOpcode() == Opcodes.BIPUSH;
        if (n instanceof LdcInsnNode ldc) return ldc.cst instanceof Integer;
        if (n instanceof InsnNode in) {
            int op = in.getOpcode();
            return op >= Opcodes.ICONST_0 && op <= Opcodes.ICONST_5;
        }
        return false;
    }

    private static boolean tryFixAt(InsnList insns, AbstractInsnNode arraycopy) {
        AbstractInsnNode len = arraycopy.getPrevious();
        AbstractInsnNode destPos = len == null ? null : len.getPrevious();
        AbstractInsnNode decode = destPos == null ? null : destPos.getPrevious();
        if (len == null || destPos == null || decode == null
                || !isLengthPush(len) || !isZero(destPos) || !isDecodeCall(decode)) {
            return false;
        }
        // Find the start of the argument sequence to decode_X: either an LDC string or a
        // StringBuilder chain. Walk back to the iconst_0 emitted before it and the array load
        // emitted before that.
        AbstractInsnNode cur = decode.getPrevious();
        AbstractInsnNode argStart = null;
        int guard = 0;
        while (cur != null && guard++ < 200) {
            if (cur instanceof LdcInsnNode || (cur instanceof MethodInsnNode mi && "append".equals(mi.name))
                    || (cur instanceof MethodInsnNode mi && "toString".equals(mi.name))
                    || (cur instanceof MethodInsnNode mi && "<init>".equals(mi.name))
                    || cur.getOpcode() == Opcodes.NEW || cur.getOpcode() == Opcodes.DUP) {
                argStart = cur;
                cur = cur.getPrevious();
                continue;
            }
            break;
        }
        if (argStart == null || cur == null) return false;
        // cur is the iconst_0 srcPos emitted before the argument sequence.
        if (!isZero(cur)) return false;
        AbstractInsnNode zeroSrcPos = cur;
        AbstractInsnNode arrayLoad = zeroSrcPos.getPrevious();
        if (arrayLoad == null) return false;
        int op = arrayLoad.getOpcode();
        if (op != Opcodes.ALOAD && op != Opcodes.GETSTATIC && op != Opcodes.GETFIELD) return false;
        // Original stack: array, 0, decoded, 0, len -> arraycopy(array, 0, decoded, 0, len).
        // Desired stack: decoded, 0, array, 0, len.
        // Move (zeroSrcPos, arrayLoad) to right after decode.
        insns.remove(zeroSrcPos);
        insns.remove(arrayLoad);
        AbstractInsnNode afterDecode = decode.getNext();
        insns.insertBefore(afterDecode, zeroSrcPos);
        insns.insertBefore(afterDecode, arrayLoad);
        return true;
    }
}
