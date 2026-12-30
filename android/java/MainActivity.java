package io.github.mattiafelicepalermo.vpnconnect;

import android.Manifest;
import android.animation.LayoutTransition;
import android.app.Activity;
import android.app.Dialog;
import android.app.StatusBarManager;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.content.res.ColorStateList;
import android.graphics.Bitmap;
import android.graphics.Typeface;
import android.graphics.drawable.Icon;
import android.net.Uri;
import android.net.VpnService;
import android.os.Build;
import android.os.Bundle;
import android.os.PowerManager;
import android.provider.Settings;
import android.text.format.DateFormat;
import android.text.format.DateUtils;
import android.text.format.Formatter;
import android.view.Gravity;
import android.view.Menu;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.PopupMenu;
import android.widget.ScrollView;
import android.widget.TextView;
import android.widget.Toast;
import java.util.Date;
import java.util.List;
import java.util.Locale;

/** The app's window: four pages and the bar that switches between them. */
public final class MainActivity extends Activity {
    private static final int ASK_VPN = 1, SIGN_IN = 3;
    private static final String[] TABS = {"Connection", "Servers", "History", "Settings"};
    private static final int[] ICONS = {R.drawable.ic_link, R.drawable.ic_servers, R.drawable.ic_history, R.drawable.ic_settings};
    /** The sign-in page that was opened last, so it is opened once. */
    private static int launched;

    private Ui ui;
    private Config config;
    private FrameLayout pages;
    private LinearLayout bar;
    private final ScrollView[] page = new ScrollView[4];
    private int tab;

    // Connection page
    private LinearLayout news, chip, details, logCard;
    private TextView newsText, chipHost, chipUser, title, sub, button, again, logHead, logView;
    private ImageView dot, logo;
    private EditText address;
    private String logoOf = "";
    private Bitmap logoShown;
    private boolean logOpen;
    private final TextView[] values = new TextView[5];
    private TextView updateLine;
    private State.Phase lastPhase;

    /** Brings the app to the front as the launcher does, which keeps an open sign-in page. */
    static Intent intent(Context c) { return new Intent(c, MainActivity.class).setAction(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK); }

    @Override protected void onCreate(Bundle b) {
        super.onCreate(b);
        ui = new Ui(this);
        config = Config.get(this);
        if (State.phase == State.Phase.IDLE) History.tidy(this);
        FrameLayout root = new FrameLayout(this);
        root.addView(new Ui.Sky(this), new FrameLayout.LayoutParams(-1, -1));
        LinearLayout all = ui.column();
        pages = new FrameLayout(this);
        all.addView(pages, new LinearLayout.LayoutParams(-1, 0, 1));
        bar = ui.row();
        bar.setBackgroundColor(0xa6f1f8fc);
        for (int i = 0; i < 4; i++) bar.addView(tabButton(i), new LinearLayout.LayoutParams(0, -2, 1));
        all.addView(bar);
        root.addView(all, new FrameLayout.LayoutParams(-1, -1));
        ui.edges(root, (l, t, r, bo) -> { pages.setPadding(l, t, r, 0); bar.setPadding(l, ui.dp(6), r, bo + ui.dp(6)); });
        setContentView(root);
        for (int i = 0; i < 4; i++) {
            page[i] = new ScrollView(this);
            page[i].setClipToPadding(false);
            page[i].setVisibility(View.GONE);
            pages.addView(page[i], new FrameLayout.LayoutParams(-1, -1));
        }
        connection();
        open(b == null ? 0 : b.getInt("tab"), false);
    }
    @Override protected void onSaveInstanceState(Bundle b) { super.onSaveInstanceState(b); b.putInt("tab", tab); }
    @Override protected void onStart() {
        super.onStart();
        State.visible = true;
        State.screen = this::render;
        render();
        Update.check(this, false);
    }
    @Override protected void onStop() { State.visible = false; State.screen = null; super.onStop(); }
    @SuppressWarnings("deprecation") @Override public void onBackPressed() { if (tab != 0) open(0, true); else super.onBackPressed(); }

    // ---- Pages ----

    private View tabButton(int i) {
        LinearLayout l = ui.column();
        l.setGravity(Gravity.CENTER);
        l.setMinimumHeight(ui.dp(56));
        ImageView im = ui.icon(ICONS[i], Ui.MUTED, null, null);
        im.setScaleType(ImageView.ScaleType.FIT_CENTER);
        im.setPadding(ui.dp(16), ui.dp(4), ui.dp(16), ui.dp(4));
        l.addView(im, ui.lp(56, 32, 0, 0, 0, 2));
        TextView t = ui.text(TABS[i], 12, Ui.MUTED, true);
        t.setGravity(Gravity.CENTER);
        l.addView(t);
        l.setOnClickListener(v -> open(i, true));
        l.setAccessibilityDelegate(new View.AccessibilityDelegate() {
            @Override public void onInitializeAccessibilityNodeInfo(View h, android.view.accessibility.AccessibilityNodeInfo n) { super.onInitializeAccessibilityNodeInfo(h, n); n.setClassName("android.widget.Button"); n.setSelected(tab == i); }
        });
        return l;
    }
    private void open(int i, boolean smooth) {
        ScrollView from = page[tab], to = page[i];
        boolean same = tab == i && to.getVisibility() == View.VISIBLE;
        tab = i;
        if (i == 1) servers();
        if (i == 2) history();
        if (i == 3) { settings(); if (config.updates) Update.check(this, System.currentTimeMillis() - config.checked > 60_000); }
        for (int k = 0; k < 4; k++) {
            LinearLayout l = (LinearLayout) bar.getChildAt(k);
            ImageView im = (ImageView) l.getChildAt(0);
            im.setImageTintList(ColorStateList.valueOf(k == i ? 0xffffffff : Ui.MUTED));
            im.setBackground(k == i ? ui.round(Ui.PRI, 16, 0) : null);
            ((TextView) l.getChildAt(1)).setTextColor(k == i ? Ui.DEEP : Ui.MUTED);
        }
        if (same) return;
        for (ScrollView p : page) if (p != from && p != to) { p.animate().cancel(); p.setVisibility(View.GONE); }
        to.animate().cancel();
        to.setVisibility(View.VISIBLE);
        if (!smooth || from == to) { to.setAlpha(1); to.setTranslationY(0); return; }
        to.bringToFront(); // a quick tap must reach the new page, not the one that is fading
        from.animate().alpha(0).setStartDelay(0).setDuration(90).withEndAction(() -> { if (page[tab] != from) from.setVisibility(View.GONE); });
        to.setAlpha(0);
        to.setTranslationY(ui.dp(14));
        to.animate().alpha(1).translationY(0).setStartDelay(60).setDuration(220).setInterpolator(new android.view.animation.PathInterpolator(.2f, 0, 0, 1)).withEndAction(null);
        render();
    }
    /** An empty page with its heading. */
    private LinearLayout fresh(int i, String heading) {
        int at = page[i].getScrollY();
        page[i].removeAllViews();
        LinearLayout col = ui.column();
        col.setPadding(ui.dp(20), ui.dp(16), ui.dp(20), ui.dp(24));
        TextView h = ui.text(heading, 22, Ui.INK, true);
        if (Build.VERSION.SDK_INT >= 28) h.setAccessibilityHeading(true);
        col.addView(h, ui.lp(-1, -2, 0, 4, 0, 16));
        page[i].addView(col, new ScrollView.LayoutParams(-1, -2));
        page[i].post(() -> page[i].scrollTo(0, at));
        return col;
    }

    // ---- Connection ----

    private void connection() {
        LinearLayout col = fresh(0, "VPN Connect");
        col.setLayoutTransition(smooth());

        news = ui.row();
        news.setBackground(ui.round(0xe600658e, 18, 0));
        news.setPadding(ui.dp(16), 0, ui.dp(4), 0);
        newsText = ui.text("", 15, 0xffffffff, true);
        news.addView(newsText, new LinearLayout.LayoutParams(0, -2, 1));
        TextView get = ui.link("Download", v -> browse(config.newUrl));
        get.setTextColor(0xffffffff);
        news.addView(get);
        col.addView(news, ui.lp(-1, -2, 0, 0, 0, 12));

        LinearLayout card = ui.card();
        card.setGravity(Gravity.CENTER_HORIZONTAL);
        card.setPadding(ui.dp(16), ui.dp(16), ui.dp(16), ui.dp(16));
        card.setLayoutTransition(smooth());

        chip = ui.row();
        chip.setMinimumHeight(ui.dp(60));
        chip.setPadding(ui.dp(14), ui.dp(8), ui.dp(10), ui.dp(8));
        chip.setBackground(new android.graphics.drawable.RippleDrawable(ColorStateList.valueOf(0x2600658e), ui.round(0x99ffffff, 16, 0), null));
        logo = new ImageView(this);
        logo.setScaleType(ImageView.ScaleType.FIT_CENTER);
        logo.setAdjustViewBounds(true);
        logo.setMaxWidth(ui.dp(110));
        logo.setMaxHeight(ui.dp(36));
        chip.addView(logo, ui.lp(-2, -2, 0, 0, 12, 0));
        chipHost = ui.text("", 15, Ui.INK, true);
        chipUser = ui.text("", 13, Ui.MUTED, false);
        for (TextView t : new TextView[] {chipHost, chipUser}) { t.setSingleLine(true); t.setEllipsize(android.text.TextUtils.TruncateAt.END); }
        chip.addView(ui.words(chipHost, chipUser), new LinearLayout.LayoutParams(0, -2, 1));
        chip.addView(ui.icon(R.drawable.ic_next, Ui.MUTED, null, null), ui.lp(24, 24, 6, 0, 0, 0));
        chip.setOnClickListener(v -> open(1, true));
        Ui.role(chip);
        card.addView(chip, ui.lp(-1, -2, 0, 0, 0, 0));

        dot = new ImageView(this);
        dot.setImageResource(R.drawable.ic_link);
        dot.setScaleType(ImageView.ScaleType.FIT_CENTER);
        dot.setPadding(ui.dp(22), ui.dp(22), ui.dp(22), ui.dp(22));
        card.addView(dot, ui.lp(88, 88, 0, 24, 0, 16));
        title = ui.text("", 26, Ui.INK, true);
        title.setGravity(Gravity.CENTER);
        title.setAccessibilityLiveRegion(View.ACCESSIBILITY_LIVE_REGION_POLITE);
        card.addView(title, ui.lp(-1, -2, 0, 0, 0, 6));
        sub = ui.text("", 15, Ui.MUTED, false);
        sub.setGravity(Gravity.CENTER);
        card.addView(sub, ui.lp(-1, -2, 6, 0, 6, 18));

        details = ui.column();
        String[] names = {"Connected for", "Your address", "Protection", "Received", "Sent"};
        for (int i = 0; i < names.length; i++) {
            LinearLayout r = ui.row();
            r.addView(ui.text(names[i], 15, Ui.MUTED, false), new LinearLayout.LayoutParams(0, -2, 1));
            r.addView(values[i] = ui.text("", 15, Ui.INK, true));
            details.addView(r, ui.lp(-1, -2, 0, 7, 0, 7));
        }
        card.addView(details, ui.lp(-1, -2, 8, 0, 8, 16));

        address = ui.address(this::press);
        card.addView(address, ui.lp(-1, -2, 0, 0, 0, 12));
        button = ui.button("", Ui.PRI, v -> press());
        card.addView(button, ui.lp(-1, -2, 0, 0, 0, 0));
        again = ui.link("Try now", v -> TunnelService.now(this));
        card.addView(again, ui.lp(-1, -2, 0, 6, 0, 0));
        col.addView(card, ui.lp(-1, -2, 0, 0, 0, 14));

        logCard = ui.card();
        logCard.setPadding(ui.dp(6), ui.dp(2), ui.dp(6), ui.dp(2));
        LinearLayout head = ui.row();
        logHead = ui.link("Show log", v -> { logOpen = !logOpen; render(); });
        head.addView(logHead);
        head.addView(new View(this), new LinearLayout.LayoutParams(0, 1, 1));
        head.addView(ui.link("Copy", v -> {
            getSystemService(ClipboardManager.class).setPrimaryClip(ClipData.newPlainText("VPN Connect log", State.logText()));
            if (Build.VERSION.SDK_INT < 33) Toast.makeText(this, "Log copied", Toast.LENGTH_SHORT).show(); // newer Android says it by itself
        }));
        logCard.addView(head);
        logView = ui.text("", 12, Ui.INK, false);
        logView.setTypeface(Typeface.MONOSPACE);
        logView.setTextIsSelectable(true);
        logCard.addView(logView, ui.lp(-1, -2, 12, 0, 12, 14));
        col.addView(logCard, ui.lp(-1, -2, 0, 0, 0, 0));
    }

    private void press() {
        switch (State.phase) {
            case IDLE -> begin();
            case ENDING -> {}
            default -> TunnelService.disconnect(this);
        }
    }
    private void begin() {
        if (config.servers.isEmpty()) {
            String h = Gp.host(address.getText().toString());
            if (h.isEmpty()) { State.failure = "Enter your VPN server's address first."; render(); return; }
            config.add(h);
            address.clearFocus();
            getSystemService(InputMethodManager.class).hideSoftInputFromWindow(address.getWindowToken(), 0);
        }
        State.failure = "";
        // Android asks once whether this app may open a VPN
        Intent ask = VpnService.prepare(this);
        if (ask != null) startActivityForResult(ask, ASK_VPN); else go();
    }
    private void go() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED)
            requestPermissions(new String[] {Manifest.permission.POST_NOTIFICATIONS}, 2);
        TunnelService.connect(this);
    }
    @Override protected void onActivityResult(int code, int result, Intent data) {
        if (code == ASK_VPN) { if (result == RESULT_OK) go(); else { State.failure = "Android needs your permission before this app can open a VPN."; render(); } }
        if (code == SIGN_IN && result != RESULT_OK) TunnelService.closed(launched);
    }

    private void render() {
        State.Phase p = State.phase;
        State.Ask ask = State.ask;
        if (ask != null && ask.id() != launched && State.visible) {
            launched = ask.id();
            startActivityForResult(new Intent(this, SignInActivity.class).putExtras(TunnelService.request(ask, false)), SIGN_IN);
            overridePendingTransition(0, 0);
        }
        // The lists name the active account, so they follow a change
        if (lastPhase != p) { lastPhase = p; if (tab == 1) servers(); if (tab == 2) history(); }
        if (tab == 3 && updateLine != null) put(updateLine, updateText());
        if (tab != 0) return;

        String v = Update.waiting(this);
        news.setVisibility(v.isEmpty() ? View.GONE : View.VISIBLE);
        put(newsText, "Version " + v + " is available");
        boolean idle = p == State.Phase.IDLE, bad = idle && !State.failure.isEmpty(), up = State.up();
        Config.Server s = config.server();
        chip.setVisibility(s == null ? View.GONE : View.VISIBLE);
        if (s != null) {
            String host = idle ? s.host : State.host, user = idle ? s.chosen().user : State.user;
            put(chipHost, host);
            put(chipUser, user.isEmpty() ? "Not signed in yet" : user);
            if (!logoOf.equals(host) || logoShown == null) { logoOf = host; logoShown = Logo.load(this, host); logo.setImageBitmap(logoShown); logo.setVisibility(logoShown == null ? View.GONE : View.VISIBLE); }
        }
        put(title, switch (p) {
            case IDLE -> bad ? "Not connected" : "Ready to connect";
            case CONTACTING -> "Contacting the server"; case SIGNIN -> State.ever ? "Sign in again" : "Sign in"; case CONNECTING -> "Connecting";
            case CONNECTED -> "Connected"; case RECONNECTING -> "Reconnecting"; case ENDING -> "Disconnecting";
        });
        long wait = (State.retryAt - System.currentTimeMillis() + 999) / 1000;
        put(sub, bad ? State.failure : switch (p) {
            case IDLE -> s == null ? "You sign in with your organisation's page, inside this app." : "";
            case RECONNECTING -> State.offline ? "Waiting for a network" : wait > 0 ? "The connection was interrupted. Next attempt in " + wait + " s." : "The connection was interrupted. Trying again…";
            case SIGNIN -> State.ever ? "Your organisation asks you to sign in again." : "";
            default -> "";
        });
        sub.setVisibility(sub.length() > 0 ? View.VISIBLE : View.GONE);
        sub.setTextColor(bad ? Ui.WINE : Ui.MUTED);
        int c = bad ? Ui.BERRY : p == State.Phase.CONNECTED ? Ui.GREEN : idle ? 0xff5c7f90 : Ui.PRI;
        if (!Integer.valueOf(c).equals(dot.getTag())) { dot.setTag(c); dot.setBackground(ui.round(c, 44, 0)); }
        details.setVisibility(up ? View.VISIBLE : View.GONE);
        if (up) {
            long t = Math.max(0, (System.currentTimeMillis() - State.since) / 1000);
            put(values[0], String.format(Locale.ROOT, "%d:%02d:%02d", t / 3600, t / 60 % 60, t % 60));
            put(values[1], State.address);
            put(values[2], State.transport);
            put(values[3], amount(State.rx, State.rxSpeed));
            put(values[4], amount(State.tx, State.txSpeed));
        }
        address.setVisibility(s == null ? View.VISIBLE : View.GONE);
        put(button, idle ? (bad ? "Try again" : "Connect") : up ? "Disconnect" : "Cancel");
        ui.paint(button, up ? Ui.BERRY : idle ? Ui.PRI : 0xff45626f);
        button.setEnabled(p != State.Phase.ENDING);
        button.setAlpha(p != State.Phase.ENDING ? 1 : .5f);
        again.setVisibility(p == State.Phase.RECONNECTING && !State.offline ? View.VISIBLE : View.GONE);
        put(logHead, logOpen ? "Hide log" : "Show log");
        logView.setVisibility(logOpen ? View.VISIBLE : View.GONE);
        if (logOpen && !logView.hasSelection()) put(logView, State.logText());
    }
    private String amount(long n, long speed) { return Formatter.formatShortFileSize(this, n) + (speed > 0 ? "  ·  " + Formatter.formatShortFileSize(this, speed) + "/s" : ""); }

    // ---- Servers ----

    private void servers() {
        LinearLayout col = fresh(1, "Servers");
        boolean busy = State.phase != State.Phase.IDLE;
        if (config.servers.isEmpty()) col.addView(ui.text("No servers yet. Add the address your organisation gave you.", 15, Ui.MUTED, false), ui.lp(-1, -2, 0, 0, 0, 16));
        for (int i = 0; i < config.servers.size(); i++) {
            int at = i;
            Config.Server s = config.servers.get(i);
            LinearLayout card = ui.card();
            card.setPadding(ui.dp(18), ui.dp(12), ui.dp(8), ui.dp(8));
            LinearLayout head = ui.row();
            Bitmap b = Logo.load(this, s.host);
            if (b != null) {
                ImageView l = new ImageView(this);
                l.setImageBitmap(b);
                l.setAdjustViewBounds(true);
                l.setMaxWidth(ui.dp(90));
                l.setMaxHeight(ui.dp(30));
                head.addView(l, ui.lp(-2, -2, 0, 0, 12, 0));
            }
            head.addView(ui.text(s.host, 17, Ui.INK, true), new LinearLayout.LayoutParams(0, -2, 1));
            boolean mine = busy && i == config.selected;
            if (!mine) head.addView(ui.icon(R.drawable.ic_close, Ui.MUTED, "Remove " + s.host, v -> ui.dialog("Remove this server?", s.host + ", its accounts and their saved sign-ins are deleted from this phone.", null, "Remove", Ui.BERRY, () -> { config.remove(this, s); servers(); })), ui.lp(48, 48, 0, 0, 0, 0));
            card.addView(head);
            // Accounts belong to their server: indented, along a line
            LinearLayout tree = ui.row();
            View rail = new View(this);
            rail.setBackgroundColor(0x4000658e);
            tree.addView(rail, new LinearLayout.LayoutParams(ui.dp(2), -1));
            LinearLayout list = ui.column();
            for (int k = 0; k < s.accounts.size(); k++) list.addView(account(at, k, busy));
            TextView more = ui.link("Add another account", v -> { s.accounts.add(config.account()); config.save(); servers(); });
            more.setGravity(Gravity.CENTER_VERTICAL);
            // One that was never used is enough
            if (s.accounts.stream().noneMatch(a -> a.user.isEmpty())) list.addView(more);
            tree.addView(list, new LinearLayout.LayoutParams(0, -2, 1));
            card.addView(tree, ui.lp(-1, -2, 4, 4, 0, 4));
            col.addView(card, ui.lp(-1, -2, 0, 0, 0, 14));
        }
        col.addView(ui.button("Add a server", Ui.PRI, v -> addServer()), ui.lp(-1, -2, 0, 0, 0, 12));
        col.addView(ui.text("Tap an account to use it. Every account keeps its own sign-in.", 14, Ui.MUTED, false));
    }
    private View account(int at, int k, boolean busy) {
        Config.Server s = config.servers.get(at);
        Config.Account a = s.accounts.get(k);
        boolean chosen = at == config.selected && k == s.account;
        LinearLayout l = ui.row();
        l.setMinimumHeight(ui.dp(60));
        l.setPadding(ui.dp(12), ui.dp(6), 0, ui.dp(6));
        TextView n = ui.text(a.name(), 15, Ui.INK, chosen);
        n.setSingleLine(true);
        n.setEllipsize(android.text.TextUtils.TruncateAt.END);
        String how = a.known ? "Sign-in saved" : "Not signed in yet";
        l.addView(ui.words(n, ui.text(chosen ? (busy ? "In use" : "Selected") + "  ·  " + how : how, 13, chosen ? Ui.PRI : Ui.MUTED, chosen)), new LinearLayout.LayoutParams(0, -2, 1));
        ui.press(l, 14);
        l.setOnClickListener(v -> {
            if (chosen) { open(0, true); return; }
            if (busy) { ui.dialog("Disconnect first", "You can use another account once the current connection has ended.", null, "Disconnect", Ui.BERRY, () -> TunnelService.disconnect(this)); return; }
            config.selected = at; s.account = k; config.save(); State.failure = ""; open(0, true);
        });
        Ui.role(l);
        if ((a.known || s.accounts.size() > 1) && !(busy && chosen)) {
            ImageView m = ui.icon(R.drawable.ic_more, Ui.MUTED, "Options for " + a.name(), null);
            ui.press(m, 24);
            m.setOnClickListener(v -> {
                PopupMenu pm = new PopupMenu(this, v);
                if (a.known) pm.getMenu().add(Menu.NONE, 1, 0, "Forget the saved sign-in");
                if (s.accounts.size() > 1) pm.getMenu().add(Menu.NONE, 2, 1, "Remove this account");
                pm.setOnMenuItemClickListener(i -> {
                    if (i.getItemId() == 1) ui.dialog("Forget this sign-in?", "You will have to sign in to " + s.host + " again as " + a.name() + ".", null, "Forget", Ui.BERRY, () -> { config.forget(this, a); servers(); });
                    else ui.dialog("Remove this account?", a.name() + " and its saved sign-in are deleted from this phone.", null, "Remove", Ui.BERRY, () -> { config.remove(this, s, a); servers(); });
                    return true;
                });
                pm.show();
            });
            Ui.role(m);
            l.addView(m, ui.lp(48, 48, 0, 0, 0, 0));
        }
        return l;
    }
    private void addServer() {
        TextView bad = ui.text("", 14, Ui.WINE, false);
        LinearLayout l = ui.column();
        Dialog[] d = new Dialog[1];
        EditText[] e = new EditText[1];
        Runnable add = () -> {
            String h = Gp.host(e[0].getText().toString());
            if (h.isEmpty()) { bad.setText("This does not look like a server address."); return; }
            boolean busy = State.phase != State.Phase.IDLE;
            int was = config.selected;
            config.add(h);
            if (busy) { config.selected = was; config.save(); }
            d[0].dismiss();
            servers();
        };
        e[0] = ui.address(add);
        l.addView(e[0]);
        l.addView(bad, ui.lp(-1, -2, 4, 6, 0, 4));
        l.addView(ui.button("Add", Ui.PRI, v -> add.run()), ui.lp(-1, -2, 0, 4, 0, 0));
        d[0] = ui.dialog("Add a server", "The same address the GlobalProtect app uses.", l, null, 0, null);
        e[0].requestFocus();
        d[0].getWindow().setSoftInputMode(android.view.WindowManager.LayoutParams.SOFT_INPUT_STATE_VISIBLE | android.view.WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
    }

    // ---- History ----

    private void history() {
        LinearLayout col = fresh(2, "History");
        List<History.Session> all = History.load(this);
        if (all.isEmpty()) { col.addView(ui.text("Your past connections will be listed here. They stay on this phone.", 15, Ui.MUTED, false)); return; }
        String day = "";
        LinearLayout card = null;
        for (History.Session s : all.subList(0, Math.min(100, all.size()))) {
            String d = DateUtils.isToday(s.start) ? "Today" : DateUtils.isToday(s.start + 86400_000L) ? "Yesterday" : DateUtils.formatDateTime(this, s.start, DateUtils.FORMAT_SHOW_DATE | DateUtils.FORMAT_ABBREV_MONTH);
            if (!d.equals(day)) {
                day = d;
                col.addView(ui.text(d, 14, Ui.DEEP, true), ui.lp(-1, -2, 6, 0, 0, 6));
                card = ui.card();
                col.addView(card, ui.lp(-1, -2, 0, 0, 0, 14));
            }
            LinearLayout r = ui.column();
            LinearLayout one = ui.row();
            java.text.DateFormat f = DateFormat.getTimeFormat(this);
            one.addView(ui.text(f.format(new Date(s.start)) + " – " + f.format(new Date(s.end)), 15, Ui.INK, true), new LinearLayout.LayoutParams(0, -2, 1));
            one.addView(ui.text(Gp.span(s.end - s.start), 15, Ui.INK, true));
            r.addView(one);
            r.addView(ui.text(s.server + (s.user.isEmpty() ? "" : "  ·  " + s.user), 13, Ui.MUTED, false), ui.lp(-1, -2, 0, 3, 0, 0));
            r.addView(ui.text("Received " + Formatter.formatShortFileSize(this, s.rx) + ", sent " + Formatter.formatShortFileSize(this, s.tx), 13, Ui.MUTED, false), ui.lp(-1, -2, 0, 2, 0, 0));
            if (!s.how.isEmpty()) r.addView(ui.text(s.how, 13, s.lost ? Ui.WINE : Ui.MUTED, false), ui.lp(-1, -2, 0, 2, 0, 0));
            card.addView(r, ui.lp(-1, -2, 0, 9, 0, 9));
        }
        col.addView(ui.link("Clear history", v -> ui.dialog("Clear the history?", "All past connections are deleted from this list.", null, "Clear", Ui.BERRY, () -> { History.clear(this); history(); })));
    }

    // ---- Settings ----

    private static final int[] MINUTES = {0, 30, 120, 480};
    private static String limit(int m) { return m == 0 ? "Until it works, or you disconnect" : "For " + (m < 60 ? m + " minutes" : m / 60 + " hours"); }

    private void settings() {
        LinearLayout col = fresh(3, "Settings");
        LinearLayout a = section(col, "Staying connected");
        a.addView(ui.toggle("Reconnect automatically", "After a lost network, a change of Wi-Fi or a long sleep.", config.retry, on -> { config.retry = on; config.save(); settings(); }));
        if (config.retry) a.addView(ui.line("Keep trying", ui.text(limit(config.minutes), 14, Ui.MUTED, false), v -> choose()));
        boolean free = getSystemService(PowerManager.class).isIgnoringBatteryOptimizations(getPackageName());
        a.addView(ui.line("Battery saver", ui.text(free ? "Leaves this app alone, as it should." : "May stop the VPN while the phone sleeps. Open the list, find VPN Connect and choose \"Not optimised\" or \"Unrestricted\".", 14, Ui.MUTED, false), v -> start(new Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS))));

        LinearLayout n = section(col, "Notifications");
        n.addView(ui.toggle("Tell me about problems", "When the VPN stays interrupted for half a minute, or ends by itself.", config.notify, on -> { config.notify = on; config.save(); }));
        n.addView(ui.line("Sound and style", ui.text("In Android's settings", 14, Ui.MUTED, false), v -> start(new Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, getPackageName()))));

        LinearLayout q = section(col, "Quick access");
        TextView how = ui.text(Build.VERSION.SDK_INT >= 33 ? "Connect and disconnect without opening the app." : "Swipe down twice, tap the pencil and drag VPN Connect to the tiles.", 14, Ui.MUTED, false);
        q.addView(ui.line("Add a Quick Settings tile", how, v -> {
            if (Build.VERSION.SDK_INT >= 33) getSystemService(StatusBarManager.class).requestAddTileService(new ComponentName(this, Tile.class), "VPN Connect", Icon.createWithResource(this, R.drawable.ic_link), getMainExecutor(), r -> {
                if (r == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED) how.setText("The tile is already there.");
                if (r == StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED) how.setText("Added. Swipe down twice to see it.");
            });
        }));

        LinearLayout u = section(col, "About");
        updateLine = ui.text(updateText(), 14, Ui.MUTED, false);
        u.addView(ui.line("Version " + Update.version(this), updateLine, v -> { if (Update.waiting(this).isEmpty()) Update.check(this, true); else browse(config.newUrl); }));
        u.addView(ui.toggle("Look for updates", "Asks GitHub every few hours while you use the app. Nothing is downloaded by itself.", config.updates, on -> { config.updates = on; config.save(); }));
        u.addView(ui.line("Source code and licences", ui.text("Free software, on GitHub", 14, Ui.MUTED, false), v -> browse("https://github.com/mattiafelice-palermo/vpn-connect/tree/main/android")));
    }
    private String updateText() { String v = Update.waiting(this); return !v.isEmpty() ? "Version " + v + " is available. Tap to download it." : Update.status.isEmpty() ? "Tap to look for a newer version." : Update.status; }
    private void choose() {
        LinearLayout l = ui.column();
        Dialog[] d = new Dialog[1];
        for (int m : MINUTES) {
            TextView t = ui.link((m == config.minutes ? "✓  " : "") + limit(m), v -> { config.minutes = m; config.save(); d[0].dismiss(); settings(); });
            t.setGravity(Gravity.CENTER_VERTICAL);
            l.addView(t, ui.lp(-1, -2, 0, 0, 0, 0));
        }
        d[0] = ui.dialog("Keep trying", "Time without any network does not count.", l, null, 0, null);
    }
    private LinearLayout section(LinearLayout col, String name) {
        col.addView(ui.text(name, 14, Ui.DEEP, true), ui.lp(-1, -2, 6, 0, 0, 6));
        LinearLayout c = ui.card();
        c.setPadding(ui.dp(18), ui.dp(4), ui.dp(14), ui.dp(4));
        col.addView(c, ui.lp(-1, -2, 0, 0, 0, 16));
        return c;
    }
    private void browse(String url) { start(new Intent(Intent.ACTION_VIEW, Uri.parse(url))); }
    private void start(Intent i) { try { startActivity(i); } catch (android.content.ActivityNotFoundException e) { Toast.makeText(this, "This phone has no app for that.", Toast.LENGTH_SHORT).show(); } }

    private static void put(TextView v, String s) { if (!s.contentEquals(v.getText())) v.setText(s); }
    private static LayoutTransition smooth() { LayoutTransition t = new LayoutTransition(); t.enableTransitionType(LayoutTransition.CHANGING); t.setDuration(220); return t; }

    /** For "adb shell dumpsys activity": what is on screen, so the tests can read it while the numbers keep changing. */
    @Override public void dump(String prefix, java.io.FileDescriptor fd, java.io.PrintWriter w, String[] args) {
        super.dump(prefix, fd, w, args);
        w.println("SCREEN|" + State.phase + "|" + (State.ask != null || !hasWindowFocus()));
        views(getWindow().getDecorView(), w);
    }
    private static void views(View v, java.io.PrintWriter w) {
        if (v.getVisibility() != View.VISIBLE) return;
        int[] at = new int[2];
        v.getLocationOnScreen(at);
        String say = v instanceof TextView t ? t.getText().toString() : v instanceof ImageView && v.getContentDescription() != null ? v.getContentDescription().toString() : null;
        if (say != null) w.println("VIEW|" + (at[0] + v.getWidth() / 2) + "|" + (at[1] + v.getHeight() / 2) + "|" + v.getClass().getSimpleName() + "|" + say.replace("\n", "\\n"));
        if (v instanceof ViewGroup g) for (int i = 0; i < g.getChildCount(); i++) views(g.getChildAt(i), w);
    }
}
