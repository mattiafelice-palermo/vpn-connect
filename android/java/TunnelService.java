package io.github.mattiafelicepalermo.vpnconnect;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.ServiceConnection;
import android.content.pm.ServiceInfo;
import android.net.ConnectivityManager;
import android.net.IpPrefix;
import android.net.Network;
import android.net.NetworkCapabilities;
import android.net.NetworkRequest;
import android.net.VpnService;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.os.ParcelFileDescriptor;
import android.os.RemoteException;
import android.os.SystemClock;
import android.system.OsConstants;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetAddress;
import java.security.KeyStore;
import java.util.Base64;
import java.util.Collections;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import org.infradead.libopenconnect.LibOpenConnect;

/**
 * Keeps the VPN: signs in, runs openconnect, and does both again after an interruption. One thread does the work; the
 * network, the clock and the user only wake it.
 */
public final class TunnelService extends VpnService {
    private static final String STOP = "stop", NOW = "now";
    private static final int NOTE = 1, ALERT = 2;
    private static final int[] WAITS = {2, 5, 10, 20, 40, 60};

    private record Answer(int id, int what, String text) {}
    private record Pass(String host, String user, String secret, boolean portalCookie) { @Override public String toString() { return "Pass[hidden]"; } }
    private static final class Stopped extends Exception {}

    private static final LinkedBlockingQueue<Answer> ANSWERS = new LinkedBlockingQueue<>();
    private static int lastId;
    private static final Messenger INBOX = new Messenger(new Handler(Looper.getMainLooper(), m -> {
        String t = m.getData().getString("text", "");
        if (m.what == WebSignIn.LOG) State.log(t); else ANSWERS.add(new Answer(m.arg1, m.what, t));
        return true;
    }));

    private final Object gate = new Object();
    private Thread thread;
    private volatile Client client;
    private volatile boolean stopping, hurry;
    private volatile String gaveUp;
    private volatile Network network;
    private ParcelFileDescriptor tun;
    private Config config;
    private Config.Account account;
    private History.Session session;
    private long rxBefore, txBefore;
    /** When the connection was lost (uptime clock, counting sleep), 0 while all is well. */
    private volatile long lostAt;
    private boolean alerted;
    private PendingIntent settings;

    // ---- Called from the app, the tile and the notification ----

    static void connect(Context c) {
        c.startForegroundService(new Intent(c, TunnelService.class));
        if (State.phase == State.Phase.IDLE) { State.failure = ""; State.set(State.Phase.CONTACTING); }
    }
    static void disconnect(Context c) { c.startService(new Intent(c, TunnelService.class).setAction(STOP)); }
    /** Tries again at once instead of waiting. */
    static void now(Context c) { c.startService(new Intent(c, TunnelService.class).setAction(NOW)); }
    /** The sign-in window closed without saying anything. */
    static void closed(int id) { ANSWERS.add(new Answer(id, WebSignIn.CANCELLED, "")); }
    static Bundle request(State.Ask a, boolean silent) {
        Bundle b = new Bundle();
        b.putInt("id", a.id()); b.putInt("account", a.account()); b.putString("host", a.host()); b.putString("url", a.url()); b.putString("html", a.html());
        b.putBoolean("silent", silent); b.putParcelable("to", INBOX);
        return b;
    }
    static String deviceName() { String s = Build.MODEL.replaceAll("[^A-Za-z0-9 ._-]", ""); return s.isEmpty() ? "Android" : s; }

    // ---- Service ----

    private final ConnectivityManager.NetworkCallback watcher = new ConnectivityManager.NetworkCallback() {
        @Override public void onAvailable(Network n) {
            boolean other = !n.equals(network), first = network == null && !State.offline;
            network = n;
            State.offline = false;
            if (!other || first) { wake(); return; }
            State.log("New network");
            kick();
        }
        @Override public void onLost(Network n) {
            if (!n.equals(network)) return;
            network = null;
            State.offline = true;
            State.log("No network");
            Client c = client;
            if (c != null && c.open) { lost(); if (c.looping) c.pause(); }
            State.changed();
        }
    };

    @Override public void onCreate() {
        super.onCreate();
        config = Config.get(this);
        settings = PendingIntent.getActivity(this, 0, MainActivity.intent(this), PendingIntent.FLAG_IMMUTABLE);
        NotificationManager m = getSystemService(NotificationManager.class);
        m.createNotificationChannel(new NotificationChannel("vpn", "VPN status", NotificationManager.IMPORTANCE_LOW));
        m.createNotificationChannel(new NotificationChannel("alerts", "Problems and sign-in requests", NotificationManager.IMPORTANCE_HIGH));
        State.offline = false;
        // The phone's default network would be this VPN itself, which stays when the real network goes
        ConnectivityManager cm = getSystemService(ConnectivityManager.class);
        NetworkRequest real = new NetworkRequest.Builder().addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET).addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN).build();
        if (Build.VERSION.SDK_INT >= 31) cm.registerBestMatchingNetworkCallback(real, watcher, new Handler(Looper.getMainLooper())); else cm.requestNetwork(real, watcher);
        State.phaseChanged = () -> { if (thread != null) show(); Tile.refresh(this); };
    }
    @Override public int onStartCommand(Intent i, int flags, int id) {
        String what = i == null ? null : i.getAction();
        if (STOP.equals(what) || NOW.equals(what)) {
            if (thread == null) stopSelf(); else if (STOP.equals(what)) end(); else { State.log("Trying again now"); kick(); }
            return START_NOT_STICKY;
        }
        show();
        Config.Server s = config.server();
        if (thread != null) return START_NOT_STICKY;
        if (s == null) { State.set(State.Phase.IDLE); stopForeground(STOP_FOREGROUND_REMOVE); stopSelf(); return START_NOT_STICKY; }
        stopping = hurry = false;
        gaveUp = null;
        ANSWERS.clear();
        getSystemService(NotificationManager.class).cancel(ALERT);
        account = s.chosen();
        thread = new Thread(() -> run(s), "tunnel");
        thread.start();
        return START_NOT_STICKY;
    }
    /** Android calls this when another VPN takes over, or the user disconnects in the phone's settings. */
    @Override public void onRevoke() { State.log("Android ended this VPN"); gaveUp = "Another VPN took over, or the VPN was switched off in the phone's settings."; end(); }
    @Override public void onDestroy() {
        end();
        getSystemService(ConnectivityManager.class).unregisterNetworkCallback(watcher);
        State.phaseChanged = null;
        super.onDestroy();
    }

    private void end() {
        if (thread == null) return;
        stopping = true;
        State.set(State.Phase.ENDING);
        Client c = client;
        if (c != null) c.cancel();
        ANSWERS.add(new Answer(-1, 0, ""));
        wake();
    }
    private void wake() { synchronized (gate) { gate.notifyAll(); } }
    /** Something changed for the better: do not wait any longer. */
    private void kick() {
        Client c = client;
        if (c != null && c.open) { lost(); if (c.looping) c.pause(); } else hurry = true;
        wake();
    }

    // ---- The work ----

    private void run(Config.Server server) {
        String why = null;
        int misses = 0, refusals = 0;
        State.ever = false;
        State.host = server.host;
        State.user = account.user;
        lostAt = 0;
        Thread ticker = new Thread(this::tick, "clock");
        ticker.setDaemon(true);
        ticker.start();
        try {
            while (!stopping) {
                try {
                    awaitNetwork();
                    if (!State.ever) State.set(State.Phase.CONTACTING);
                    Pass p = authenticate(server.host);
                    if (!State.ever) State.set(State.Phase.CONNECTING);
                    Client c = new Client(p);
                    boolean opened;
                    try {
                        client = c;
                        if (stopping) break;
                        why = c.go();
                    } finally { client = null; opened = c.opened; rxBefore += c.rx; txBefore += c.tx; c.release(); }
                    if (opened) { misses = 0; refusals = 0; } else refusals++;
                } catch (Gp.Refused e) { why = e.getMessage(); refusals++; }
                catch (IOException e) { why = Net.explain(e); }
                if (stopping || !State.ever || !config.retry || refusals >= 3 || gaveUp != null) break;
                lost();
                State.log("Connecting again: " + why.replace('\n', ' '));
                nap(WAITS[Math.min(misses++, WAITS.length - 1)]);
                if (gaveUp != null) break;
            }
        } catch (Stopped e) { stopping = true; }
        catch (Throwable t) { State.log("Error: " + t); why = "Something went wrong in the app. The log has the details."; }
        if (gaveUp != null) why = gaveUp; else if (stopping) why = null;
        ended(why);
    }

    private void ended(String why) {
        if (tun != null) try { tun.close(); } catch (IOException ignored) {}
        tun = null;
        if (session != null) {
            session.end = System.currentTimeMillis(); session.rx = rxBefore; session.tx = txBefore;
            session.lost = why != null;
            session.how = why == null ? "Disconnected by you" : why.split("\n")[0];
            History.add(this, session);
        }
        session = null;
        rxBefore = txBefore = 0;
        State.ask = null;
        State.address = State.transport = "";
        State.rx = State.tx = State.rxSpeed = State.txSpeed = State.retryAt = 0;
        State.failure = why == null ? "" : why;
        State.log(why == null ? "Disconnected" : "Stopped: " + why);
        boolean tell = why != null && !State.visible && (!State.ever || config.notify);
        String title = State.ever ? "VPN disconnected" : "VPN could not connect";
        State.ever = false;
        getMainExecutor().execute(() -> {
            thread = null;
            NotificationManager m = getSystemService(NotificationManager.class);
            m.cancel(ALERT);
            if (tell) alert(title, why);
            State.set(State.Phase.IDLE);
            stopForeground(STOP_FOREGROUND_REMOVE);
            stopSelf();
        });
    }

    /** Waits while the phone is offline. A first connection says so instead of waiting for long. */
    private void awaitNetwork() throws Stopped, Gp.Refused {
        long until = SystemClock.elapsedRealtime() + 4000;
        synchronized (gate) {
            while (network == null && !stopping && gaveUp == null) {
                if (!State.ever && SystemClock.elapsedRealtime() > until) throw new Gp.Refused("Your phone has no internet connection.");
                try { gate.wait(State.ever ? 60_000 : 500); } catch (InterruptedException e) { throw new Stopped(); }
            }
        }
        if (stopping) throw new Stopped();
        if (gaveUp != null) throw new Gp.Refused(gaveUp);
    }
    private void nap(int seconds) throws Stopped {
        long end = SystemClock.elapsedRealtime() + seconds * 1000L;
        State.retryAt = System.currentTimeMillis() + seconds * 1000L;
        State.changed();
        synchronized (gate) {
            for (long left; !hurry && !stopping && gaveUp == null && (left = end - SystemClock.elapsedRealtime()) > 0; )
                try { gate.wait(left); } catch (InterruptedException e) { throw new Stopped(); }
        }
        hurry = false;
        State.retryAt = 0;
        if (stopping) throw new Stopped();
    }

    /** Gets a one-time pass for a gateway, by itself where the saved sign-in allows it. */
    private Pass authenticate(String host) throws IOException, Gp.Refused, Stopped {
        boolean portal = false;
        Gp.Start s;
        // Most addresses are a gateway; the portal is only worth asking when this one is not
        try { s = Net.prelogin(host, false); }
        catch (Gp.Refused e) { try { s = Net.prelogin(host, true); portal = true; } catch (Gp.Refused e2) { throw e; } }
        Logo.fetch(getApplicationContext(), host, s.url());
        Gp.Auth a = signIn(host, s, portal);
        if (!portal) return new Pass(host, a.user(), a.cookie(), a.portalCookie());
        Gp.Portal p = Net.portal(host, a);
        String gw = p.gateways().get(0);
        State.log("The portal offers " + p.gateways().size() + " gateway(s)");
        if (p.cookie() != null) return new Pass(gw, a.user(), p.cookie(), true);
        // The portal's pass is used up, so the gateway needs its own; usually without typing again
        a = signIn(gw, Net.prelogin(gw, false), false);
        return new Pass(gw, a.user(), a.cookie(), a.portalCookie());
    }

    private Gp.Auth signIn(String host, Gp.Start s, boolean portal) throws IOException, Gp.Refused, Stopped {
        String got = account.known ? silent(host, s) : null;
        if (got != null) State.log("Signed in with the saved sign-in");
        while (got == null) {
            if (!State.visible) {
                State.log("The sign-in needs you");
                State.set(State.Phase.SIGNIN);
                alert(State.ever ? "Sign in to stay connected" : "Sign in to connect", "Your organisation asks you to sign in to " + host + ".");
                synchronized (gate) { while (!State.visible && !stopping) try { gate.wait(1000); } catch (InterruptedException e) { throw new Stopped(); } }
                if (stopping) throw new Stopped();
            }
            getSystemService(NotificationManager.class).cancel(ALERT);
            // A page that was asked for earlier may have expired, and a silent attempt has used its own
            s = Net.prelogin(host, portal);
            int id = ++lastId;
            State.ask = new State.Ask(id, account.id, host, s.url(), s.html());
            State.set(State.Phase.SIGNIN);
            State.log("Opening the sign-in page");
            Answer a = answer(id, Long.MAX_VALUE);
            State.ask = null;
            if (a.what() == WebSignIn.CANCELLED) { State.log("Sign-in cancelled"); throw new Stopped(); }
            if (a.what() == WebSignIn.RESTART) { nap(1); continue; }
            if (a.what() != WebSignIn.DONE) throw new Gp.Refused(a.text());
            got = a.text();
            State.log("Signed in");
        }
        Gp.Auth a = Gp.callback(got);
        account.user = State.user = a.user();
        account.known = true;
        config.save();
        State.set(State.ever ? State.Phase.RECONNECTING : State.Phase.CONTACTING);
        return a;
    }

    /** Null when the saved sign-in is not enough. */
    private String silent(String host, Gp.Start s) throws IOException, Gp.Refused, Stopped {
        for (int round = 0; round < 3; round++) {
            int id = ++lastId;
            State.Ask ask = new State.Ask(id, account.id, host, s.url(), s.html());
            ServiceConnection link = new ServiceConnection() {
                @Override public void onServiceConnected(ComponentName n, IBinder b) {
                    Message m = Message.obtain();
                    m.setData(request(ask, true));
                    try { new Messenger(b).send(m); } catch (RemoteException e) { ANSWERS.add(new Answer(id, WebSignIn.RESTART, "")); }
                }
                @Override public void onServiceDisconnected(ComponentName n) { ANSWERS.add(new Answer(id, WebSignIn.RESTART, "")); }
            };
            Answer a;
            try {
                if (!bindService(new Intent(this, SignInService.class), link, BIND_AUTO_CREATE | BIND_IMPORTANT)) return null;
                a = answer(id, 40_000);
            } finally { try { unbindService(link); } catch (IllegalArgumentException ignored) {} }
            if (a.what() == WebSignIn.DONE) return a.text();
            if (a.what() == WebSignIn.FAILED && State.ever) throw new IOException(a.text());
            if (a.what() != WebSignIn.RESTART) return null;
            // Another account's page was still closing
            nap(1);
        }
        return null;
    }
    private Answer answer(int id, long ms) throws Stopped {
        long end = ms == Long.MAX_VALUE ? ms : SystemClock.elapsedRealtime() + ms;
        while (!stopping) {
            try {
                Answer a = ANSWERS.poll(Math.min(60_000, Math.max(0, end - SystemClock.elapsedRealtime())), TimeUnit.MILLISECONDS);
                if (a != null && a.id() == id) return a;
                if (a == null && SystemClock.elapsedRealtime() >= end) return new Answer(id, WebSignIn.NEEDS_YOU, "");
            } catch (InterruptedException e) { break; }
        }
        throw new Stopped();
    }

    // ---- Interruptions ----

    private void lost() {
        if (lostAt == 0) { lostAt = SystemClock.elapsedRealtime(); alerted = false; }
        if (!stopping && State.phase != State.Phase.SIGNIN) State.set(State.Phase.RECONNECTING);
    }
    private void restored() {
        if (lostAt == 0) return;
        State.log("Connection restored after " + Gp.span(SystemClock.elapsedRealtime() - lostAt));
        lostAt = 0;
        State.retryAt = 0;
        if (alerted) getSystemService(NotificationManager.class).cancel(ALERT);
        if (!stopping) State.set(State.Phase.CONNECTED);
    }
    /** Every second while someone looks, otherwise rarely. */
    private void tick() {
        long rx = 0, tx = 0, at = SystemClock.elapsedRealtime(), saved = at;
        int growth = 0;
        while (thread != null && !(stopping && client == null)) {
            try { Thread.sleep(State.visible || lostAt != 0 ? 1000 : 10_000); } catch (InterruptedException e) { return; }
            Client c = client;
            if (c != null && c.looping) c.requestStats();
            if (c != null && c.opened) { State.rx = rxBefore + c.rx; State.tx = txBefore + c.tx; }
            long now = SystemClock.elapsedRealtime(), r = State.rx, t = State.tx, gone = lostAt;
            State.rxSpeed = Math.max(0, (r - rx) * 1000 / Math.max(1, now - at));
            State.txSpeed = Math.max(0, (t - tx) * 1000 / Math.max(1, now - at));
            // Arriving data is the best proof that the tunnel works, whatever else was or was not reported
            growth = gone != 0 && c != null && c.looping && r > rx ? growth + 1 : 0;
            if (growth >= 3) { restored(); growth = 0; }
            rx = r; tx = t; at = now;
            if (gone != 0 && lostAt != 0) {
                if (!alerted && now - gone > 30_000 && config.notify && !State.visible && State.phase == State.Phase.RECONNECTING) {
                    alerted = true;
                    alert("VPN connection lost", State.offline ? "Your phone is offline. The VPN comes back with the network." : "Trying to restore it.");
                }
                if (config.minutes > 0 && !State.offline && State.phase == State.Phase.RECONNECTING && now - gone > config.minutes * 60_000L) {
                    gaveUp = "The connection was lost and could not be restored within " + Gp.span(config.minutes * 60_000L) + ".";
                    if (c != null) c.cancel();
                    wake();
                }
            }
            History.Session s = session;
            if (s != null && now - saved > 60_000) { saved = now; s.end = System.currentTimeMillis(); s.rx = r; s.tx = t; History.keep(this, s); }
            State.changed();
        }
    }

    // ---- Notifications ----

    private void show() {
        PendingIntent stop = PendingIntent.getService(this, 1, new Intent(this, TunnelService.class).setAction(STOP), PendingIntent.FLAG_IMMUTABLE);
        String title = switch (State.phase) { case CONNECTED -> "Connected"; case RECONNECTING -> "Reconnecting"; case ENDING -> "Disconnecting"; case SIGNIN -> "Waiting for your sign-in"; default -> "Connecting"; };
        Notification n = new Notification.Builder(this, "vpn").setSmallIcon(R.drawable.ic_link).setColor(Ui.PRI).setContentTitle(title).setContentText(State.host)
            .setContentIntent(settings).setOngoing(true).setOnlyAlertOnce(true).setShowWhen(false)
            .addAction(new Notification.Action.Builder(null, State.up() ? "Disconnect" : "Cancel", stop).build()).build();
        if (Build.VERSION.SDK_INT >= 34) startForeground(NOTE, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_SYSTEM_EXEMPTED);
        else startForeground(NOTE, n);
    }
    private void alert(String title, String text) {
        getSystemService(NotificationManager.class).notify(ALERT, new Notification.Builder(this, "alerts").setSmallIcon(R.drawable.ic_link).setColor(Ui.PRI)
            .setContentTitle(title).setContentText(text).setStyle(new Notification.BigTextStyle().bigText(text)).setContentIntent(settings).setAutoCancel(true).build());
    }

    /** The certificate authorities this phone trusts, in the one file format openconnect can read. */
    private File authorities() throws Exception {
        File f = new File(getNoBackupFilesDir(), "authorities.pem");
        KeyStore ks = KeyStore.getInstance("AndroidCAStore");
        ks.load(null);
        Base64.Encoder e = Base64.getMimeEncoder(64, new byte[] {'\n'});
        try (FileOutputStream o = new FileOutputStream(f)) {
            for (String a : Collections.list(ks.aliases())) {
                // Same rule as the sign-in page: only Android's own list, not certificates added by hand
                if (a.startsWith("system:")) o.write(("-----BEGIN CERTIFICATE-----\n" + e.encodeToString(ks.getCertificate(a).getEncoded()) + "\n-----END CERTIFICATE-----\n").getBytes());
            }
            // Only the test build has this one
            int test = getResources().getIdentifier("test_ca", "raw", getPackageName());
            if (test != 0) try (InputStream in = getResources().openRawResource(test)) { byte[] b = new byte[4096]; for (int n; (n = in.read(b)) > 0; ) o.write(b, 0, n); }
        }
        return f;
    }

    // ---- One openconnect session ----

    private final class Client extends LibOpenConnect {
        private final Pass pass;
        private String lastError = "", refused;
        private boolean asked;
        volatile boolean open, opened, looping;
        volatile long rx, tx;

        Client(Pass p) { super("PAN GlobalProtect"); pass = p; }

        // The network, the clock and the user poke a running session from their own threads; never one that is being freed
        private final Object guard = new Object();
        private boolean dead;
        @Override public void pause() { synchronized (guard) { if (!dead) super.pause(); } }
        @Override public void requestStats() { synchronized (guard) { if (!dead) super.requestStats(); } }
        @Override public void cancel() { synchronized (guard) { if (!dead) super.cancel(); } }
        void release() { synchronized (guard) { dead = true; } destroy(); }

        /** Returns why it ended. */
        String go() throws Exception {
            State.log("openconnect " + getVersion() + ", Android " + Build.VERSION.RELEASE);
            setLogLevel(PRG_INFO);
            setProtocol("gp");
            setReportedOS("android");
            setLocalName(deviceName());
            setSystemTrust(false);
            setCAFile(authorities().getPath());
            if (parseURL("https://" + pass.host + "/gateway:" + (pass.portalCookie ? "portal-userauthcookie" : "prelogin-cookie")) != 0) return "That server address could not be used.";
            if (obtainCookie() != 0) return refused != null ? refused : because("The server did not accept the sign-in.");
            if (makeCSTPConnection() != 0) return because("The server accepted the sign-in but did not open the VPN.");
            if (setupDTLS(60) != 0) State.log("UDP is not available, using HTTPS");
            // openconnect restores a session by itself for as long as the server knows it. A pause makes it return 0 and
            // keeps everything open; calling it again connects at once, which is how a new network is taken into use.
            int r;
            do {
                if (opened) awaitNetwork();
                looping = true;
                r = mainloop(7 * 86400, RECONNECT_INTERVAL_MIN);
                looping = false;
            } while (r == 0 && !stopping && gaveUp == null);
            open = false;
            State.log("openconnect ended, code " + r);
            return because("The server ended the VPN session.");
        }
        private String because(String s) { return lastError.isEmpty() ? s : s + "\n" + lastError; }

        @Override public int onProcessAuthForm(AuthForm f) {
            if (asked) {
                refused = because("The server did not accept the sign-in.");
                return OC_FORM_RESULT_CANCELLED;
            }
            asked = true;
            for (FormOpt o : f.opts) {
                if (o.type == OC_FORM_OPT_TEXT) o.value = pass.user;
                else if (o.type == OC_FORM_OPT_PASSWORD) o.value = pass.secret;
            }
            return OC_FORM_RESULT_OK;
        }
        /** Called only when openconnect's own check has failed. */
        @Override public int onValidatePeerCert(String why) { refused = "The server's certificate is not trusted: " + why; return -1; }
        @Override public void onProtectSocket(int fd) { if (!protect(fd)) State.log("Warning: a VPN socket could not be kept outside the tunnel"); }

        @Override public void onProgress(int level, String msg) {
            String l = Gp.redact(msg.trim(), pass.secret);
            State.log(l);
            if (level == PRG_ERR && !l.contains("Unknown error") && !l.contains("https://") && !l.startsWith("<") && !l.startsWith("Unknown packet")) lastError = l;
            if (l.contains("ESP session established") || l.contains("ESP tunnel connected")) { State.transport = "ESP over UDP"; if (open) restored(); }
            if (l.contains("using HTTPS instead") || l.contains("ESP detected dead peer")) State.transport = "HTTPS (TLS)";
            if (open && (l.contains("ead Peer Detection") || l.contains("detected dead peer") || l.contains("Failed to reconnect") || l.contains("remaining timeout"))) lost();
            var m = SLEEP.matcher(l);
            State.retryAt = m.find() ? System.currentTimeMillis() + Integer.parseInt(m.group(1)) * 1000L : 0;
        }
        @Override public void onReconnected() { State.transport = "HTTPS (TLS)"; restored(); }
        @Override public void onStatsUpdate(VPNStats s) { rx = s.rxBytes; tx = s.txBytes; }

        @Override public void onSetupTun() {
            try {
                IPInfo ip = getIPInfo();
                ParcelFileDescriptor t = establish(ip);
                if (t == null) { lastError = "Android did not allow this app to open a VPN."; return; }
                // The old one stayed until now, so nothing left the phone unprotected in between
                ParcelFileDescriptor old = tun;
                tun = t;
                if (old != null) old.close();
                if (setupTunFD(t.getFd()) != 0) return;
                State.address = ip.addr != null ? ip.addr : ip.addr6;
                if (State.transport.isEmpty()) State.transport = "HTTPS (TLS)";
                lastError = "";
                open = opened = true;
                if (session == null) {
                    State.since = System.currentTimeMillis();
                    History.Session s = new History.Session();
                    s.server = State.host; s.user = State.user; s.start = s.end = State.since;
                    History.keep(TunnelService.this, s);
                    session = s;
                }
                State.ever = true;
                if (lostAt != 0) restored(); else State.set(State.Phase.CONNECTED);
            } catch (Exception e) { lastError = "Android refused the VPN settings: " + e.getMessage(); State.log(lastError); }
        }

        private ParcelFileDescriptor establish(IPInfo ip) throws Exception {
            Builder b = new Builder().setSession("VPN Connect").setBlocking(false).setConfigureIntent(settings);
            // The app's own traffic stays outside, so it can reach the server again after a network change
            b.addDisallowedApplication(getPackageName());
            // A VPN counts as metered unless told otherwise, which would hold back other apps on Wi-Fi
            if (Build.VERSION.SDK_INT >= 29) b.setMetered(false);
            boolean four = ip.addr != null, six = ip.addr6 != null || ip.netmask6 != null;
            if (four) b.addAddress(ip.addr, 32);
            if (six) b.addAddress((ip.addr6 != null ? ip.addr6 : ip.netmask6).replaceFirst("/.*", ""), 128);
            b.setMtu(ip.MTU >= 1280 ? ip.MTU : 1280);
            int routes = 0;
            for (String s : ip.splitIncludes) {
                Gp.Net n = Gp.net(s);
                if (n == null || (n.addr().length == 4 ? !four : !six)) { State.log("Skipped route " + s); continue; }
                b.addRoute(InetAddress.getByAddress(n.addr()), n.bits());
                routes++;
            }
            boolean all = routes == 0;
            if (all) { if (four) b.addRoute("0.0.0.0", 0); if (six) b.addRoute("::", 0); }
            // With only some networks in the tunnel, the rest of the phone's IPv6 must keep working
            else if (!six) b.allowFamily(OsConstants.AF_INET6);
            for (String s : ip.splitExcludes) {
                Gp.Net n = Gp.net(s);
                if (n != null && Build.VERSION.SDK_INT >= 33) b.excludeRoute(new IpPrefix(InetAddress.getByAddress(n.addr()), n.bits()));
                else State.log("Skipped exception " + s);
            }
            for (String s : ip.DNS) {
                byte[] a = Gp.ip(s);
                if (a == null || (a.length == 4 ? !four : !six)) continue;
                b.addDnsServer(InetAddress.getByAddress(a));
                if (!all) b.addRoute(InetAddress.getByAddress(a), a.length * 8);
            }
            if (ip.domain != null) for (String d : ip.domain.split("[ ,]+")) if (!d.isEmpty()) b.addSearchDomain(d);
            State.log("Tunnel: " + (all ? "all traffic" : routes + " networks") + ", " + ip.DNS.size() + " name servers, MTU " + ip.MTU);
            return b.establish();
        }
    }
    private static final java.util.regex.Pattern SLEEP = java.util.regex.Pattern.compile("sleep (\\d+)s, remaining");

    static { System.loadLibrary("openconnect"); }
}
