// Runs before the official vpnc-script-win.js, which puts values sent by the server into Windows commands.
// Only plain addresses and numbers get through, so a hostile server cannot add commands of its own.
var shell = WScript.CreateObject("WScript.Shell");
var files = WScript.CreateObject("Scripting.FileSystemObject");
var here = files.GetParentFolderName(WScript.ScriptFullName);
for (var e = new Enumerator(shell.Environment("Process")); !e.atEnd(); e.moveNext()) {
    var item = String(e.item()), cut = item.indexOf("=", 1);
    var name = item.substring(0, cut).toUpperCase(), value = item.substring(cut + 1);
    if (!/^(INTERNAL_IP|CISCO_SPLIT|CISCO_IPV6|VPNGATEWAY|TUNIDX)/.test(name)) continue;
    if (/^[0-9a-fA-F.:\/ ]*$/.test(value)) continue;
    var out = files.OpenTextFile(files.GetSpecialFolder(2) + "\\vpnc.log", 8, true);
    out.WriteLine("Refused an unexpected value from the server for " + name);
    out.Close();
    WScript.Quit(1);
}
eval(files.OpenTextFile(here + "\\vpnc-script-win.js", 1).ReadAll());
