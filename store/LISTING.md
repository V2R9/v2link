# Store listing — V2Link for Chrome

Everything needed to publish the extension in the **Chrome Web Store** (https://chrome.google.com/webstore/devconsole)
and **Microsoft Edge Add-ons** (https://partner.microsoft.com/dashboard/microsoftedge). Both take the same package.

**Package:** `dist/V2Link-<version>-chrome-web-store.zip` — made by `build.ps1` (or `release.ps1`). It has no `"key"` field:
the store gives the extension its own id.

**After the first upload:** copy the item's id from the dashboard and add it to `Origins` in `Desktop/src/Integration.cs`
(`chrome-extension://<id>/`), so V2Link for Windows accepts the store version as well. Then publish a new V2Link for Windows.

## Store listing tab

**Name** (from manifest): V2Link — V2Ray & Outline Proxy

**Summary** (from manifest, max 132 characters):
Use your own V2Ray, Xray, Hysteria2, WireGuard or Outline servers in your browser. Per-site rules, auto best server, ad blocking.

**Category:** Tools (alternative: Privacy & Security)

**Language:** English

**Description:**

V2Link connects your browser — and only your browser — to your own V2Ray, Xray, Hysteria2, WireGuard or Outline servers. Every other app keeps its normal connection.

V2Link does not provide servers. You need your own server, or a subscription from a provider you trust.

PROTOCOLS
• VLESS (with REALITY and XTLS Vision), VMess, Trojan, Shadowsocks
• Hysteria2 and WireGuard
• Outline access keys, including dynamic ssconf:// keys
• Transports: TCP, WebSocket, gRPC, HTTPUpgrade, XHTTP, mKCP, with TLS or REALITY
• Share links, QR codes, subscription URLs and Xray JSON configs

FEATURES
• One-click connect, with your IP address, location and latency at a glance
• Auto · Best Server: uses the fastest server that works and switches when one fails
• Site rules: send any site through the VPN, direct, block it, or pin it to one server
• Sites without a rule: all through the VPN, your own country direct, or rules only
• Subscriptions that update themselves and show the data you have left
• Full server editor for every protocol and field, or the raw JSON
• TLS fragment and Mux for hard networks
• Built-in ad blocker and WebRTC leak protection
• Backup and restore, light and dark mode, Alt+Shift+V to connect

HOW IT WORKS
Browsers can't speak VLESS or VMess by themselves, so V2Link uses a local engine:
• V2Link for Windows (free, one portable file) runs the official open-source Xray core. The extension starts and stops it.
• Or point V2Link at an app you already use — v2rayN, Nekoray or Hiddify — through its local SOCKS port.

PRIVACY
No accounts, no analytics, no servers of our own. Your servers and settings stay on your device.

**Screenshots** (1280×800): `store/screenshot-1.png` … `screenshot-5.png`
**Small promo tile** (440×280): `store/promo-small-440x280.png`
**Icon:** taken from the package (`icons/icon128.png`)

**Homepage URL:** https://v2r9.github.io/v2link/
**Support URL:** https://github.com/V2R9/v2link/issues

## Privacy practices tab

**Single purpose:**
Route the browser's traffic through proxy servers that the user adds (V2Ray/Xray/Hysteria2/WireGuard/Outline), with per-site routing rules and optional ad blocking.

**Permission justifications:**

| Permission | Justification |
|---|---|
| proxy | Sets the browser's proxy (PAC script) to the local Xray/SOCKS port so browser traffic goes through the user's server. |
| nativeMessaging | Starts and stops the local Xray engine in V2Link for Windows, and measures server latency. |
| privacy | Sets WebRTC IP handling so the real IP address does not leak around the proxy. |
| storage | Saves the user's servers, subscriptions and settings locally. |
| alarms | Refreshes the user's subscription URLs every 12 hours. |
| declarativeNetRequest | Blocks requests to known ad domains when the user turns on the ad blocker. |
| scripting | Registers a CSS-only content script that hides empty ad spaces, only if the user turns on “Hide Empty Ad Spaces” and grants optional site access. |
| favicon | Shows website icons next to the user's site rules, from the browser's local favicon cache. |
| activeTab | Reads the current tab's hostname when the popup opens, to show and change that site's rule. |
| Host permission `https://www.cloudflare.com/*` | Connection test: reads cdn-cgi/trace to show the user's IP address and country. Other sites are optional host permissions, asked for at runtime only for a subscription or Outline key URL the user adds, or for hiding empty ad spaces. |

**Remote code:** No. (The PAC script is generated locally from the user's settings.)

**Data usage:** tick none of the data types — V2Link does not collect or send user data. Tick the three certifications.

**Privacy policy URL:** https://v2r9.github.io/v2link/privacy.html

## Notes for reviewers (Test instructions field)

V2Link needs a proxy server to connect. To review without V2Link for Windows:
1. Run any SOCKS5 proxy on 127.0.0.1:10808 (for example v2rayN).
2. In V2Link → Settings → Engine, choose “External App” and keep port 10808.
3. Add any server link (for example `vless://00000000-0000-0000-0000-000000000000@example.com:443?security=tls&type=ws#Test`) and press Connect.

V2Link for Windows (optional engine, open source): https://github.com/V2R9/v2link/releases/latest
