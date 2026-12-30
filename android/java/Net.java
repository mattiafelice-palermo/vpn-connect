package io.github.mattiafelicepalermo.vpnconnect;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.URL;
import java.net.UnknownHostException;
import java.nio.charset.StandardCharsets;
import javax.net.ssl.HttpsURLConnection;
import javax.net.ssl.SSLException;

/** Small requests outside the tunnel. HTTPS only, with Android's own certificate checks. */
final class Net {
    private Net() {}
    record Answer(int status, byte[] body) { String text() { return new String(body, StandardCharsets.UTF_8); } }

    static Answer request(String url, String form, String agent, boolean follow) throws IOException {
        HttpsURLConnection c = (HttpsURLConnection) new URL(url).openConnection();
        try {
            c.setConnectTimeout(12000);
            c.setReadTimeout(15000);
            c.setInstanceFollowRedirects(follow);
            c.setRequestProperty("User-Agent", agent);
            if (form != null) {
                c.setRequestProperty("Content-Type", "application/x-www-form-urlencoded");
                c.setDoOutput(true);
                c.getOutputStream().write(form.getBytes(StandardCharsets.UTF_8));
            }
            int status = c.getResponseCode();
            InputStream in = status < 400 ? c.getInputStream() : c.getErrorStream();
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] b = new byte[8192];
            for (int n; in != null && (n = in.read(b)) > 0; ) { out.write(b, 0, n); if (out.size() > 8 << 20) throw new IOException("The server sent too much data."); }
            return new Answer(status, out.toByteArray());
        } finally { c.disconnect(); }
    }
    private static String post(String url, String form) throws IOException {
        Answer a = request(url, form, "PAN GlobalProtect", false);
        State.log("POST " + url.substring(url.indexOf('/', 8)) + ": " + a.status());
        return a.text();
    }

    static String explain(IOException e) {
        State.log("Error: " + e.getClass().getSimpleName() + ": " + e.getMessage());
        if (e instanceof UnknownHostException) return "The server name could not be found. Check the address and your internet connection.";
        if (e instanceof SSLException) return "A secure connection to the server was not possible. Its certificate may not be trusted by this phone.";
        return "The server could not be reached.";
    }

    static Gp.Start prelogin(String host, boolean portal) throws IOException, Gp.Refused {
        return Gp.prelogin(post("https://" + host + (portal ? "/global-protect" : "/ssl-vpn") + "/prelogin.esp",
            Gp.form("tmp", "tmp", "clientVer", "4100", "clientos", "Android", "os-version", "android", "ipv6-support", "yes", "default-browser", "1", "cas-support", "yes")));
    }
    static Gp.Portal portal(String host, Gp.Auth a) throws IOException, Gp.Refused {
        return Gp.portal(post("https://" + host + "/global-protect/getconfig.esp",
            Gp.form("jnlpReady", "jnlpReady", "ok", "Login", "direct", "yes", "clientVer", "4100", "prot", "https:", "internal", "no", "ipv6-support", "yes",
                "clientos", "Android", "os-version", "android", "server", host, "computer", TunnelService.deviceName(), "user", a.user(), "passwd", "",
                a.portalCookie() ? "portal-userauthcookie" : "prelogin-cookie", a.cookie())));
    }
}
