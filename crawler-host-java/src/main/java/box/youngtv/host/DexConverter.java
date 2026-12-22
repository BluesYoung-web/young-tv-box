package box.youngtv.host;

import com.googlecode.d2j.dex.Dex2jar;

import java.io.File;
import java.io.IOException;

public final class DexConverter {
    private DexConverter() {}

    public static void convert(File dexFile, File jarFile) throws IOException {
        if (jarFile.getParentFile() != null) jarFile.getParentFile().mkdirs();
        Dex2jar.from(dexFile).skipDebug(false).to(jarFile.toPath());
        ArrayLiteralFixer.fix(jarFile);
        ConstructorSynthesizer.patch(jarFile);
    }
}
