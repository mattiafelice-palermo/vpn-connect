package io.github.mattiafelicepalermo.vpnconnect;

import android.os.Handler;
import android.os.Looper;
import java.text.SimpleDateFormat;
import java.util.ArrayDeque;
import java.util.Date;
import java.util.Locale;

/** What the screen, the tile and the notification show. The log is never written to the phone. */
final class State {
    enum Phase { IDLE, CONTACTING, SIGNIN, CONNECTING, CONNECTED, RECONNECTING, ENDING }
    /** A sign-in page that needs a person. */
    record Ask(int id, int account, String host, String url, String html) {}

    static volatile Phase phase = Phase.IDLE;
    static volatile String host = "", user = "", failure = "", address = "", transport = "";
    /** Milliseconds: start of the session, and of the next attempt while reconnecting (0 when there is none). */
    static volatile long since, retryAt, rx, tx, rxSpeed, txSpeed;
    static volatile boolean offline, ever;
    static volatile Ask ask;
    /** Whether the app's window is in front, and what redraws it. */
    static volatile boolean visible;
    static volatile Runnable screen;
    /** Called on every change of phase, for the tile and the notification. */
    static volatile Runnable phaseChanged;

    private static final Handler MAIN = new Handler(Looper.getMainLooper());
    private static final ArrayDeque<String> LOG = new ArrayDeque<>();

    private State() {}

    static void set(Phase p) {
        boolean other = phase != p;
        phase = p;
        changed();
        Runnable r = phaseChanged;
        if (other && r != null) MAIN.post(r);
    }
    static boolean up() { return phase == Phase.CONNECTED || phase == Phase.RECONNECTING; }
    static void changed() { Runnable r = screen; if (r != null) { MAIN.removeCallbacks(r); MAIN.post(r); } }

    static void log(String s) {
        String t = new SimpleDateFormat("HH:mm:ss", Locale.ROOT).format(new Date());
        synchronized (LOG) {
            for (String l : s.split("\n")) if (!l.trim().isEmpty()) LOG.add(t + "  " + Gp.redact(l.trim()));
            while (LOG.size() > 600) LOG.removeFirst();
        }
        changed();
    }
    static String logText() { synchronized (LOG) { return String.join("\n", LOG); } }
}
