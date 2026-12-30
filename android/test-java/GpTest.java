package io.github.mattiafelicepalermo.vpnconnect;

import static org.junit.Assert.*;
import java.util.Base64;
import java.util.List;
import org.junit.Test;

public class GpTest {
    static final String CB = "<html><!-- <saml-auth-status>1</saml-auth-status><prelogin-cookie>abc+/=</prelogin-cookie><saml-username>me@example.com</saml-username><saml-slo>no</saml-slo> --></html>";
    static String enc(String s) { return Base64.getEncoder().encodeToString(s.getBytes()); }
    static String pre(String m, String r) { return "<?xml version=\"1.0\"?><prelogin-response><status>Success</status><saml-auth-method>" + m + "</saml-auth-method><saml-request>" + enc(r) + "</saml-request></prelogin-response>"; }
    interface Run { void run() throws Exception; }
    static String refused(Run r) throws Exception { try { r.run(); } catch (Gp.Refused e) { return e.getMessage(); } throw new AssertionError("was accepted"); }

    @Test public void callbacks() throws Exception {
        var want = new Gp.Auth("me@example.com", "abc+/=", false);
        String link = "globalprotectcallback:" + enc(CB);
        assertEquals(want, Gp.callback(link));
        assertEquals(want, Gp.callback(link.replaceAll("=+$", "")));
        assertEquals(want, Gp.callback(link.replace("=", "%3D")));
        assertEquals(want, Gp.callback(CB));
        assertEquals(new Gp.Auth("me@example.com", "abc+/=", true), Gp.callback(CB.replace("prelogin-cookie", "portal-userauthcookie")));
        refused(() -> Gp.callback(CB.replace(">1<", ">0<")));
        refused(() -> Gp.callback("globalprotectcallback:@@@"));
        refused(() -> Gp.callback("globalprotectcallback:cas-as=1&un=x"));
        refused(() -> Gp.callback(CB.replace("abc+/=", "")));
        assertFalse(want.toString().contains("abc"));
    }
    @Test public void prelogin() throws Exception {
        assertEquals("https://login.example.com/saml2?x=1&y=2", Gp.prelogin(pre("REDIRECT", "https://login.example.com/saml2?x=1&y=2")).url());
        assertEquals("<form></form>", Gp.prelogin(pre("POST", "<form></form>")).html());
        refused(() -> Gp.prelogin(pre("REDIRECT", "http://plain.example.com")));
        refused(() -> Gp.prelogin("<html>404</html>"));
        assertTrue(refused(() -> Gp.prelogin("<prelogin-response><status>Error</status><msg>GlobalProtect portal does not exist</msg></prelogin-response>")).contains("does not exist"));
    }
    @Test public void portal() throws Exception {
        String x = "<policy><portal-userauthcookie>empty</portal-userauthcookie><gateways><external><list><entry name=\"vpn.example.com\"><priority-rule><entry name=\"Any\"/></priority-rule></entry></list></external></gateways></policy>";
        assertEquals(new Gp.Portal(List.of("vpn.example.com"), null), Gp.portal(x));
        assertEquals("tok", Gp.portal(x.replace(">empty<", ">tok<")).cookie());
        refused(() -> Gp.portal("<policy/>"));
    }
    @Test public void hosts() {
        assertEquals("vpn.example.com", Gp.host(" https://VPN.example.com/global-protect?x "));
        assertEquals("vpn.example.com:8443", Gp.host("vpn.example.com:8443"));
        for (String s : new String[] {"", "http://a.com", "a b", "me@host", "-x", "x;y"}) assertEquals(s, "", Gp.host(s));
    }
    @Test public void redaction() {
        assertEquals("sent [redacted] now", Gp.redact("sent s3cret now", "s3cret"));
        assertEquals("[line with sign-in data removed]", Gp.redact("GET /x?authcookie=123"));
        assertEquals("a [redacted]", Gp.redact("a " + "x1".repeat(25)));
        assertEquals("Connected to 1.2.3.4:443", Gp.redact("Connected to 1.2.3.4:443", "", null));
    }
    static String net(String s) throws Exception { var n = Gp.net(s); return n == null ? null : java.net.InetAddress.getByAddress(n.addr()).getHostAddress() + "/" + n.bits(); }
    @Test public void networks() throws Exception {
        assertEquals("10.0.0.0/8", net("10.0.0.0/255.0.0.0"));
        assertEquals("10.1.2.0/23", net("10.1.3.4/23"));
        assertEquals("1.2.3.4/32", net("1.2.3.4"));
        assertEquals("0.0.0.0/0", net("0.0.0.0/0"));
        assertEquals("fd00:0:0:0:0:0:0:0/8", net("fd12::1/8"));
        for (String s : new String[] {"vpn.example.com/8", "10.0.0.0/33", "300.1.1.1/8", "", "x"}) assertNull(s, net(s));
    }
    @Test public void logos() {
        String page = "x $Config={\"a\":1,\"staticTenantBranding\":[{\"Locale\":0,\"BannerLogo\":\"%s\"}]};";
        assertEquals("https://aadcdn.msauthimages.net/x/bannerlogo?ts=1&y=2", Gp.branding(String.format(page, "https:\\/\\/aadcdn.msauthimages.net\\/x\\/bannerlogo?ts=1\\u0026y=2")));
        for (String u : new String[] {"https://evil.example.com/x", "http://aadcdn.msauthimages.net/x", "https://evil.com/.msauthimages.net/", "https://evil.com@x.msauthimages.net/x"}) assertNull(u, Gp.branding(String.format(page, u)));
        assertNull(Gp.branding("<html></html>"));
    }
    @Test public void versions() {
        assertTrue(Gp.newer("0.10.0", "0.9.9") && Gp.newer("1.0.0", "0.9.9") && Gp.newer("0.2.1", "0.2.0"));
        assertFalse(Gp.newer("0.2.0", "0.2.0") || Gp.newer("0.1.9", "0.2.0") || Gp.newer("", "0.2.0") || Gp.newer("1.0", "0.2.0") || Gp.newer("x", "0.2.0"));
    }
    @Test public void spans() { assertEquals("5 s|1 min|1 h 37 min|50 h 0 min", String.join("|", Gp.span(5000), Gp.span(60000), Gp.span(5820000), Gp.span(180000000))); }
    @Test public void forms() { assertEquals("a=x%20y%26z&b=%C3%BC", Gp.form("a", "x y&z", "b", "ü")); }
}
