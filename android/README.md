# VPN Connect for Android

The Android version of VPN Connect, for GlobalProtect VPNs that use single sign-on. It signs you in with your
organisation's own page inside the app, and connects with openconnect 9.21.

## Install

Android 9 or newer, 64-bit ARM (nearly every phone).

1. Open the [releases page](https://github.com/mattiafelice-palermo/vpn-connect/releases) on the phone and download the
   newest `VPN-Connect.apk`. Android releases are named "VPN Connect for Android".
2. Open the file. Android asks once whether your browser may install apps.
3. Enter the same address the GlobalProtect app uses and choose **Connect**. Android asks once whether the app may open a VPN.

Updates install over the old version and keep your settings. The app tells you when there is one.

## What it does

- **Stays connected.** After a change of network it reconnects at once. When the server has ended the session, it signs in
  again with your saved sign-in. If your organisation wants you to sign in yourself, a notification says so. **Settings**
  has a limit for how long it tries, and opens Android's battery settings, which on some phones stop VPNs during sleep.
- **Quick Settings tile** to connect and disconnect without opening the app.
- **Several servers and accounts.** Every account has its own cookies, in a separate browser folder.
- **History** of your connections, only on the phone.
- **Log** with passwords and session keys removed. It is kept in memory only.

Split tunnelling follows the server: only your organisation's networks go through the VPN, unless it asks for everything.

## Privacy

The app sends no usage data. It contacts the VPN server you enter, your organisation's sign-in service (and gets its logo
from there), and GitHub every few hours while you use it, to ask for newer versions. **Settings** can switch that off.
Android's own web page component shows the sign-in page; its usage reports are switched off for this app.

## Build

- `java/`, `res/`, `AndroidManifest.xml`: the app, in plain Java without other libraries. `java/LibOpenConnect.java` comes
  unchanged from openconnect.
- `native/build.sh <arm64|x86_64>` builds openconnect, OpenSSL and libxml2 in Linux or WSL. It expects Android NDK r28c and the
  three unpacked sources in `~/vpn-android-tools`.
- `build.sh <work folder>` builds the app from Git Bash, with the Android SDK, JDK 17 and Gradle 8.11 in `~/Android`. The work
  folder needs a short path. Without the project's signing key the result is signed with your debug key; Android then treats
  it as a different app from the released one.
- `test/drive.py <work folder> all` drives the app in an emulator against `test/FakeGateway.java`, a pretend gateway that runs on
  the PC. The work folder needs `gw/gw.p12`, a certificate for 10.0.2.2 signed by an authority in `debug-res/raw/test_ca.pem`, which only
  the emulator build trusts. Make your own pair: its key is not in this repository.

To release: raise `versionCode` and `versionName` in `app.gradle.kts`, build, and publish `VPN-Connect.apk` under the tag
`android-v<versionName>`. The release must not be marked as the latest one, because the Windows app updates from that.

## Included software

VPN Connect is GPL-3.0-or-later. It includes these, unchanged except for `native/keep-retrying.patch` in openconnect:

| Component | Version | Licence | Source |
|---|---|---|---|
| openconnect | 9.21 | LGPL-2.1 (`licences/openconnect.txt`) | https://gitlab.com/openconnect/openconnect/-/tree/v9.21 |
| OpenSSL | 3.5.10 | Apache-2.0 (`licences/openssl.txt`) | https://github.com/openssl/openssl/tree/openssl-3.5.10 |
| libxml2 | 2.14.6 | MIT (`licences/libxml2.txt`) | https://gitlab.gnome.org/GNOME/libxml2/-/tree/v2.14.6 |
