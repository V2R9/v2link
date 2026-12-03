V2Link for Windows
==================

Use your own V2Ray / Xray / Outline servers on the whole PC.

Start
-----
1. Put V2Link.exe anywhere (e.g. Documents or Desktop) and run it. It is a single file: on first run it unpacks Xray, the geo data and wintun to %LOCALAPPDATA%\V2Link Desktop and adds a Start menu shortcut.
2. Closing or minimizing hides V2Link next to the clock (tray). Click the tray icon to open it, right-click for quick actions and Quit.
3. Servers -> + -> paste your links, subscription URL or Outline key.
   Supported: VLESS (Reality, XHTTP, WS, gRPC, ...), VMess, Trojan, Shadowsocks,
   Outline (ss:// and ssconf://), Hysteria2, WireGuard (link or .conf), Xray JSON.
4. Press the power button.

Modes
-----
- System Proxy   Browsers and most apps use V2Link. No admin needed.
- TUN            Every app (games, Telegram, ...) goes through V2Link.
                 Needs "Restart as Admin" and core\wintun.dll.
                 V2Link answers all DNS itself (encrypted, through the
                 VPN), so filtered DNS answers can't break sites.
                 In System Proxy mode, Telegram can still use V2Link:
                 Settings -> Telegram -> Set Up (adds V2Link as its proxy).
- Ports Only     Nothing changes in Windows. Use SOCKS5 127.0.0.1:10808
                 or HTTP 127.0.0.1:10809 in the apps you choose.

Pages
-----
- Connect    Power button, mode, traffic chart, live activity.
- Servers    Add / edit / test servers and subscriptions.
- Routing    Three lists - Through VPN / Direct / Blocked - for websites
             and for apps (switch Websites | Apps). IPs and countries
             with the + button.
- Network    Every connection on this PC: app, IP, country, route.
             Right-click any row to block it, route it, or end the app.
             "Sites" shows every site that went through V2Link.
             "Open Ports" shows which ports this PC is listening on.
- DNS        Which DNS answers sites through the VPN and which answers
             direct sites. Iranian (Shecan, Electro, 403, Begzar, Radar,
             Shatel) and international (Cloudflare, Google, Quad9, AdGuard,
             ...) servers built in, plus your own; Test shows speed and fake
             (filtered) answers. Import / Export as JSON or text.
             "Windows DNS" sets the PC's own DNS without the VPN (admin).
             Hosts: fixed addresses for names (example.com 1.2.3.4).
- LAN        A private network with friends, like Radmin VPN. Each PC
             gets an address 10.77.x.y; reach games, Remote Desktop,
             shared folders by that address. One PC hosts (needs a public
             IP / forwarded port; most Iranian home and mobile internet
             can't, so a friend abroad hosts), others join with an invite
             (v2lan://...). The host can also share its internet as a VPN.
             Without admin, use SOCKS 127.0.0.1:10820 / HTTP :10821;
             as admin, the "V2Link LAN" adapter makes the addresses work
             in every app. Discovery by broadcast does not work: connect
             by IP.
- Tools      Speed test (ping, download, upload) with or without the VPN.
             Site test: checks a site directly and through the VPN, finds
             filtered DNS, tells you why it fails and which way V2Link
             sends it, and adds it to a list in one click.
- Firewall   Windows Firewall rules (admin): blocked IPs, blocked apps,
             closed ports, and the kill switch.
- Logs       Xray and V2Link logs, and the current Xray config.

Requirements
------------
Windows 10 or 11 (64-bit). Uses the Microsoft Edge WebView2 runtime and
.NET Framework 4.8, both built into Windows 10/11.

Your data
---------
Servers and settings: %APPDATA%\V2Link\state.json
Logs:                 %APPDATA%\V2Link\logs
Nothing is sent anywhere except to your own servers.

If the internet stops working after a crash
-------------------------------------------
Open V2Link again: it restores your proxy settings automatically.
If the kill switch was on, turn it off on the Firewall page, or run
(as admin):  netsh advfirewall set allprofiles firewallpolicy blockinbound,allowoutbound
