// Runs before the official vpnc-script-win.js, which puts values sent by the server into Windows commands.
// Only plain addresses and numbers get through, so a hostile server cannot add commands of its own.
var shell = WScript.CreateObject("WScript.Shell");
var files = WScript.CreateObject("Scripting.FileSystemObject");
var here = files.GetParentFolderName(WScript.ScriptFullName);
// Windows gives services a temporary folder of its own choice, whatever TEMP says. The app reads this one.
var logs = shell.Environment("Process")("VPN_CONNECT_RUN") || String(files.GetSpecialFolder(2));
for (var e = new Enumerator(shell.Environment("Process")); !e.atEnd(); e.moveNext()) {
    var item = String(e.item()), cut = item.indexOf("=", 1);
    var name = item.substring(0, cut).toUpperCase(), value = item.substring(cut + 1);
    if (!/^(INTERNAL_IP|CISCO_SPLIT|CISCO_IPV6|VPNGATEWAY|TUNIDX)/.test(name)) continue;
    if (/^[0-9a-fA-F.:\/ ]*$/.test(value)) continue;
    var out = files.OpenTextFile(logs + "\\vpnc.log", 8, true);
    out.WriteLine("Refused an unexpected value from the server for " + name);
    out.Close();
    WScript.Quit(1);
}
function note(text) {
    var out = files.OpenTextFile(logs + "\\vpnc.log", 8, true);
    out.WriteLine(text);
    out.Close();
}
var reason = shell.Environment("Process")("reason");
// The official script leaves the route to the VPN server on the old router. After a change of network that
// router is gone, so the route is renewed through the present one before openconnect tries again.
if (reason == "attempt-reconnect") {
    var server = shell.Environment("Process")("VPNGATEWAY"), own = shell.Environment("Process")("INTERNAL_IP4_ADDRESS");
    if (/^[0-9.]+$/.test(server)) {
        var ask = shell.Exec("route.exe print -4 0.0.0.0");
        ask.StdIn.Close();
        var rows = ask.StdOut.ReadAll().split("\n"), best = null, router = "";
        for (var i = 0; i < rows.length; i++) {
            var m = rows[i].match(/^\s*0\.0\.0\.0\s+0\.0\.0\.0\s+([0-9.]+)\s+[0-9.]+\s+([0-9]+)\s*$/);
            if (m && m[1] != own && (best === null || Number(m[2]) < best)) { best = Number(m[2]); router = m[1]; }
        }
        if (router) {
            var steps = ["route.exe delete " + server + " mask 255.255.255.255", "route.exe add " + server + " mask 255.255.255.255 " + router];
            for (var k = 0; k < steps.length; k++) { var x = shell.Exec(steps[k]); x.StdIn.Close(); x.StdOut.ReadAll(); }
            note("Route to the VPN server renewed through " + router);
        } else note("No network yet");
    }
}
if (reason == "reconnect") note("Connection restored");
eval(files.OpenTextFile(here + "\\vpnc-script-win.js", 1).ReadAll().replace("fs.GetSpecialFolder(2)", "logs"));
