using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.Security;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>Commands the web UI can call: window.v2.call(cmd, args) → Promise.</summary>
    sealed class Bridge
    {
        readonly MainForm _form;
        long _accessOffset;
        public Bridge(MainForm form) { _form = form; }

        static string StateFile => Path.Combine(Paths.DataDir, "state.json");

        public async Task<object> Handle(string cmd, Dictionary<string, object> a)
        {
            switch (cmd)
            {
                case "info": return Info();
                case "load": return File.Exists(StateFile) ? File.ReadAllText(StateFile, Encoding.UTF8) : null;
                case "save": Sys.WriteAtomic(StateFile, a.Str("data", "")); return true;

                // ---------- core ----------
                case "test":
                    return await Task.Run(() => Core.I.Test(a.Str("config")));
                case "start":
                    {
                        var cfg = a.Str("config");
                        cfg = cfg.Replace("__ACCESS_LOG__", Core.AccessLog.Replace("\\", "\\\\"));
                        _accessOffset = File.Exists(Core.AccessLog) ? new FileInfo(Core.AccessLog).Length : 0;
                        await Core.I.Start(cfg, a.Str("mode", "proxy"), a.Int("socksPort", 10808), a.Int("httpPort", 10809), a.Int("metricsPort", 10813), a.Str("bypass"));
                        _form.SetConnected(true, a.Str("server", ""));
                        return Status();
                    }
                case "stop":
                    await Task.Run(() => Core.I.Stop());
                    _form.SetConnected(false, "");
                    return Status();
                case "status": return Status();
                case "stats": return await Core.I.Stats();
                case "xrayLog": return Log.Tail(Core.ErrorLog, a.Int("lines", 300));
                case "appLog": return Log.Tail(Log.File, a.Int("lines", 300));
                case "clearLogs":
                    foreach (var f in new[] { Core.ErrorLog, Log.File, Core.AccessLog }) Core.Empty(f); _accessOffset = 0;
                    return true;
                case "access": return await Task.Run(() => ReadAccess());

                // ---------- network ----------
                case "conns": return await Task.Run(() => NetStat.Page());
                case "appsNow": return await Task.Run(() => DataUse.Now());
                case "running": return await Task.Run(() => Programs.All());
                case "programInfo": return await Task.Run(() => { var k = a.Str("path", ""); return (object)new Dictionary<string, object> { ["files"] = Programs.ServiceOf(k).Length > 0 ? new string[0] : Programs.Files(k).Select(Path.GetFileName).Distinct(StringComparer.OrdinalIgnoreCase).ToArray(), ["name"] = Programs.Name(k), ["needed"] = Programs.Essential(k), ["own"] = DataUse.IsOwn(Programs.PathOf(k)), ["pids"] = Programs.Running(k) }; });
                case "geo": return a.Strings("ips").Distinct().ToDictionary(ip => ip, ip => (object)GeoIp.Lookup(ip));
                case "rdns": return await NetStat.ReverseDns(a.Strings("ips"), a.Bool("quick"));
                case "icons": return a.Strings("paths").Distinct(StringComparer.OrdinalIgnoreCase).ToDictionary(p => p, p => (object)NetStat.Icon(p));
                case "appInfo":
                    {
                        var p = a.Str("path");
                        return new Dictionary<string, object> { ["path"] = p, ["name"] = Path.GetFileName(p), ["desc"] = NetStat.Description(p), ["icon"] = NetStat.Icon(p) };
                    }
                case "tcping": return await TcPing(a.List("targets").OfType<Dictionary<string, object>>().ToList(), a.Int("timeout", 3000));
                case "realtest": return await RealTest(a.Int("port"));
                case "certPin": return await CertPin(a.Str("host"), a.Int("port"), a.Str("sni"));
                case "resolve":
                    {
                        try
                        {
                            var addrs = await Dns.GetHostAddressesAsync(a.Str("host"));
                            return addrs.Select(x => (object)x.ToString()).ToArray();
                        }
                        catch { return new object[0]; }
                    }
                case "fetch": return await Fetch(a.Str("url"), a.Int("proxyPort"));
                case "health": return await Health(a.Int("port"), a.Int("directPort"), a.Int("timeout", 8000));
                case "note": Log.Write(a.Str("msg")); return true;
                case "fetchSub": return await FetchSub(a.Str("url"), a.Int("proxyPort"));

                // ---------- app updates, browser extension, links, shortcut ----------
                case "checkUpdate": return await Updater.Check(a.Int("proxyPort"));
                case "installUpdate":
                    await Updater.Install(a.Str("exe"), a.Str("sha"), a.Int("proxyPort"), p => _form.Emit("update-progress", p));
                    return true;
                case "browserHost":
                    if (a.ContainsKey("on")) await Task.Run(() => NativeHost.Register(a.Bool("on")));
                    return NativeHost.Registered();
                case "linkHandler":
                    if (a.ContainsKey("on")) await Task.Run(() => LinkHandler.Register(LinkHandler.Proxy, a.Bool("on")));
                    return LinkHandler.IsOurs("vless");
                case "probe": return await NetTest.Probe(a.Str("url"), a.Int("port"), a.Int("timeout", 8000));
                case "speed":
                    return await NetTest.Speed(a.Str("kind", "down"), a.Int("port"), a.Int("seconds", 10), d => _form.Emit("speed", d));
                case "speedStop": NetTest.Stop(); return true;

                // ---------- server tests (a separate Xray with one port per server) ----------
                case "benchStart": await Bench.I.Start(a.Str("config"), a.Int("waitPort")); return true;
                case "benchStop": await Task.Run(() => Bench.I.Stop()); return true;
                case "benchSpeed":
                    return await NetTest.Speed(a.Str("kind", "down"), a.Int("port"), a.Int("seconds", 4), null, Bench.I.Cts);
                case "benchCrowd": return await Bench.I.Together(a.List("list").OfType<Dictionary<string, object>>().ToList(), a.Strings("kinds"), a.Int("at"));
                case "benchAlone": return await Bench.I.Alone(a.Str("id"), a.Int("socks"), a.Strings("kinds"), Convert.ToDouble(a["seconds"], System.Globalization.CultureInfo.InvariantCulture), a.Int("usual"), a.Int("next"));
                case "benchLive": return Bench.I.Live();
                case "benchPorts": return await Task.Run(() => NetTest.FreePorts(a.Int("count"), a.Int("from")));
                case "udpPing":
                    return await Bench.UdpPing(a.Int("port"), a.Str("target", "1.1.1.1"), a.Int("count", 12), a.Int("timeout", 1500), Bench.I.Cts.Token);
                case "reroute": await Task.Run(() => Core.I.Reroute(a.Int("apiPort"), a.Str("routing"), a.Str("add"), a.Strings("remove"))); return true;
                case "balancer":
                    return await Task.Run(() => Bench.Override(a.Int("apiPort"), a.Str("balancer", "best"), a.Str("target", "")));

                // ---------- DNS ----------
                case "dnsTest":
                    return await DnsTools.Test(a.List("servers").OfType<Dictionary<string, object>>().ToList(), a.Str("domain", "google.com"), a.Int("timeout", 3000), a.Int("proxyPort"));
                case "sysDns": return await Task.Run(() => DnsTools.SystemList());
                case "sysDnsSet": await Task.Run(() => DnsTools.SystemSet(a.Strings("servers"))); return DnsTools.SystemList();
                case "sysDnsReset": await Task.Run(() => DnsTools.SystemReset()); return DnsTools.SystemList();
                case "dnsFlush": DnsTools.Flush(); return true;

                // ---------- LAN ----------
                case "lanStart":
                    await LanCore.I.Start(a.Str("config"), a.Int("metricsPort", 10822), a.Bool("tun"));
                    return LanStatus();
                case "lanStop": await Task.Run(() => LanCore.I.Stop()); return LanStatus();
                case "lanStatus": return LanStatus();
                case "lanStats": return await LanCore.I.Stats();
                case "lanLog": return Log.Tail(LanCore.LogPath, a.Int("lines", 300));
                case "x25519": return await Task.Run(() => LanTools.X25519());
                case "upnp": return await LanTools.Upnp(a.Int("port"), a.Bool("on", true));
                case "publicIp": return await LanTools.PublicIp();
                case "localIp": return LanTools.LocalIp();
                case "lanFirewall": return await Task.Run(() => LanTools.FirewallAllow(a.Int("port"), a.Bool("on", true)));

                // ---------- processes ----------
                case "endProcess":
                    {
                        // a list of processes of one program; a Windows service is stopped the proper way
                        var pids = a.ContainsKey("pids") ? a.List("pids").Select(Convert.ToInt32).ToList() : new List<int> { a.Int("pid") }; int me = Process.GetCurrentProcess().Id;
                        if (pids.Any(x => x <= 4)) throw new Exception("This is Windows itself. It can't be ended."); if (pids.Any(x => x == me || x == Core.I.Pid)) throw new Exception("This is V2Link itself. Use Quit in the menu of its tray icon.");
                        return await Task.Run(() =>
                        {
                            Exception last = null; int done = 0;
                            foreach (var pid in pids)
                                try { if (Programs.StopService(pid)) { done++; continue; } using (var p = Process.GetProcessById(pid)) { p.Kill(); p.WaitForExit(4000); } done++; }
                                catch (ArgumentException) { done++; } // it has already ended
                                catch (Win32Exception e) { last = new Exception(e.NativeErrorCode == 5 ? "Windows doesn't allow ending this program" + (Sys.IsAdmin ? "." : " without administrator rights.") : e.Message); }
                                catch (Exception e) { last = e; }
                            if (done == 0 && last != null) throw last; return (object)done;
                        });
                    }
                case "reveal":
                    {
                        var p = a.Str("path");
                        if (File.Exists(p)) Process.Start("explorer.exe", $"/select,\"{p}\"");
                        else if (Directory.Exists(p)) Process.Start("explorer.exe", $"\"{p}\"");
                        return true;
                    }

                // ---------- firewall ----------
                case "fwSync":
                    return await Task.Run(() => Firewall.Sync(a.Strings("ips"), a.Strings("apps"), a.List("ports").OfType<Dictionary<string, object>>().ToList()));
                case "fwList": return await Task.Run(() => Firewall.List());
                case "fwReset": await Task.Run(() => Firewall.RemoveAll()); return true;
                case "killSwitch":
                    await Task.Run(() => Firewall.KillSwitch(a.Bool("on"), a.Strings("apps"), a.Bool("lan", true), a.Bool("dns", true), a.Strings("tun")));
                    return Firewall.KillSwitchOn;

                // ---------- app approval ----------
                case "guardGet": return await Task.Run(() => Guard.Get());
                case "guardSet": return await Task.Run(() => Guard.Set(a));
                case "guardRule": return await Task.Run(() => Guard.Decide(a.Str("path"), a.Str("action", "allow"), a.Int("minutes")));
                case "guardMute": Guard.Mute(a.Str("path"), a.Int("minutes", 60)); return true;
                case "guardOnline": return await Task.Run(() => Guard.CurrentApps());
                case "guardAllowOnline": return await Task.Run(() => Guard.AllowCurrent());
                case "guardLog": return Guard.History();
                case "guardClear": Guard.ClearHistory(); return true;
                case "askList": return Guard.WaitList(true);
                case "askDetails": return await Task.Run(() => Guard.Details(a.Str("path")));
                case "askSize": _form.AskSize(a.Int("h")); return true;

                // ---------- performance ----------
                case "perfGet": return await Task.Run(() => Tweaks.Get());
                case "perfSet": return await Task.Run(() => Tweaks.Set(a.Str("id"), a.Bool("on")));
                case "perfUpdate": return await Task.Run(() => Tweaks.SetUpdate(a.Str("mode"), a.Int("days")));
                case "perfRecommended": return await Task.Run(() => Tweaks.UseRecommended());
                case "perfUndo": return await Task.Run(() => Tweaks.UndoAll());
                case "powerSet": Power.Active = new Guid(a.Str("id")); return Power.List();
                case "startupList": return await Task.Run(() => Startup.List());
                case "startupSet": return await Task.Run(() => Startup.Set(a.Str("scope"), a.Str("name"), a.Bool("on")));
                case "repair": return await Task.Run(() => Tweaks.Repair(a.Str("what")));

                // ---------- LAN between friends ----------
                case "meshSet": return await Task.Run(() => Mesh.Set(a));
                case "meshGet": return Mesh.State();
                case "meshView": Mesh.View(a.Bool("on")); return true;
                case "meshChat": return Mesh.Chat(a.Str("net"), a.Str("to"), a.Str("text"));
                case "meshChatLog": return Mesh.ChatLog(a.Str("net"));
                case "meshChatClear": Mesh.ChatClear(a.Str("net")); return true;
                case "meshFiles": return Mesh.Transfers();
                case "meshSend": return await Task.Run(() => Mesh.Offer(a.Str("net"), a.Str("to"), a.Str("path")));
                case "meshOpen":
                    {
                        if (!System.Net.IPAddress.TryParse(a.Str("ip"), out var ip) || !ip.ToString().StartsWith("10.66.")) throw new Exception("This is not a LAN Party address.");
                        if (a.Str("what") == "rdp") Process.Start("mstsc.exe", $"/v:{ip}"); else Process.Start("explorer.exe", $"\\\\{ip}");
                        return true;
                    }
                case "meshAnswer": Mesh.Answer(a.Str("id"), a.Bool("yes")); return true;

                // ---------- internet connections ----------
                case "linksGet": return await Task.Run(() => Links.State());
                case "linksMain": Links.SetMain(a.Str("id")); return true;
                case "roadSet": return await Task.Run(() => Road.Set(a));
                case "roadGet": return Road.Get();
                case "linksWatch": Links.Watch.Set(a.Bool("on", true), a.Int("every", 5)); return true;
                case "linksQuality": return await Links.Quality(a.Str("id"), a.Int("count", 12));
                case "linksSpeed": return await Links.Speed(a.Str("id"), a.Str("kind", "down"), a.Int("seconds", 6), a.Long("limit"), d => _form.Emit("linkSpeed", d));
                case "linksPrefer": await Task.Run(() => Links.Prefer(a.Str("id"))); return Links.State();
                case "linksMetered": await Task.Run(() => Links.SetMetered(a.Str("id"), a.Bool("on"))); return Links.State();
                case "linksMtu": return await Task.Run(() => Links.PathMtu(a.Str("id")));
                case "linksMtuSet": await Task.Run(() => Links.SetMtu(a.Str("id"), a.Int("mtu"))); return true;
                case "wifiAround": return await Task.Run(() => Wifi.Around(a.Str("id")));
                case "liveUse": return await Task.Run(() => LiveUse.Top());
                case "weakSet": return await Task.Run(() => WeakMode.Set(a.Bool("pause"), a.Strings("hold")));
                case "cardGet": return await Task.Run(() => Card.Get(a.Str("id")));
                case "cardPower": await Task.Run(() => Card.Power(a.Str("id"), a.Bool("full"))); return true;
                case "cardTuning": await Task.Run(() => Card.FixTuning()); return true;

                // ---------- small tools ----------
                case "dataUse": return await Task.Run(() => DataUse.Get(a.Int("days", 1)));
                case "netPing": return await NetTools.Ping(a.Str("host"), a.Bool("tcp"));
                case "netTrace": return await NetTools.Trace(a.Str("host"));
                case "netDevices": return await NetTools.Devices(a.Str("link"), p => _form.Emit("devices", p));
                case "netNames": return await Task.Run(() => NetTools.Networks());
                case "netClock": return await NetTools.Clock(a.Int("port"));
                case "netSix": return await NetTools.SixOut();

                // ---------- games ----------
                case "gamesScan": return await Task.Run(() => Games.Scan(a.List("extra").OfType<Dictionary<string, object>>().ToList()));
                case "gamesArt": return await Task.Run(() => Games.Pictures(a.Strings("ids")));
                case "gameStart": Games.Start(a.Str("id"), null); return true;
                case "gamesPlaying": return Games.Playing();
                case "boostSet": Boost.Set(a); return Boost.State();
                case "boostGet": return Boost.State();
                case "gameFirewall": return new Dictionary<string, object> { ["removed"] = await Task.Run(() => Firewall.AllowProgram(a.Str("exe"), a.Str("name"))) };
                case "regionPing": return await RegionPing.Run(a.Strings("regions"), a.Int("port"), a.Int("count", 5), System.Threading.CancellationToken.None);

                // ---------- files / shell ----------
                case "openUrl":
                    {
                        var u = a.Str("url", "");
                        if (u.StartsWith("https://") || u.StartsWith("http://")) Process.Start(new ProcessStartInfo(u) { UseShellExecute = true });
                        return true;
                    }
                case "telegramProxy":
                    {
                        int port = a.Int("port");
                        if (port <= 0 || port > 65535) throw new Exception("Invalid port");
                        try { Process.Start(new ProcessStartInfo("tg://socks?server=127.0.0.1&port=" + port) { UseShellExecute = true }); }
                        catch (Win32Exception) { throw new Exception("Telegram Desktop is not installed (tg:// links are not registered)."); }
                        return true;
                    }
                case "openFolder":
                    {
                        var which = a.Str("which");
                        var dir = which == "core" ? Paths.CoreDir : which == "logs" ? Paths.LogDir : Paths.DataDir;
                        Directory.CreateDirectory(dir);
                        Process.Start("explorer.exe", $"\"{dir}\"");
                        return true;
                    }
                case "pickFile": return _form.UI(() => PickFile(a.Str("filter", "All files|*.*"), a.Bool("text", true)));
                case "saveFile": return _form.UI(() => SaveFile(a.Str("name", "file.txt"), a.Str("data", ""), a.Str("filter", "All files|*.*")));
                case "clipboard": return _form.UI(() => { try { return Clipboard.GetText(); } catch { return ""; } });
                case "copy": _form.UI(() => { try { Clipboard.SetText(a.Str("text", "")); } catch { } return true; }); return true;

                // ---------- app ----------
                case "autostart": SetAutostart(a.Bool("on"), a.Bool("admin")); return Autostart();
                case "elevate": _form.UI(() => { _form.RestartElevated(); return true; }); return true;
                case "download":
                    {
                        string what = a.Str("what", "all");
                        int via = Core.I.Running ? Core.I.HttpPort : 0;
                        if (a.Bool("direct")) via = 0;
                        var dir = await Downloader.Run(what, via, (label, frac) => _form.Emit("download", new Dictionary<string, object> { ["label"] = label, ["p"] = frac }));
                        return Info();
                    }
                case "hotkey": return _form.UI(() => _form.SetHotkey(a.Bool("on", true)));
                case "theme": _form.UI(() => { _form.SetDark(a.Bool("dark")); return true; }); return true;
                case "notify": _form.Notify(a.Str("title", "V2Link"), a.Str("text", ""), a.Bool("error")); return true;
                case "tray": _form.SetTrayMenu(a); return true;
                case "hide": _form.HideToTray(); return true;
                case "trayTip": _form.SetTrayTip(a.Str("text", "")); return true;
                case "shortcut": Bundle.SetDesktopLink(a.Bool("on")); return Bundle.HasDesktopLink;
                case "quit": _form.UI(() => { _form.Quit(); return true; }); return true;
                case "sysproxy": return SysProxy.Read();
                default: throw new Exception("Unknown command: " + cmd);
            }
        }

        static string Region()
        {
            try { var r = System.Globalization.RegionInfo.CurrentRegion.TwoLetterISORegionName; return r.Length == 2 ? r.ToLowerInvariant() : ""; }
            catch { return ""; }
        }

        Dictionary<string, object> Info()
        {
            var ver = Core.I.Version();
            return new Dictionary<string, object>
            {
                ["version"] = Application.ProductVersion,
                ["admin"] = Sys.IsAdmin,
                ["appDir"] = Paths.AppDir, ["dataDir"] = Paths.DataDir, ["coreDir"] = Paths.CoreDir,
                ["xray"] = ver, ["xrayPath"] = Paths.Xray,
                ["wintun"] = File.Exists(Path.Combine(Paths.CoreDir, "wintun.dll")),
                ["geoip"] = File.Exists(Path.Combine(Paths.CoreDir, "geoip.dat")),
                ["geosite"] = File.Exists(Path.Combine(Paths.CoreDir, "geosite.dat")),
                ["geoDate"] = File.Exists(Path.Combine(Paths.CoreDir, "geosite.dat")) ? File.GetLastWriteTime(Path.Combine(Paths.CoreDir, "geosite.dat")).ToString("yyyy-MM-dd") : "",
                ["autostart"] = Autostart(),
                ["desktopShortcut"] = Bundle.HasDesktopLink,
                ["killSwitch"] = Firewall.KillSwitchOn,
                ["pid"] = Process.GetCurrentProcess().Id, ["user"] = Environment.UserName, ["loop"] = Road.LoopName, ["region"] = Region(), // Windows' "Country or region" setting (no network needed)
                ["link"] = LinkHandler.FromArgs((_form.StartArgs ?? "").Split(' ')), // V2Link was opened with a link
                ["browserHost"] = NativeHost.Registered(),
                ["linkHandler"] = LinkHandler.IsOurs("vless"),
                ["updateRepo"] = Updater.Repo,
                ["sysProxyActive"] = SysProxy.Active,
                ["exe"] = Paths.ExePath,
                ["os"] = Environment.OSVersion.VersionString,
                ["startup"] = _form.StartArgs,
            };
        }

        static Dictionary<string, object> LanStatus() => new Dictionary<string, object>
        {
            ["running"] = LanCore.I.Running, ["tun"] = LanCore.I.Running && LanCore.I.Tun,
            ["since"] = LanCore.I.Running ? (object)(long)(LanCore.I.StartedAt - new DateTime(1970, 1, 1)).TotalMilliseconds : null,
        };

        Dictionary<string, object> Status() => new Dictionary<string, object>
        {
            ["running"] = Core.I.Running, ["pid"] = Core.I.Pid, ["mode"] = Core.I.Mode,
            ["since"] = Core.I.Running ? (object)(long)(Core.I.StartedAt - new DateTime(1970, 1, 1)).TotalMilliseconds : null,
        };

        static readonly System.Text.RegularExpressions.Regex Asked = new System.Text.RegularExpressions.Regex(@"^(\S+ \S+) from (?:(?:tcp|udp):)?\[?[^\]\s]+?\]?:(\d+) accepted (?:(tcp|udp):)?(\S+) \[(?:(\S+) (?:->|>>) )?(\S+)\]", System.Text.RegularExpressions.RegexOptions.Compiled);
        /// <summary>"example.com:443", "//example.com:443", "[2001:db8::1]:443" or "http://example.com/page" → the site and its port.</summary>
        static bool Place(string to, out string host, out int port)
        {
            host = ""; port = 0; if (to.StartsWith("http://", StringComparison.OrdinalIgnoreCase)) { to = to.Substring(7).Split('/', '?', '#')[0]; if (to.LastIndexOf(':') <= to.LastIndexOf(']')) to += ":80"; }
            to = to.TrimStart('/'); int c = to.LastIndexOf(':'); if (c < 1 || !int.TryParse(to.Substring(c + 1), out port)) return false; host = to.Substring(0, c).Trim('[', ']').ToLowerInvariant(); return host.Length > 0;
        }

        /// <summary>
        /// What programs asked the engine for: [{ p, lp, host, port, out, n, path }]. V2Link's own questions and checks are left out,
        /// and so are those that only look for devices in the home network.
        /// </summary>
        static object[] Requests(string[] lines)
        {
            var list = new List<object>(); Dictionary<string, int> owners = null;
            foreach (var line in lines)
            {
                var m = Asked.Match(line); if (!m.Success) continue; string p = m.Groups[3].Value == "udp" ? "udp" : "tcp", by = m.Groups[5].Value, way = m.Groups[6].Value; int lp = int.Parse(m.Groups[2].Value); if (!Place(m.Groups[4].Value, out var host, out int port)) continue;
                if (by.StartsWith("probe") || way.EndsWith("dns-out") || way == "api" || host.StartsWith("ff0") || host == "255.255.255.255" || System.Text.RegularExpressions.Regex.IsMatch(host, @"^(22[4-9]|23\d)\.\d+\.\d+\.\d+$")) continue;
                if (owners == null) owners = NetStat.Owners(); if (!owners.TryGetValue((p == "udp" ? "u" : "t") + lp, out int pid)) pid = Traffic.PidOf(p == "udp", lp); var path = pid > 4 ? NetStat.ImagePath(pid) ?? "" : ""; if (DataUse.IsOwn(path)) continue;
                long t = DateTime.TryParseExact(line.Substring(0, 19), "yyyy/MM/dd HH:mm:ss", System.Globalization.CultureInfo.InvariantCulture, System.Globalization.DateTimeStyles.AssumeLocal, out var at) ? new DateTimeOffset(at).ToUnixTimeMilliseconds() : 0; var key = Programs.Key(pid, path);
                list.Add(new Dictionary<string, object> { ["t"] = t, ["p"] = p, ["lp"] = lp, ["host"] = host, ["port"] = port, ["out"] = way, ["n"] = Path.GetFileName(path), ["path"] = key, ["name"] = path.Length > 0 ? Programs.Name(key) : "", ["cc"] = IPAddress.TryParse(host, out var ip) ? GeoIp.Lookup(ip) : "", ["site"] = ip != null ? DnsNames.Later(host) : "" });
            }
            return list.ToArray();
        }

        object ReadAccess()
        {
            var path = Core.AccessLog;
            if (!File.Exists(path)) return new object[0];
            try
            {
                using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                {
                    if (fs.Length < _accessOffset) _accessOffset = 0; // truncated
                    long start = Math.Max(_accessOffset, fs.Length - 512 * 1024);
                    fs.Seek(start, SeekOrigin.Begin);
                    var buf = new byte[fs.Length - start];
                    int n = fs.Read(buf, 0, buf.Length);
                    // only consume complete lines
                    int last = Array.LastIndexOf(buf, (byte)'\n', Math.Max(0, n - 1));
                    if (last < 0) return new object[0];
                    _accessOffset = start + last + 1;
                    if (_accessOffset > 1024 * 1024) { Core.Empty(path); _accessOffset = 0; } // it only has to reach the window
                    return Requests(Encoding.UTF8.GetString(buf, 0, last).Split('\n'));
                }
            }
            catch { return new object[0]; }
        }

        static async Task<Dictionary<string, object>> TcPing(List<Dictionary<string, object>> targets, int timeout)
        {
            var res = new ConcurrentDictionary<string, object>();
            using (var sem = new System.Threading.SemaphoreSlim(16))
            {
                await Task.WhenAll(targets.Select(async t =>
                {
                    await sem.WaitAsync();
                    try
                    {
                        var host = t.Str("host"); int port = t.Int("port");
                        var sw = Stopwatch.StartNew();
                        using (var c = new TcpClient())
                        {
                            var task = c.ConnectAsync(host, port);
                            if (await Task.WhenAny(task, Task.Delay(timeout)) == task && !task.IsFaulted && c.Connected)
                                res[t.Str("id")] = (int)sw.ElapsedMilliseconds;
                            else res[t.Str("id")] = -1;
                        }
                    }
                    catch { res[t.Str("id")] = -1; }
                    finally { sem.Release(); }
                }));
            }
            return new Dictionary<string, object>(res);
        }

        /// <summary>Requests Cloudflare's trace page through the local HTTP proxy: proves the tunnel works and shows the exit IP.</summary>
        static async Task<Dictionary<string, object>> RealTest(int port)
        {
            var h = new HttpClientHandler { UseProxy = port > 0 };
            if (port > 0) h.Proxy = new WebProxy("127.0.0.1", port);
            using (var c = new HttpClient(h) { Timeout = TimeSpan.FromSeconds(10) })
            {
                var sw = Stopwatch.StartNew();
                string body;
                try { body = await c.GetStringAsync("https://www.cloudflare.com/cdn-cgi/trace"); }
                catch (TaskCanceledException) { throw new Exception("The server took too long to answer."); }
                catch (HttpRequestException)
                {
                    // .NET only says "the underlying connection was closed": Xray dropped it because the server didn't work
                    throw new Exception("The server did not answer. It may be offline or blocked on your network, or its settings are out of date: try another server, or update the subscription.");
                }
                var ms = sw.ElapsedMilliseconds;
                var d = new Dictionary<string, object> { ["ms"] = ms };
                foreach (var line in body.Split('\n'))
                {
                    var i = line.IndexOf('=');
                    if (i > 0) d[line.Substring(0, i)] = line.Substring(i + 1).Trim();
                }
                return d;
            }
        }

        /// <summary>
        /// SHA-256 of the server's TLS certificate (hex). Xray 26 removed "allowInsecure"; pinning the certificate the
        /// server presents right now is its replacement for servers with self-signed certificates.
        /// </summary>
        static async Task<string> CertPin(string host, int port, string sni)
        {
            if (string.IsNullOrEmpty(host) || port <= 0) throw new Exception("Missing server address");
            using (var tcp = new TcpClient())
            {
                var conn = tcp.ConnectAsync(host, port);
                if (await Task.WhenAny(conn, Task.Delay(6000)) != conn) throw new Exception("Server did not answer on TCP " + port);
                await conn;
                using (var ssl = new SslStream(tcp.GetStream(), false, (s, c, ch, e) => true))
                {
                    var auth = ssl.AuthenticateAsClientAsync(string.IsNullOrEmpty(sni) ? host : sni, null,
                        System.Security.Authentication.SslProtocols.Tls12 | (System.Security.Authentication.SslProtocols)12288, false);
                    if (await Task.WhenAny(auth, Task.Delay(6000)) != auth) throw new Exception("TLS handshake timed out");
                    await auth;
                    var raw = ssl.RemoteCertificate?.GetRawCertData() ?? throw new Exception("Server sent no certificate");
                    using (var sha = SHA256.Create())
                        return BitConverter.ToString(sha.ComputeHash(raw)).Replace("-", "").ToLowerInvariant();
                }
            }
        }

        /// <summary>Is the tunnel answering? A tiny request through it; if that fails, the same without the VPN,
        /// so a stuck tunnel can be told apart from no internet at all.</summary>
        static async Task<object> Health(int port, int directPort, int timeout)
        {
            async Task<long> Try(int p)
            {
                var sw = System.Diagnostics.Stopwatch.StartNew();
                using (var c = Downloader.Client(p))
                {
                    c.Timeout = TimeSpan.FromMilliseconds(Math.Max(2000, timeout));
                    using (var r = await c.GetAsync("https://www.gstatic.com/generate_204", HttpCompletionOption.ResponseHeadersRead))
                        return (int)r.StatusCode < 500 ? sw.ElapsedMilliseconds : -1;
                }
            }
            long ms = -1;
            try { ms = await Try(port); } catch (Exception) { }
            if (ms >= 0) return new Dictionary<string, object> { ["ok"] = true, ["ms"] = ms };
            bool net = false;
            if (directPort > 0) try { net = await Try(directPort) >= 0; } catch (Exception) { }
            return new Dictionary<string, object> { ["ok"] = false, ["internet"] = net };
        }

        static async Task<string> Fetch(string url, int proxyPort)
        {
            if (string.IsNullOrEmpty(url) || !(url.StartsWith("https://") || url.StartsWith("http://"))) throw new Exception("Invalid URL");
            using (var c = Downloader.Client(proxyPort))
            {
                c.Timeout = TimeSpan.FromSeconds(25);
                return await c.GetStringAsync(url);
            }
        }

        /// <summary>A subscription: its body plus the usage and name headers that panels send.</summary>
        static async Task<object> FetchSub(string url, int proxyPort)
        {
            if (string.IsNullOrEmpty(url) || !(url.StartsWith("https://") || url.StartsWith("http://"))) throw new Exception("Invalid URL");
            using (var c = Downloader.Client(proxyPort))
            {
                c.Timeout = TimeSpan.FromSeconds(25);
                using (var r = await c.GetAsync(url))
                {
                    r.EnsureSuccessStatusCode();
                    var d = new Dictionary<string, object> { ["body"] = await r.Content.ReadAsStringAsync() };
                    string H(string name) => r.Headers.TryGetValues(name, out var v) || r.Content.Headers.TryGetValues(name, out v) ? string.Join(";", v) : null;
                    d["userinfo"] = H("subscription-userinfo");
                    d["title"] = H("profile-title");
                    d["interval"] = H("profile-update-interval");
                    d["support"] = H("support-url");
                    return d;
                }
            }
        }

        static object PickFile(string filter, bool text)
        {
            using (var d = new OpenFileDialog { Filter = filter })
            {
                if (d.ShowDialog() != DialogResult.OK) return null;
                var fi = new FileInfo(d.FileName);
                var r = new Dictionary<string, object> { ["path"] = d.FileName, ["name"] = fi.Name };
                if (text && fi.Length < 20_000_000) r["text"] = File.ReadAllText(d.FileName, Encoding.UTF8);
                return r;
            }
        }

        static object SaveFile(string name, string data, string filter)
        {
            using (var d = new SaveFileDialog { FileName = name, Filter = filter })
            {
                if (d.ShowDialog() != DialogResult.OK) return null;
                File.WriteAllText(d.FileName, data, new UTF8Encoding(false));
                return d.FileName;
            }
        }

        // ---------- start with Windows ----------
        const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        const string TaskName = "V2Link Desktop";

        static string Autostart()
        {
            using (var k = Registry.CurrentUser.OpenSubKey(RunKey))
                if (k?.GetValue("V2Link") != null) return "user";
            return SchTasks($"/Query /TN \"{TaskName}\"") == 0 ? "admin" : "";
        }

        static void SetAutostart(bool on, bool admin)
        {
            if (Paths.Alone) return;
            using (var k = Registry.CurrentUser.CreateSubKey(RunKey))
            {
                if (on && !admin) k.SetValue("V2Link", $"\"{Paths.ExePath}\" --minimized");
                else k.DeleteValue("V2Link", false);
            }
            if (Sys.IsAdmin) SchTasks($"/Delete /TN \"{TaskName}\" /F");
            if (on && admin)
            {
                if (!Sys.IsAdmin) throw new Exception("Restart V2Link as administrator to start it elevated with Windows.");
                var r = SchTasks($"/Create /TN \"{TaskName}\" /TR \"\\\"{Paths.ExePath}\\\" --minimized\" /SC ONLOGON /RL HIGHEST /F /DELAY 0000:10");
                if (r != 0) throw new Exception("Could not create the startup task.");
            }
        }

        static int SchTasks(string args)
        {
            try
            {
                var psi = new ProcessStartInfo("schtasks.exe", args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true };
                using (var p = Process.Start(psi)) { p.StandardOutput.ReadToEnd(); p.WaitForExit(10000); return p.ExitCode; }
            }
            catch { return -1; }
        }
    }
}
