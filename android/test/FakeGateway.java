import com.sun.net.httpserver.*;
import java.io.*;
import java.net.*;
import java.nio.ByteBuffer;
import java.nio.file.*;
import java.security.*;
import java.util.*;
import javax.crypto.*;
import javax.crypto.spec.*;
import javax.net.ssl.*;

/**
 * A pretend GlobalProtect gateway for the emulator, on this PC only. Sign-in page, login, configuration, and a tunnel that
 * answers pings over HTTPS or ESP.   java FakeGateway.java <keystore> <port> [portal] [redirect] [noesp] [reject] [empty]
 * It prints what it sees; Commands on its input: "drop" cuts the tunnel connections, "expire" also ends the
 * gateway's sessions, "forget" makes the sign-in page ask again.
 */
public class FakeGateway {
    static final String IP = "10.77.0.5", GW = "10.0.2.2";
    static final byte[] KEY_C = hex("00112233445566778899aabbccddeef1"), KEY_S = hex("00112233445566778899aabbccddeef2");
    static final byte[] MAC_C = hex("a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b1"), MAC_S = hex("a0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b2");
    static Set<String> opt; static int port; static final String PASS = UUID.randomUUID().toString().replace("-", "") + "+/=";
    static final Set<Socket> tunnels = Collections.synchronizedSet(new HashSet<>());
    static volatile int era, session; // saved sign-ins and tunnel sessions of an earlier number are no longer valid
    static volatile boolean offered; // in portal mode, the gateway answers once the portal has named it

    static byte[] hex(String s) { return HexFormat.of().parseHex(s); }
    static void say(String s) { System.out.println(s); System.out.flush(); }

    public static void main(String[] a) throws Exception {
        port = Integer.parseInt(a[1]);
        opt = new HashSet<>(Arrays.asList(a).subList(2, a.length));
        KeyStore ks = KeyStore.getInstance("PKCS12");
        ks.load(Files.newInputStream(Path.of(a[0])), "test12".toCharArray());
        KeyManagerFactory kf = KeyManagerFactory.getInstance("SunX509");
        kf.init(ks, "test12".toCharArray());
        SSLContext sc = SSLContext.getInstance("TLS");
        sc.init(kf.getKeyManagers(), null, null);
        ServerSocket ss = sc.getServerSocketFactory().createServerSocket(port, 50, InetAddress.getLoopbackAddress());
        new Thread(FakeGateway::esp).start();
        new Thread(() -> {
            try (var in = new BufferedReader(new InputStreamReader(System.in))) {
                for (String l; (l = in.readLine()) != null; ) {
                    if (l.equals("forget")) era++;
                    if (l.equals("expire")) session++;
                    if (!l.equals("forget")) { say("dropping"); for (Socket s : List.copyOf(tunnels)) s.close(); }
                    say("did " + l);
                }
            } catch (IOException e) { }
        }).start();
        say("ready");
        while (true) { Socket s = ss.accept(); new Thread(() -> { try { serve(s); } catch (Exception e) { say("! " + e); } finally { try { s.close(); } catch (IOException e) { } } }).start(); }
    }

    static String line(InputStream in) throws IOException {
        var o = new ByteArrayOutputStream();
        for (int c; (c = in.read()) >= 0 && c != '\n'; ) if (c != '\r') o.write(c);
        return o.toString();
    }
    static Map<String, String> form(String s) {
        Map<String, String> m = new LinkedHashMap<>();
        for (String p : s.split("&")) { int i = p.indexOf('='); if (i > 0) m.put(p.substring(0, i), URLDecoder.decode(p.substring(i + 1), java.nio.charset.StandardCharsets.UTF_8)); }
        return m;
    }

    static void serve(Socket s) throws Exception {
        var in = new BufferedInputStream(s.getInputStream());
        var out = s.getOutputStream();
        while (true) {
            String req = line(in);
            if (req.isEmpty()) return;
            int len = 0;
            String ua = "", cookie = "";
            for (String h; !(h = line(in)).isEmpty(); ) { String l = h.toLowerCase(); if (l.startsWith("content-length:")) len = Integer.parseInt(h.substring(15).trim()); if (l.startsWith("user-agent:")) ua = h.substring(11).trim(); if (l.startsWith("cookie:")) cookie = h.substring(7).trim(); }
            String body = new String(in.readNBytes(len));
            String target = req.split(" ")[1], path = target.replaceFirst("\\?.*", "");
            var f = form(body);
            say(req.split(" ")[0] + " " + path + (f.containsKey("clientos") ? " clientos=" + f.get("clientos") : "") + (path.contains("prelogin") ? " ua=" + ua : ""));
            if (path.equals("/ssl-tunnel-connect.sslvpn")) {
                if (!target.contains(secret())) { say("  session is over"); out.write("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n".getBytes()); out.flush(); return; }
                out.write("START_TUNNEL".getBytes()); out.flush(); tunnel(s, in, out); return; }
            String type = "application/xml", head = "";
            int code = 200;
            String r;
            boolean portal = opt.contains("portal");
            switch (path) {
                case "/ssl-vpn/prelogin.esp", "/global-protect/prelogin.esp" -> {
                    if (portal && path.startsWith("/ssl") && !offered) r = "<prelogin-response><status>Error</status><msg>GlobalProtect gateway does not exist</msg></prelogin-response>";
                    else r = "<?xml version=\"1.0\"?><prelogin-response><status>Success</status><saml-auth-method>REDIRECT</saml-auth-method><saml-request>"
                        + Base64.getEncoder().encodeToString(("https://" + GW + ":" + port + "/idp/login?SAMLRequest=x").getBytes()) + "</saml-request></prelogin-response>";
                }
                case "/idp/login" -> { type = "text/html";
                    var saved = java.util.regex.Pattern.compile("idp=(\\d+)\\.([^;]+)").matcher(cookie);
                    if (saved.find() && Integer.parseInt(saved.group(1)) == era) {
                        say("  saved sign-in of " + saved.group(2));
                        r = "<html><body>Signing you in<form method=post action='/SAML20/SP/ACS'><input type=hidden name=user value='" + saved.group(2) + "'></form><script>setTimeout(function(){document.forms[0].submit()},400)</script>";
                    } else r = "<!doctype html><meta name=viewport content='width=device-width'><title>Sign in</title><body style='font:18px sans-serif;padding:28px'><h2>Test Organisation</h2><p>This page stands in for the real sign-in.</p>"
                    + "<form method=post action='/SAML20/SP/ACS'><input type=hidden name=SAMLResponse value=ok><input name=user aria-label=user value='sam@example.org' style='font-size:18px;padding:12px;width:90%'><p><button id=go style='font-size:18px;padding:12px 28px'>Sign in</button></form>"; }
                case "/SAML20/SP/ACS" -> {
                    type = "text/html";
                    String user = f.getOrDefault("user", "sam@example.org");
                    say("  signed in as " + user);
                    head = "Set-Cookie: idp=" + era + "." + user + "; Path=/; Secure; HttpOnly; Max-Age=86400\r\n";
                    String tags = "<saml-auth-status>1</saml-auth-status><prelogin-cookie>" + PASS + "</prelogin-cookie><saml-username>" + user + "</saml-username><saml-slo>no</saml-slo>";
                    r = "<html><!-- " + tags + " --><body>Login Successful!</body></html>";
                    if (opt.contains("redirect")) { code = 302; head += "Location: globalprotectcallback:" + Base64.getEncoder().encodeToString(r.getBytes()) + "\r\n"; r = ""; }
                }
                case "/global-protect/getconfig.esp" -> {
                    if (!PASS.equals(f.get("prelogin-cookie"))) { code = 512; r = "auth-failed"; }
                    else { offered = true; r = "<policy><portal-userauthcookie>" + PASS + "</portal-userauthcookie><gateways><external><list><entry name=\"" + GW + ":" + port + "\"><priority-rule><entry name=\"Any\"/></priority-rule></entry></list></external></gateways></policy>"; }
                }
                case "/ssl-vpn/login.esp" -> {
                    boolean ok = PASS.equals(f.get("prelogin-cookie")) || PASS.equals(f.get("portal-userauthcookie"));
                    say("  login user=" + f.get("user") + " computer=" + f.get("computer") + " pass=" + (ok ? "right" : "WRONG"));
                    if (!ok || opt.contains("reject")) { code = 512; r = "auth-failed"; }
                    else r = "<?xml version=\"1.0\"?><jnlp><application-desc><argument>(null)</argument><argument>" + secret() + "</argument><argument>pc</argument><argument>GW-N</argument><argument>sam@example.org</argument><argument>SAML</argument><argument>vsys1</argument><argument>(empty_domain)</argument><argument>(null)</argument><argument/><argument/><argument/><argument>tunnel</argument><argument>-1</argument><argument>4100</argument><argument>" + IP + "</argument></application-desc></jnlp>";
                }
                case "/ssl-vpn/getconfig.esp" -> r = "<response status=\"success\"><ip-address>" + IP + "</ip-address><netmask>255.255.255.255</netmask><mtu>0</mtu><gw-address>" + GW + "</gw-address><lifetime>36000</lifetime><timeout>10800</timeout><disconnect-on-idle>10800</disconnect-on-idle>"
                    + "<dns><member>10.77.0.1</member></dns><dns-suffix><member>corp.example.org</member></dns-suffix><access-routes><member>10.77.0.0/16</member><member>172.20.4.1/22</member></access-routes><ssl-tunnel-url>/ssl-tunnel-connect.sslvpn</ssl-tunnel-url>"
                    + (opt.contains("noesp") ? "" : "<ipsec><udp-port>" + (port + 1) + "</udp-port><ipsec-mode>esp-tunnel</ipsec-mode><enc-algo>aes-128-cbc</enc-algo><hmac-algo>sha1</hmac-algo><c2s-spi>0x11111111</c2s-spi><s2c-spi>0x22222222</s2c-spi>"
                    + key("akey-s2c", MAC_S) + key("ekey-s2c", KEY_S) + key("akey-c2s", MAC_C) + key("ekey-c2s", KEY_C) + "</ipsec>") + "</response>";
                case "/ssl-vpn/hipreportcheck.esp" -> r = "<response status=\"success\"><hip-report-needed>no</hip-report-needed></response>";
                case "/ssl-vpn/logout.esp" -> r = "<response status=\"success\"/>";
                default -> { code = 404; r = "not found"; }
            }
            byte[] b = r.getBytes();
            out.write(("HTTP/1.1 " + code + " X\r\nContent-Type: " + type + "\r\n" + head + "Content-Length: " + b.length + "\r\n\r\n").getBytes());
            out.write(b);
            out.flush();
        }
    }
    static String secret() { return String.format("0123456789abcdef0123456789ab%04x", session); }
    static String key(String n, byte[] k) { return "<" + n + "><bits>" + k.length * 8 + "</bits><val>" + HexFormat.of().formatHex(k) + "</val></" + n + ">"; }

    static void tunnel(Socket s, InputStream in, OutputStream out) throws IOException {
        say("  HTTPS tunnel open");
        tunnels.add(s);
        int n = 0;
        try {
            while (true) {
                byte[] h = in.readNBytes(16);
                if (h.length < 16) break;
                int len = ByteBuffer.wrap(h).getShort(6) & 0xffff;
                byte[] p = in.readNBytes(len);
                if (len == 0) { out.write(h); out.flush(); continue; } // keep-alive
                byte[] r = pong(p);
                if (r != null) { if (n++ == 0) say("  ping answered over HTTPS"); byte[] w = Arrays.copyOf(h, 16 + r.length); System.arraycopy(r, 0, w, 16, r.length); out.write(w); out.flush(); }
            }
        } finally { tunnels.remove(s); say("  HTTPS tunnel closed"); }
    }

    /** Turns a ping into its answer; anything else is dropped. */
    static byte[] pong(byte[] p) {
        if (p.length < 28 || (p[0] >> 4) != 4 || p[9] != 1 || p[20] != 8) return null;
        byte[] r = p.clone();
        System.arraycopy(p, 12, r, 16, 4);
        System.arraycopy(p, 16, r, 12, 4);
        r[20] = 0; r[22] = r[23] = 0;
        int len = (p[2] & 255) << 8 | p[3] & 255, sum = 0;
        for (int i = 20; i < len; i++) sum += (r[i] & 255) << ((i & 1) == 0 ? 8 : 0);
        sum = (sum >> 16) + (sum & 0xffff); sum += sum >> 16;
        r[22] = (byte) (~sum >> 8); r[23] = (byte) ~sum;
        return r;
    }

    static void esp() {
        try (var u = new DatagramSocket(port + 1, InetAddress.getLoopbackAddress())) {
            int seq = 1, seen = 0, magic = 0;
            byte[] buf = new byte[4096];
            while (true) {
                var d = new DatagramPacket(buf, buf.length);
                u.receive(d);
                byte[] p = Arrays.copyOf(buf, d.getLength());
                Mac m = Mac.getInstance("HmacSHA1");
                m.init(new SecretKeySpec(MAC_C, "HmacSHA1"));
                m.update(p, 0, p.length - 12);
                if (!Arrays.equals(Arrays.copyOf(m.doFinal(), 12), Arrays.copyOfRange(p, p.length - 12, p.length))) { say("  ESP packet with a wrong seal"); continue; }
                Cipher c = Cipher.getInstance("AES/CBC/NoPadding");
                c.init(Cipher.DECRYPT_MODE, new SecretKeySpec(KEY_C, "AES"), new IvParameterSpec(p, 8, 16));
                byte[] x = c.doFinal(p, 24, p.length - 36);
                byte[] r = pong(Arrays.copyOf(x, x.length - 2 - (x[x.length - 2] & 255)));
                if (r == null) continue;
                boolean probe = new String(r).contains("monitor");
                if (probe ? magic++ == 0 : seen++ == 0) say(probe ? "  ESP probe answered" : "  ping answered over ESP");
                int pad = (16 - (r.length + 2) % 16) % 16;
                byte[] t = Arrays.copyOf(r, r.length + pad + 2);
                for (int i = 0; i < pad; i++) t[r.length + i] = (byte) (i + 1);
                t[t.length - 2] = (byte) pad; t[t.length - 1] = 4;
                byte[] iv = new byte[16];
                new SecureRandom().nextBytes(iv);
                c.init(Cipher.ENCRYPT_MODE, new SecretKeySpec(KEY_S, "AES"), new IvParameterSpec(iv));
                byte[] e = c.doFinal(t), o = ByteBuffer.allocate(24 + e.length + 12).putInt(0x22222222).putInt(seq++).put(iv).put(e).array();
                m.init(new SecretKeySpec(MAC_S, "HmacSHA1"));
                m.update(o, 0, 24 + e.length);
                System.arraycopy(m.doFinal(), 0, o, 24 + e.length, 12);
                u.send(new DatagramPacket(o, o.length, d.getSocketAddress()));
            }
        } catch (Exception e) { say("! ESP " + e); }
    }
}
