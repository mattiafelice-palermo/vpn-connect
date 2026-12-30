package io.github.mattiafelicepalermo.vpnconnect;

import android.content.Context;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

/** Servers, accounts and settings, in one file only this app can read. Used from the app's main process only. */
final class Config {
    /** A sign-in with its own browser folder. */
    static final class Account {
        int id; String user = ""; boolean known;
        String name() { return !user.isEmpty() ? user : "New account"; }
    }
    static final class Server {
        String host = ""; final List<Account> accounts = new ArrayList<>(); int account;
        Account chosen() { return accounts.get(account); }
    }

    final List<Server> servers = new ArrayList<>();
    int selected, nextId = 1;
    boolean retry = true, notify = true, updates = true;
    /** How long to keep reconnecting; 0 is always. */
    int minutes;
    long checked;
    String newVersion = "", newUrl = "";

    private static Config it;
    private File file;

    static synchronized Config get(Context c) {
        if (it != null) return it;
        Config n = new Config();
        n.file = new File(c.getFilesDir(), "config.json");
        try { n.read(new JSONObject(new String(Files.readAllBytes(n.file.toPath()), StandardCharsets.UTF_8))); } catch (IOException | JSONException ignored) {}
        return it = n;
    }

    private void read(JSONObject j) {
        JSONArray s = j.optJSONArray("servers");
        for (int i = 0; s != null && i < s.length(); i++) {
            JSONObject o = s.optJSONObject(i);
            if (o == null || Gp.host(o.optString("host")).isEmpty()) continue;
            Server v = new Server();
            v.host = o.optString("host");
            JSONArray a = o.optJSONArray("accounts");
            for (int k = 0; a != null && k < a.length(); k++) {
                JSONObject q = a.optJSONObject(k);
                if (q == null || q.optInt("id") < 1) continue;
                Account n = new Account();
                n.id = q.optInt("id"); n.user = q.optString("user"); n.known = q.optBoolean("known");
                nextId = Math.max(nextId, n.id + 1);
                v.accounts.add(n);
            }
            if (v.accounts.isEmpty()) v.accounts.add(account());
            v.account = Math.max(0, Math.min(o.optInt("account"), v.accounts.size() - 1));
            servers.add(v);
        }
        selected = Math.max(0, Math.min(j.optInt("selected"), servers.size() - 1));
        nextId = Math.max(nextId, j.optInt("nextId", 1));
        retry = j.optBoolean("retry", true); notify = j.optBoolean("notify", true); updates = j.optBoolean("updates", true);
        minutes = Math.max(0, j.optInt("minutes")); checked = j.optLong("checked");
        newVersion = j.optString("newVersion"); newUrl = j.optString("newUrl");
    }

    synchronized void save() {
        try {
            JSONArray s = new JSONArray();
            for (Server v : servers) {
                JSONArray a = new JSONArray();
                for (Account n : v.accounts) a.put(new JSONObject().put("id", n.id).put("user", n.user).put("known", n.known));
                s.put(new JSONObject().put("host", v.host).put("account", v.account).put("accounts", a));
            }
            JSONObject j = new JSONObject().put("servers", s).put("selected", selected).put("nextId", nextId).put("retry", retry).put("notify", notify)
                .put("updates", updates).put("minutes", minutes).put("checked", checked).put("newVersion", newVersion).put("newUrl", newUrl);
            write(file, j.toString(1));
        } catch (JSONException | IOException e) { State.log("Settings could not be saved: " + e.getMessage()); }
    }
    static void write(File f, String s) throws IOException {
        File t = new File(f.getPath() + ".tmp");
        try (FileOutputStream o = new FileOutputStream(t)) { o.write(s.getBytes(StandardCharsets.UTF_8)); }
        Files.move(t.toPath(), f.toPath(), StandardCopyOption.REPLACE_EXISTING);
    }

    /** Numbers are never used twice, so a new account cannot find an old one's browser folder. */
    Account account() { Account a = new Account(); a.id = nextId++; return a; }
    Server server() { return servers.isEmpty() ? null : servers.get(selected); }

    /** Adds a server, or finds it, and selects it. */
    Server add(String host) {
        for (int i = 0; i < servers.size(); i++) if (servers.get(i).host.equals(host)) { selected = i; save(); return servers.get(i); }
        Server s = new Server();
        s.host = host;
        s.accounts.add(account());
        servers.add(s);
        selected = servers.size() - 1;
        save();
        return s;
    }
    void remove(Context c, Server s) {
        int i = servers.indexOf(s);
        for (Account a : s.accounts) forget(c, a);
        servers.remove(s);
        if (selected > i || selected >= servers.size()) selected = Math.max(0, selected - 1);
        save();
    }
    void remove(Context c, Server s, Account a) {
        int i = s.accounts.indexOf(a);
        forget(c, a);
        s.accounts.remove(a);
        if (s.accounts.isEmpty()) s.accounts.add(account());
        if (s.account > i || s.account >= s.accounts.size()) s.account = Math.max(0, s.account - 1);
        save();
    }
    /** Deletes the saved sign-in of an account. */
    void forget(Context c, Account a) {
        a.known = false;
        save();
        for (File d : new File[] {c.getDataDir(), c.getCacheDir()}) {
            File[] in = d.listFiles((x, n) -> n.endsWith("_" + WebSignIn.suffix(a.id)));
            if (in != null) for (File f : in) delete(f);
        }
    }
    private static void delete(File f) {
        File[] in = f.isDirectory() && !Files.isSymbolicLink(f.toPath()) ? f.listFiles() : null;
        if (in != null) for (File x : in) delete(x);
        f.delete();
    }
}
