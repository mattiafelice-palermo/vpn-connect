package io.github.mattiafelicepalermo.vpnconnect;

import java.net.URLEncoder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.List;
import java.util.Locale;
import java.util.regex.Pattern;

/** GlobalProtect prelogin, portal and single sign-on answers. No Android and no network here, so it can all be tested. */
final class Gp {
    private Gp() {}

    /** A message meant for the user. */
    static final class Refused extends Exception { Refused(String m) { super(m); } }

    /** Where the sign-in starts: an address, or a page that posts itself. */
    record Start(String url, String html) {}
    record Auth(String user, String cookie, boolean portalCookie) {
        @Override public String toString() { return "Auth[hidden]"; }
    }
    record Portal(List<String> gateways, String cookie) {
        @Override public String toString() { return "Portal" + gateways; }
    }

    static String tag(String xml, String name) {
        String open = "<" + name + ">";
        int i = xml.indexOf(open);
        if (i < 0) return "";
        int j = xml.indexOf("</" + name + ">", i += open.length());
        return j < 0 ? "" : unescape(xml.substring(i, j).trim());
    }

    static String unescape(String s) {
        return s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&");
    }

    static String b64(String s) {
        String c = s.replaceAll("\\s", "").replace('-', '+').replace('_', '/').replaceAll("=+$", "");
        try { return new String(Base64.getDecoder().decode(c), StandardCharsets.UTF_8); } catch (IllegalArgumentException e) { return null; }
    }

    static Start prelogin(String xml) throws Refused {
        if (!xml.contains("<prelogin-response")) throw new Refused("The server did not answer like a GlobalProtect gateway.");
        if (!tag(xml, "status").equalsIgnoreCase("success")) {
            String m = tag(xml, "msg");
            throw new Refused(m.isEmpty() ? "The server refused to start a sign-in." : m);
        }
        String method = tag(xml, "saml-auth-method").toUpperCase(Locale.ROOT), raw = b64(tag(xml, "saml-request"));
        if (method.isEmpty()) throw new Refused("This server does not use single sign-on, which is the only sign-in this app supports.");
        if (method.equals("REDIRECT") && raw != null && raw.startsWith("https://")) return new Start(raw, null);
        if (method.equals("POST") && raw != null && !raw.isEmpty()) return new Start(null, raw);
        throw new Refused("The server sent a sign-in request this app could not read.");
    }

    static boolean isCallback(String u) { return u != null && u.regionMatches(true, 0, "globalprotectcallback:", 0, 22); }

    /** Accepts a whole callback link, or a piece of a page holding the same tags. */
    static Auth callback(String s) throws Refused {
        String body = s.trim(), bad = "The server's answer to the sign-in was incomplete.";
        if (isCallback(body)) {
            String p = percent(body.substring(22));
            if (p.startsWith("cas-as=")) throw new Refused("This server uses Palo Alto's Cloud Authentication Service, which is not supported yet.");
            body = b64(p);
            if (body == null) throw new Refused(bad);
        }
        if (!tag(body, "saml-auth-status").equals("1")) throw new Refused("Your organisation's sign-in did not complete.");
        String user = tag(body, "saml-username"), pre = tag(body, "prelogin-cookie"), portal = tag(body, "portal-userauthcookie");
        if (user.isEmpty()) throw new Refused(bad);
        if (!pre.isEmpty() && !pre.equals("empty")) return new Auth(user, pre, false);
        if (!portal.isEmpty() && !portal.equals("empty")) return new Auth(user, portal, true);
        throw new Refused(bad);
    }

    private static String percent(String s) {
        StringBuilder o = new StringBuilder();
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '%' && i + 2 < s.length()) try { o.append((char) Integer.parseInt(s.substring(i + 1, i + 3), 16)); i += 2; continue; } catch (NumberFormatException ignored) {}
            o.append(c);
        }
        return o.toString();
    }

    static Portal portal(String xml) throws Refused {
        Refused fail = new Refused("The portal accepted the sign-in but sent no gateway list.");
        int i = xml.indexOf("<gateways>"), j = xml.indexOf("</gateways>");
        if (i < 0 || j < i) throw fail;
        String s = xml.substring(i, j);
        int e = s.indexOf("<external>");
        if (e >= 0) s = s.substring(e);
        List<String> g = new ArrayList<>();
        var m = Pattern.compile("<entry name=\"([^\"]*)\"").matcher(s);
        while (m.find()) {
            String h = unescape(m.group(1));
            // Nested entries (priority rules, regions) are not host names
            if (validHost(h) && h.contains(".") && !g.contains(h)) g.add(h);
        }
        if (g.isEmpty()) throw fail;
        String c = tag(xml, "portal-userauthcookie");
        return new Portal(g, c.isEmpty() || c.equals("empty") ? null : c);
    }

    static boolean validHost(String h) { return h.length() <= 253 && h.matches("[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?(:[0-9]{1,5})?"); }

    /** What people type or paste, down to the server name. Empty when it is not one. */
    static String host(String typed) {
        String h = typed.trim().replaceFirst("(?i)^https://", "").replaceFirst("[/?#].*$", "").toLowerCase(Locale.ROOT);
        return validHost(h) ? h : "";
    }

    static String form(String... kv) {
        StringBuilder o = new StringBuilder();
        for (int i = 0; i < kv.length; i += 2) o.append(i > 0 ? "&" : "").append(enc(kv[i])).append('=').append(enc(kv[i + 1]));
        return o.toString();
    }
    private static String enc(String s) {
        try { return URLEncoder.encode(s, "UTF-8").replace("+", "%20"); } catch (java.io.UnsupportedEncodingException e) { throw new AssertionError(e); }
    }

    /** Logo address from Microsoft's sign-in page: only from Microsoft's own image hosts, only over HTTPS. */
    static String branding(String html) {
        int i = html.indexOf("\"staticTenantBranding\":[");
        if (i < 0) return null;
        String part = html.substring(i, Math.min(html.length(), i + 8000));
        for (String k : new String[] {"BannerLogo", "TileLogo"}) {
            var m = Pattern.compile("\"" + k + "\":\"([^\"]+)\"").matcher(part);
            if (!m.find()) continue;
            String u = m.group(1).replace("\\/", "/").replace("\\u0026", "&");
            if (u.matches("https://[a-z0-9.-]+\\.(msauthimages|msftauthimages|msauth|msftauth)\\.net/[^\\s\\\\]*")) return u;
        }
        return null;
    }

    /** Whether version a ("1.2.3") is newer than b. Anything else is not newer. */
    static boolean newer(String a, String b) {
        String form = "\\d{1,6}\\.\\d{1,6}\\.\\d{1,6}";
        if (!a.matches(form)) return false;
        if (!b.matches(form)) return true;
        int[] x = Arrays.stream(a.split("\\.")).mapToInt(Integer::parseInt).toArray(), y = Arrays.stream(b.split("\\.")).mapToInt(Integer::parseInt).toArray();
        for (int i = 0; i < 3; i++) if (x[i] != y[i]) return x[i] > y[i];
        return false;
    }

    static String span(long ms) {
        long s = Math.max(0, ms / 1000);
        return s < 60 ? s + " s" : s < 3600 ? s / 60 + " min" : s / 3600 + " h " + s / 60 % 60 + " min";
    }

    /** Nothing that could be used to sign in may reach the log. */
    static String redact(String line, String... secrets) {
        for (String x : secrets) if (x != null && x.length() >= 4) line = line.replace(x, "[redacted]");
        String low = line.toLowerCase(Locale.ROOT);
        for (String k : new String[] {"key 0x", "authcookie", "prelogin-cookie=", "globalprotectcallback:", "samlrequest=", "samlresponse"})
            if (low.contains(k)) return "[line with sign-in data removed]";
        String[] w = line.split(" ", -1);
        for (int i = 0; i < w.length; i++)
            if (w[i].length() >= 40 && !w[i].startsWith("pin-sha256:") && !w[i].contains("://") && w[i].matches("[A-Za-z0-9+/=_%-]+")) w[i] = "[redacted]";
        return String.join(" ", w);
    }

    /** A network as openconnect gives it ("10.0.0.0/255.0.0.0", "10.0.0.0/8", "fd00::/8"), for Android's route table. Null if unusable. */
    record Net(byte[] addr, int bits) {}
    static Net net(String s) {
        String[] p = s.trim().split("/", 2);
        byte[] a = ip(p[0]);
        if (a == null) return null;
        int bits = a.length * 8;
        if (p.length == 2) {
            byte[] mask = p[1].contains(".") ? ip(p[1]) : null;
            if (mask != null) { bits = 0; for (byte b : mask) bits += Integer.bitCount(b & 255); }
            else try { bits = Integer.parseInt(p[1]); } catch (NumberFormatException e) { return null; }
        }
        if (bits < 0 || bits > a.length * 8) return null;
        // Android refuses a network whose host part is not zero
        for (int i = 0; i < a.length; i++) { int keep = Math.max(0, Math.min(8, bits - i * 8)); a[i] &= (byte) (0xff00 >> keep); }
        return new Net(a, bits);
    }
    /** Numbers only: a name must never cause a lookup here. */
    static byte[] ip(String s) {
        boolean four = s.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}");
        if (four && Arrays.stream(s.split("\\.")).anyMatch(x -> Integer.parseInt(x) > 255)) return null;
        if (!four && !(s.contains(":") && s.matches("[0-9A-Fa-f:.]+"))) return null;
        try { return java.net.InetAddress.getByName(s).getAddress(); } catch (java.net.UnknownHostException e) { return null; }
    }
}
