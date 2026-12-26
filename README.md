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

**Light** — written in Rust and drawn by V2Link itself, without a browser engine or .NET: about 40 MB of memory next to the clock and under 100 MB with the window open, Xray included.

**Servers**

- **Protocols:** VLESS (REALITY, XTLS Vision), VMess, Trojan, Shadowsocks, Hysteria2, WireGuard, Outline keys (`ss://` and dynamic `ssconf://`)
- **Transports:** TCP, WebSocket, gRPC, XHTTP, HTTPUpgrade, mKCP, with TLS or REALITY; certificate pins (`pcs`)
- **Import:** share links, subscriptions (auto-refresh, data used and days left), Xray JSON, WireGuard `.conf`, QR codes
- **Test all servers at once:** ping, calls (UDP), download and upload of 50 servers in about a minute, while the VPN keeps running. The best ones are measured again alone, so their numbers are exact
- **Auto · Best Server:** chooses by ping, download, upload or calls, and switches without cutting anything
- **Nothing gets cut:** another server, a second line or new rules take effect while downloads and calls go on. When your server stops answering, another one of yours stands in until it is back
- **Double VPN:** through one server into another

**Connection**

- **Modes:** System Proxy, Whole PC (TUN: every app, including games), or local SOCKS5/HTTP ports only
- **Routing** per website, app, IP, site list or country: VPN, direct, block, or a specific server. Changes work at once, without disconnecting
- **Internet Boost:** two internet connections at the same time (cable, Wi-Fi, a phone on USB), for speed or as a backup; keeps the ping low while something uploads; finds out what slows you down; a mode for weak internet; tunes the connection to your server by measuring
- **DNS:** encrypted DNS and popular public DNS servers with a latency test; [DNS lists for single countries](https://v2r9.github.io/v2link/guide.html#dns-lists) can be imported

**Your PC**

- **Firewall that asks:** close the internet for everything and approve each program yourself, for once, for a while or for good. Block apps, addresses, ports, ads, and whole groups of sites; kill switch
- **Activity:** which apps are online, how fast and how much each one uses, and where it goes. One switch keeps an app offline, also after its updates and while V2Link is closed
- **Performance:** pause or stop Windows Update, turn off background recording, tips and tracking, repair the network. Every switch remembers what was there before and can be undone
- **Games:** finds your installed games, boosts the PC while one runs, and shows the ping to game regions around the world with and without the VPN
- **LAN Party:** a private network for playing LAN games with friends over the internet. No account and no server; invite with a link. Chat, shared folders and Remote Desktop included
- **Tools:** speed test, a check-up for problems and leaks, which services open, why a site doesn't open, ping and route, devices on your network
- **Updates itself** from GitHub releases, checked against the published SHA-256
- Light and dark mode · <kbd>Ctrl</kbd>+<kbd>K</kbd> to find anything · <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>V</kbd> to connect

| | |
|---|---|
| ![All servers at once](docs/img/servers.jpg) | ![Internet Boost](docs/img/boost.jpg) |
| ![A firewall that asks](docs/img/firewall.jpg) | ![LAN Party](docs/img/lan.jpg) |

## V2Link for Chrome, Edge and Brave

Only the browser uses your server; every other app keeps its normal connection. Coming to the Chrome Web Store.

- Rules for each site: VPN, direct, block, or a specific server
- Auto · Best Server, subscriptions with data used and days left, QR codes, a full server editor
- Built-in ad blocker and WebRTC leak protection
- Engine: **V2Link for Windows** (open it once; nothing else to install), or an app you already use (v2rayN, Nekoray, Hiddify) through its SOCKS port
- <kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>V</kbd> to connect or disconnect

To try the extension from source: open `chrome://extensions`, turn on *Developer mode*, choose *Load unpacked* and select the `extension` folder.

## Build

Requirements: Windows, [Rust](https://rustup.rs) and PowerShell. The released exe is built with the `x86_64-pc-windows-gnu` toolchain.

```powershell
powershell -ExecutionPolicy Bypass -File release.ps1
```

This builds both products:

- `release\V2Link.exe` and `release\V2Link.exe.sha256` — the files of a GitHub release (the app's updater checks every update against the checksum)
- `dist\V2Link-<version>-chrome-web-store.zip` — the package for the Chrome Web Store and Edge Add-ons (see [store/LISTING.md](store/LISTING.md))

Separately: `Native\build.ps1` builds only the exe (put `xray.exe`, `geoip.dat`, `geosite.dat` and `wintun.dll` in `Desktop\core` to bundle them; without them the app offers to download them), and `build.ps1` builds only the store package. The extension shares `parser.js`, `qr.js`, `ui.css`, `theme.js` and `i18n.js` with the Windows app; `Desktop\ui` is their source.

## Project layout

| Folder | Contents |
|---|---|
| `Native/` | V2Link for Windows, in Rust: `src/ui` draws the window, `src/pages` holds the pages, `src/engine` talks to Windows and Xray, `src/logic` reads servers and writes Xray's settings |
| `Desktop/` | V2Link 1.x for Windows (C# and WebView2). `Desktop/ui` is still the source of the files the extension shares, `Desktop/assets` holds the icons |
| `extension/` | V2Link for Chrome (Manifest V3) |
| `docs/` | The website, served by GitHub Pages; `docs/packs` holds the DNS lists for single countries |
| `store/` | Store listing text, screenshots and promo tile |

## Privacy

Your servers and settings stay on your device. See the [privacy policy](https://v2r9.github.io/v2link/privacy.html).

## Legal

Proxy and VPN clients are legal in most countries, but some places restrict them. Check the laws where you live; you are responsible for how you use V2Link and your servers.

## License

[MIT](LICENSE). Xray-core is licensed under MPL 2.0; Wintun under its own license from wintun.net. The map uses public-domain borders from [Natural Earth](https://www.naturalearthdata.com), prepared by [world-atlas](https://github.com/topojson/world-atlas) (ISC).
