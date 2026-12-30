package io.github.mattiafelicepalermo.vpnconnect;

import android.content.Context;
import android.content.pm.PackageManager;
import java.io.IOException;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Looks for a newer Android release of this project on GitHub. Downloading and installing is left to the user. */
final class Update {
    private static final String REPO = "mattiafelice-palermo/vpn-connect", TAG = "android-v";
    static volatile String status = "";
    private static volatile boolean busy;
    private Update() {}

    static String version(Context c) { try { return c.getPackageManager().getPackageInfo(c.getPackageName(), 0).versionName; } catch (PackageManager.NameNotFoundException e) { return "0"; } }
    /** The newer version that is waiting, or "". */
    static String waiting(Context c) { Config f = Config.get(c); return Gp.newer(f.newVersion, version(c)) ? f.newVersion : ""; }

    static void check(Context ctx, boolean asked) {
        Context c = ctx.getApplicationContext();
        Config f = Config.get(c);
        long now = System.currentTimeMillis();
        if (busy || !asked && (!f.updates || Math.abs(now - f.checked) < 3 * 3600_000L)) return;
        busy = true;
        status = "Checking…";
        State.changed();
        new Thread(() -> {
            String s;
            try {
                Net.Answer a = Net.request("https://api.github.com/repos/" + REPO + "/releases?per_page=50", null, "vpn-connect-android/" + version(c), true);
                if (a.status() == 403 || a.status() == 429) s = "GitHub is limiting requests from this network. Try again in an hour.";
                else if (a.status() != 200) s = "GitHub answered with error " + a.status() + ".";
                else {
                    find(f, new JSONArray(a.text()));
                    f.checked = now;
                    f.save();
                    s = waiting(c).isEmpty() ? "You have the newest version." : "";
                }
            } catch (IOException e) { s = "GitHub could not be reached."; } catch (JSONException e) { s = "GitHub sent an answer this version does not understand."; }
            status = s;
            busy = false;
            State.changed();
        }, "update").start();
    }

    /** The same project also releases the Windows app, so only Android's own tags count. */
    private static void find(Config f, JSONArray all) {
        f.newVersion = f.newUrl = "";
        for (int i = 0; i < all.length(); i++) {
            JSONObject r = all.optJSONObject(i);
            if (r == null || r.optBoolean("draft") || !r.optString("tag_name").startsWith(TAG)) continue;
            String v = r.optString("tag_name").substring(TAG.length());
            JSONArray as = r.optJSONArray("assets");
            for (int k = 0; as != null && k < as.length(); k++) {
                String u = as.optJSONObject(k).optString("browser_download_url");
                if (u.startsWith("https://github.com/" + REPO + "/releases/download/") && u.endsWith(".apk") && (f.newVersion.isEmpty() || Gp.newer(v, f.newVersion))) { f.newVersion = v; f.newUrl = u; }
            }
        }
    }
}
