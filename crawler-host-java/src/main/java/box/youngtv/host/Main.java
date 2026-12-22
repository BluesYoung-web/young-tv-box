package box.youngtv.host;

import java.io.File;

public final class Main {
    public static void main(String[] args) throws Exception {
        if (args.length > 0 && "serve".equals(args[0])) {
            HostServer.run(args);
            return;
        }
        if (args.length > 0 && "verify".equals(args[0])) {
            String source = args[1];
            File work = new File(args[2]);
            String preferred = args.length > 3 ? args[3] : null;
            System.exit(VerifyCommand.run(source, work, preferred));
            return;
        }
        System.out.println("READY");
    }
}
