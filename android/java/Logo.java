package io.github.mattiafelicepalermo.vpnconnect;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;

/** The organisation's logo from its Microsoft sign-in page. Refreshed weekly; never holds up a sign-in. */
final class Logo {
    private Logo() {}
    private static File file(Context c, String host) { return new File(new File(c.getFilesDir(), "logos"), host.replace(':', '_')); }
    static Bitmap load(Context c, String host) { File f = file(c, host); return f.exists() ? BitmapFactory.decodeFile(f.getPath()) : null; }

    static void fetch(Context c, String host, String idp) {
        if (idp == null || !idp.startsWith("https://login.microsoftonline.com/")) return;
        File f = file(c, host);
        if (f.exists() && System.currentTimeMillis() - f.lastModified() < 7 * 86400_000L) return;
        new Thread(() -> {
            // The page carries the logo's address for every visitor, before anyone signs in
            String agent = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36 Edg/140.0";
            try {
                String u = Gp.branding(Net.request(idp, null, agent, true).text());
                if (u == null) return;
                Net.Answer a = Net.request(u, null, agent, true);
                if (a.status() != 200 || BitmapFactory.decodeByteArray(a.body(), 0, a.body().length) == null) return;
                f.getParentFile().mkdirs();
                try (FileOutputStream o = new FileOutputStream(f)) { o.write(a.body()); }
                State.changed();
            } catch (IOException ignored) {}
        }, "logo").start();
    }
}
