<p align="center"><img src="extension/icons/logo256.png" width="96" alt="V2Link"></p>
<h1 align="center">V2Link</h1>
<p align="center">A free, open-source client for your own V2Ray, Xray, Hysteria2, WireGuard and Outline servers — for Windows and Chrome.</p>
<p align="center">
  <a href="https://v2r9.github.io/v2link/">Website</a> ·
  <a href="https://github.com/V2R9/v2link/releases/latest/download/V2Link.exe">Download for Windows</a> ·
  <a href="https://v2r9.github.io/v2link/guide.html">Guide</a>
</p>

<p align="center"><img src="docs/img/windows.jpg" width="760" alt="V2Link for Windows"></p>

V2Link is **not** a VPN service. It connects to servers you own or rent, and gives you full control over what goes through them. No accounts, no analytics, no servers of its own.

## V2Link for Windows

**One portable file** — `V2Link.exe`. Nothing to install: run it from any folder or a USB stick. Windows 10 and 11. It includes the official [Xray-core](https://github.com/XTLS/Xray-core).

- **Protocols:** VLESS (REALITY, XTLS Vision), VMess, Trojan, Shadowsocks, Hysteria2, WireGuard, Outline keys (`ss://` and dynamic `ssconf://`)
- **Transports:** TCP, WebSocket, gRPC, XHTTP, HTTPUpgrade, mKCP, with TLS or REALITY; certificate pins (`pcs`)
- **Import:** share links, subscriptions (auto-refresh, data used and days left), Xray JSON, WireGuard `.conf`, QR codes
- **Auto · Best Server:** uses the fastest working server and switches by itself when one fails
- **Connection modes:** System Proxy, TUN (every app, including games), or local SOCKS5/HTTP ports only
- **Routing:** per website, app, IP, site list or country — VPN, direct, block, or a specific server
- **Firewall and kill switch** using Windows Firewall
- **DNS:** encrypted DNS and popular public DNS servers with a latency test; [DNS lists for single countries](https://v2r9.github.io/v2link/guide.html#dns-lists) can be imported
- **Tools:** speed test, site test (finds filtered DNS answers and tells you what to change), logs, live connections
- **Private LAN with friends:** LAN games, shared folders and Remote Desktop over the internet
- **Updates itself** from GitHub releases, checked against the published SHA-256
- Light and dark mode · <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>V</kbd> to connect

## V2Link for Chrome, Edge and Brave

Only the browser uses your server; every other app keeps its normal connection. Coming to the Chrome Web Store.

- Rules for each site: VPN, direct, block, or a specific server
- Auto · Best Server, subscriptions with data used and days left, QR codes, a full server editor
- Built-in ad blocker and WebRTC leak protection
- Engine: **V2Link for Windows** (open it once; nothing else to install), or an app you already use (v2rayN, Nekoray, Hiddify) through its SOCKS port
- <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> to connect or disconnect

To try the extension from source: open `chrome://extensions`, turn on *Developer mode*, choose *Load unpacked* and select the `extension` folder.

## Build

Requirements: Windows, the .NET SDK (the app targets .NET Framework 4.8) and PowerShell.

```powershell
powershell -ExecutionPolicy Bypass -File release.ps1
```

This builds both products:

- `release\V2Link.exe` and `release\V2Link.exe.sha256` — the files of a GitHub release (the app's updater checks every update against the checksum)
- `dist\V2Link-<version>-chrome-web-store.zip` — the package for the Chrome Web Store and Edge Add-ons (see [store/LISTING.md](store/LISTING.md))

Separately: `Desktop\build.ps1` builds only the exe (put `xray.exe`, `geoip.dat`, `geosite.dat` and `wintun.dll` in `Desktop\core` to bundle them; without them the app offers to download them), and `build.ps1` builds only the store package. The extension shares `parser.js`, `qr.js`, `ui.css`, `theme.js` and `i18n.js` with the Windows app; `Desktop\ui` is their source.

## Project layout

| Folder | Contents |
|---|---|
| `Desktop/` | V2Link for Windows (C# WinForms + WebView2; the UI is in `Desktop/ui`) |
| `extension/` | V2Link for Chrome (Manifest V3) |
| `docs/` | The website, served by GitHub Pages; `docs/packs` holds the DNS lists for single countries |
| `store/` | Store listing text, screenshots and promo tile |

## Privacy

Your servers and settings stay on your device. See the [privacy policy](https://v2r9.github.io/v2link/privacy.html).

## Legal

Proxy and VPN clients are legal in most countries, but some places restrict them. Check the laws where you live; you are responsible for how you use V2Link and your servers.

## License

[MIT](LICENSE). Xray-core is licensed under MPL 2.0; Wintun under its own license from wintun.net.
