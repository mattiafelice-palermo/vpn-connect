package io.github.mattiafelicepalermo.vpnconnect;

import android.annotation.SuppressLint;
import android.content.Context;
import android.graphics.Bitmap;
import android.net.Uri;
import android.net.http.SslError;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Message;
import android.os.Messenger;
import android.os.Process;
import android.os.RemoteException;
import android.webkit.CookieManager;
import android.webkit.RenderProcessGoneDetail;
import android.webkit.SslErrorHandler;
import android.webkit.WebResourceError;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import org.json.JSONException;
import org.json.JSONTokener;

/**
 * The sign-in page. It lives in a process of its own that ends right after: that gives its memory back, and it is the only
 * way to give every account separate cookies.
 */
final class WebSignIn {
    /** Answers to the main process. */
    static final int DONE = 1, NEEDS_YOU = 2, FAILED = 3, CANCELLED = 4, LOG = 5, RESTART = 6;
    /** Finds the finished sign-in in a page of the VPN server: a link, or tags hidden in a comment. */
    private static final String FIND = "(function(){var s=new XMLSerializer().serializeToString(document);"
        + "var m=s.match(/globalprotectcallback:[A-Za-z0-9+\\/=%_-]{20,}/);if(m)return m[0];"
        + "m=s.match(/<saml-auth-status>[^]*<\\/(saml-username|prelogin-cookie|portal-userauthcookie)>/);return m?m[0]:''})()";
    /** Whether the page shows something to fill in or choose. */
    private static final String ASKS = "[].some.call(document.querySelectorAll('input:not([type=hidden]),button,[role=button]'),function(e){var r=e.getBoundingClientRect();return r.width>1&&r.height>1})";

    interface Watcher { default void host(String h) {} default void progress(int p) {} void over(); }

    private static int account;
    private static int users;

    final WebView web;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final Messenger to;
    private final int id;
    private final String host;
    private final boolean silent;
    private final Watcher watcher;
    private int page;
    private boolean over;

    static String suffix(int account) { return "acc" + account; }

    /** One process can serve one account only. False: this one has to end first. */
    static boolean claim(int wanted) {
        if (account == 0) { WebView.setDataDirectorySuffix(suffix(wanted)); account = wanted; }
        if (account == wanted) users++;
        return account == wanted;
    }
    /** Ends the process once nothing uses it, after its cookies are written. */
    static void release() {
        if (--users > 0) return;
        CookieManager.getInstance().flush();
        new Handler(Looper.getMainLooper()).postDelayed(() -> { if (users <= 0) Process.killProcess(Process.myPid()); }, 250);
    }
    static void tell(Messenger to, int id, int what, String text) {
        Message m = Message.obtain(null, what, id, 0);
        m.setData(new Bundle());
        m.getData().putString("text", text);
        try { to.send(m); } catch (RemoteException ignored) {}
    }

    @SuppressLint("SetJavaScriptEnabled")
    WebSignIn(Context c, Bundle b, Watcher watcher) {
        this.watcher = watcher;
        to = b.getParcelable("to");
        id = b.getInt("id");
        silent = b.getBoolean("silent");
        String full = b.getString("host");
        host = full.replaceFirst(":.*", "");
        web = new WebView(c);
        WebSettings s = web.getSettings();
        s.setJavaScriptEnabled(true);
        s.setDomStorageEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(false);
        s.setMixedContentMode(WebSettings.MIXED_CONTENT_NEVER_ALLOW);
        web.setWebChromeClient(new android.webkit.WebChromeClient() { @Override public void onProgressChanged(WebView v, int p) { watcher.progress(p); } });
        web.setWebViewClient(new Client());
        String url = b.getString("url");
        if (url != null) web.loadUrl(url); else web.loadDataWithBaseURL("https://" + full + "/", b.getString("html"), "text/html", "utf-8", null);
        if (silent) main.postDelayed(() -> end(NEEDS_YOU, ""), 30_000);
    }

    void end(int what, String text) {
        if (over) return;
        over = true;
        CookieManager.getInstance().flush();
        tell(to, id, what, text);
        watcher.over();
    }
    void close() { over = true; main.removeCallbacksAndMessages(null); web.stopLoading(); web.destroy(); }
    private void log(String s) { tell(to, id, LOG, s); }

    private final class Client extends WebViewClient {
        private boolean take(String u) {
            if (Gp.isCallback(u)) { main.post(() -> end(DONE, u)); return true; }
            if (u.startsWith("https://") || u.startsWith("about:") || u.startsWith("data:") || u.startsWith("blob:")) return false;
            log("Blocked a link to another app: " + Uri.parse(u).getScheme()); // nothing may open outside this app
            return true;
        }
        @Override public boolean shouldOverrideUrlLoading(WebView v, WebResourceRequest r) { return take(r.getUrl().toString()); }
        @Override public void onPageStarted(WebView v, String u, Bitmap i) {
            page++;
            String at = Uri.parse(u).getHost();
            if (at != null && !at.isEmpty()) watcher.host(at);
        }
        @Override public void onPageFinished(WebView v, String u) {
            if (over) return;
            int p = page;
            if (host.equalsIgnoreCase(Uri.parse(u).getHost())) v.evaluateJavascript(FIND, r -> {
                try { Object o = new JSONTokener(r).nextValue(); if (o instanceof String t && !t.isEmpty()) end(DONE, t); } catch (JSONException ignored) {}
            });
            if (!silent) return;
            // Saved sign-ins pass through a few pages by themselves. One that stays and asks something needs a person.
            main.postDelayed(() -> { if (!over && p == page) v.evaluateJavascript(ASKS, r -> { if (p == page && "true".equals(r)) end(NEEDS_YOU, ""); }); }, 2500);
            main.postDelayed(() -> { if (p == page) end(NEEDS_YOU, ""); }, 9000);
        }
        @Override public void onReceivedError(WebView v, WebResourceRequest r, WebResourceError e) {
            if (!r.isForMainFrame()) return;
            String u = r.getUrl().toString();
            // Some versions of the page component report the finished sign-in this way
            if (Gp.isCallback(u)) { take(u); return; }
            log("Sign-in page: " + r.getUrl().getHost() + ": " + e.getDescription());
            if (silent) end(FAILED, "The sign-in page could not be loaded.");
        }
        @Override public void onReceivedSslError(WebView v, SslErrorHandler h, SslError e) { h.cancel(); log("Sign-in page: the certificate of " + Uri.parse(e.getUrl()).getHost() + " is not trusted"); }
        @Override public boolean onRenderProcessGone(WebView v, RenderProcessGoneDetail d) { end(FAILED, "The sign-in page stopped working. Try again."); return true; }
    }
}
