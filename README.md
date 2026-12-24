# VPN Connect

A small native Windows app for Palo Alto GlobalProtect VPNs that use single sign-on (SAML). It signs you in inside
its own window and runs the official `openconnect` underneath.

## Install

1. Disconnect or quit the official GlobalProtect client. Two VPN clients should not be active at once.
2. Download `VPN-Connect-Setup.exe` from the [latest release](https://github.com/mattiafelice-palermo/vpn-connect/releases/latest),
   run it and approve the Windows prompt. The file is not code-signed, so SmartScreen may
   ask first: "More info", then "Run anyway".
3. Open **VPN Connect** from the Start menu and add your server, the same address the GlobalProtect
   app uses. Then choose **Connect**.

It installs in `C:\Program Files\VPN Connect` and adds one Windows service, which starts only when you connect
and stops by itself about a minute after the connection ends. Remove it from Windows Settings, Apps.

## Update

The app asks GitHub whether this project has a newer release: when it starts, every three hours, and when you open its
window if the last look was over an hour ago. A notice at the top of every page then offers it, and **Settings** shows
it too. Nothing is downloaded until you choose **Update**. The installer must match the SHA-256 checksum GitHub lists for it, and Windows
then asks for permission. The app stays open and shows the progress, then the new version takes its place. Updating
interrupts an active connection, brings it back afterwards and keeps your settings.
These checks can be switched off in **Settings**.

Running a newer `VPN-Connect-Setup.exe` by hand works too. VPN Connect can stay open: setup closes it, opens it
again afterwards and reconnects if the VPN was on. If a file
cannot be replaced, setup puts the old version back and offers to try again.

## Closing

Closing or minimising the window leaves the app, and any connection, running in the tray. To quit, right-click the
tray icon and choose **Quit**; that also disconnects.

## Staying connected

- **Reconnect automatically** (on by default): after a lost network, a change of Wi-Fi or a long sleep, the app signs in
  again with your saved sign-in and restores the connection. After a change of Wi-Fi it does so as soon as the new network
  is ready. It waits while there is no network. The page counts down to the next attempt, and **Reconnect** makes it try
  at once. **Cancel**, **Disconnect** and **Quit** stop it.
- Under that switch you choose for how long it tries: **Always**, **For a time** (5 minutes to 8 hours) or **A few times**
  (3 to 100 attempts). Then it stops and says so. Without a network neither runs out, and a new network, waking the PC or
  **Reconnect** starts afresh.
- **Connect when the app opens**: together with **Start with Windows**, the VPN comes up after you sign in to the PC.
- If Microsoft wants you to sign in again, a notification says so. No window opens by itself.

## Notifications

Windows notifications tell you when the VPN connects, disconnects, is lost or needs you. None appear while the app is
in front. **Silent mode** in Settings keeps only the problems: a new sign-in, a failure, or a connection that has been
down for 30 seconds. While Windows' own Do Not Disturb is on, they do not pop up: they wait in the notification list,
which opens with a click on the clock. The tray icon also carries a red mark while the VPN is down and should not be.

**Snooze notifications** holds them back for a while: on the notification itself, in the tray menu, in Settings, or on
the page while the app reconnects. If the connection drops three times within half an hour, the app says so once and then
keeps quiet about it for half an hour by itself. If the VPN is still down after that, it tells you. A failure that needs
you is always shown.

## History

**Stats**, **History** lists your sessions: start and end, duration, data received and sent, and how each one ended, with
totals for the last 30 days. It keeps the latest 1,000. If a connection breaks, the last half minute of data may be
missing. **Clear history** deletes the list.

## Several accounts

Under **Servers**, **Add account** gives a server another Microsoft account, for example one for administration. Each has
its own saved sign-in, kept apart from the others. You use one at a time. The first account is shared by all servers.

## Check that it works

1. The page says **Connected** with an address, and **Stats** shows the DNS server and routes.
2. `Get-NetAdapter "VPN Connect"` in PowerShell shows the adapter as Up.
3. Open an internal address that only works on the VPN.
4. Choose **Disconnect**. The adapter disappears, and `Get-NetRoute` no longer lists the VPN's networks.

If something fails, **Log** shows every step. Sign-in cookies and links are never written there.

## How it fits together

| Part | Runs as | Does |
|---|---|---|
| `vpn-connect.exe` | you | window, tray icon, sign-in page (only while signing in) |
| `vpn-connect-service.exe` | Windows (LocalSystem) | starts and stops openconnect, because a tunnel needs administrator rights |
| `openconnect\openconnect.exe` | started by the service | the VPN connection |
| `openconnect\route-guard.js` | started by openconnect | refuses anything but plain addresses from the server, renews the route to the server after a network change, then runs the official routes and DNS script |

The one-time cookie goes from the app to the service over a local pipe and to openconnect on its standard input,
never on a command line or to disk. Quitting the app, or a crash, ends the tunnel within about 10 seconds.
Settings, the saved sign-in, the history and the logo are in `%LOCALAPPDATA%\VPN Connect`.

## Limits

- openconnect cannot send device checks (HIP reports) from Windows. If your organisation requires one, the tunnel
  may connect but give limited access. **Stats** says when a check was requested.
- Palo Alto's Cloud Authentication Service sign-in is not supported.
- The window is drawn by the app itself, so screen readers cannot read it. It can be used from the keyboard.
- Another account signed in on the same PC can also talk to the service while it runs.

## Build

Needs Rust (MSVC toolchain) and Visual Studio Build Tools with the Windows SDK. Then:

    powershell -ExecutionPolicy Bypass -File build.ps1

This checks the openconnect files against `payload\openconnect.sha256`, builds everything and writes
`dist\VPN-Connect-Setup.exe`. Tests: `cargo test`.

GitHub does the same for every change, from this repository alone: see
[the builds](https://github.com/mattiafelice-palermo/vpn-connect/actions/workflows/build.yml).

To release: raise `version` in `Cargo.toml`, then push a tag of the same version, such as `v1.2.3`. GitHub builds the
installer and leaves a draft release. Add what changed and publish it. The file name must stay the same, because the
app looks for it.

## Code signing policy

Releases are not code-signed yet. The project is preparing to apply to SignPath Foundation. Once it is accepted:
free code signing provided by [SignPath.io](https://signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

- Committers and reviewers: [mattiafelice-palermo](https://github.com/mattiafelice-palermo)
- Approvers: [mattiafelice-palermo](https://github.com/mattiafelice-palermo)

Only installers built by GitHub from a version tag of this repository are signed, and each one is approved by hand.
Changes from anyone else are reviewed before they are accepted.

## Privacy policy

VPN Connect sends no usage data to anyone, and its developer receives nothing from it. The history of your sessions
stays in a file on your PC. The app contacts:

- the VPN server you enter, to sign in and connect;
- your VPN's own DNS server, to measure the latency shown under **Stats**, only while that page is open;
- your organisation's sign-in service, usually Microsoft, whose page is shown while you sign in. The app also gets your
  organisation's logo from it. The page is shown by
  Microsoft Edge WebView2, a part of Windows that may contact Microsoft by itself, for example to check for dangerous
  sites. [Microsoft's privacy statement](https://privacy.microsoft.com/privacystatement) applies;
- GitHub, when the app starts or opens and every three hours, to ask whether there is a newer version. This can be switched off in **Settings**.
  [GitHub's privacy statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement)
  applies.
