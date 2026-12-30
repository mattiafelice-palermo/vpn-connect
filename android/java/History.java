package io.github.mattiafelicepalermo.vpnconnect;

import android.content.Context;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.List;
import org.json.JSONException;
import org.json.JSONObject;

/** Past sessions, one line each in a file only this app can read. */
final class History {
    static final class Session { String server = "", user = "", how = ""; long start, end, rx, tx; boolean lost; }
    private static final int KEEP = 500;
    private History() {}

    private static File file(Context c) { return new File(c.getFilesDir(), "history.jsonl"); }
    /** The session under way, so it is not forgotten if the phone stops. */
    private static File open(Context c) { return new File(c.getFilesDir(), "session.json"); }

    private static String line(Session s) {
        try { return new JSONObject().put("server", s.server).put("user", s.user).put("how", s.how).put("start", s.start).put("end", s.end).put("rx", s.rx).put("tx", s.tx).put("lost", s.lost).toString(); }
        catch (JSONException e) { return "{}"; }
    }
    private static Session parse(String l) {
        try {
            JSONObject j = new JSONObject(l);
            Session s = new Session();
            s.server = j.optString("server"); s.user = j.optString("user"); s.how = j.optString("how");
            s.start = j.optLong("start"); s.end = j.optLong("end"); s.rx = j.optLong("rx"); s.tx = j.optLong("tx"); s.lost = j.optBoolean("lost");
            return s.start > 0 ? s : null;
        } catch (JSONException e) { return null; }
    }

    /** Newest first. A damaged line costs only itself. */
    static synchronized List<Session> load(Context c) {
        List<Session> v = new ArrayList<>();
        try { for (String l : Files.readAllLines(file(c).toPath())) { Session s = parse(l); if (s != null) v.add(0, s); } } catch (IOException ignored) {}
        return v.size() > KEEP ? new ArrayList<>(v.subList(0, KEEP)) : v;
    }
    static synchronized void add(Context c, Session s) {
        try (FileOutputStream o = new FileOutputStream(file(c), true)) { o.write((line(s) + "\n").getBytes(StandardCharsets.UTF_8)); } catch (IOException ignored) {}
        open(c).delete();
    }
    static synchronized void keep(Context c, Session s) { try { Config.write(open(c), line(s)); } catch (IOException ignored) {} }
    static synchronized void clear(Context c) { file(c).delete(); }

    /** When the app starts without a connection: files a session that never got its end, and drops the oldest ones. */
    static synchronized void tidy(Context c) {
        try {
            if (open(c).exists()) {
                Session s = parse(new String(Files.readAllBytes(open(c).toPath()), StandardCharsets.UTF_8));
                if (s != null) { s.how = "The app or the phone stopped."; s.lost = true; add(c, s); } else open(c).delete();
            }
            if (file(c).length() > 200_000) {
                List<Session> v = load(c);
                StringBuilder b = new StringBuilder();
                for (int i = v.size() - 1; i >= 0; i--) b.append(line(v.get(i))).append('\n');
                Config.write(file(c), b.toString());
            }
        } catch (IOException ignored) {}
    }
}
