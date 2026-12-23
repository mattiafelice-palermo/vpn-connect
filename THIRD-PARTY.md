# Included software

VPN Connect itself is GPL-3.0-or-later (`LICENSE`).

| Component | Version | Licence | Source |
|---|---|---|---|
| openconnect, libopenconnect, vpnc-script-win.js | 9.21 | LGPL-2.1, script GPL-2.0-or-later | https://gitlab.com/openconnect/openconnect/-/tree/v9.21 |
| wintun.dll | 0.14.1 | Wintun prebuilt binary licence (`wintun-LICENSE.txt`) | https://www.wintun.net |
| GnuTLS, libtasn1, stoken | from the openconnect build | LGPL-2.1-or-later | https://gnutls.org, https://www.gnu.org/software/libtasn1, https://github.com/stoken-dev/stoken |
| Nettle, Hogweed, GMP | from the openconnect build | LGPL-3.0-or-later or GPL-2.0-or-later | https://www.lysator.liu.se/~nisse/nettle, https://gmplib.org |
| libintl, iconv | from the openconnect build | LGPL-2.1-or-later | https://www.gnu.org/software/gettext, https://www.gnu.org/software/libiconv |
| libxml2 | from the openconnect build | MIT | https://gitlab.gnome.org/GNOME/libxml2 |
| LZ4 library | from the openconnect build | BSD-2-Clause | https://github.com/lz4/lz4 |
| zlib | from the openconnect build | zlib | https://zlib.net |
| libgcc, libwinpthread | from the openconnect build | GPL-3.0 with runtime exception, MIT | https://gcc.gnu.org, https://www.mingw-w64.org |
| Roboto | 3.016 | SIL Open Font License 1.1 | https://github.com/googlefonts/roboto-classic |
| Rust crates: windows, webview2-com, serde, serde_json, base64 and their parts | see `Cargo.lock` | MIT or Apache-2.0 | https://crates.io |

The openconnect files come unchanged from the official Windows installer built by the project's own GitLab
(tag v9.21, job 14877945030, installer SHA-256 `6ee9e8eb9bc59ef70bb0717df7f99703f8a2ccd11d8e45d58a61f9a2e6ef7d00`).
`payload/openconnect.sha256` lists every one of them. `route-guard.js` in the same folder belongs to VPN Connect.
The sign-in page is shown with Microsoft Edge WebView2, which is part of Windows 11, not included here, and not open
source. wintun.dll is a signed binary whose licence allows passing it on unchanged; its source is GPL-2.0.
