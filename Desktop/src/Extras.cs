using System;
using System.Collections;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// How much data each program used, counted by V2Link while it runs. (Windows keeps numbers too, but books everything that goes
    /// through a VPN under the VPN program.) It adds up the socket traffic of every program that is online, a few seconds at a time.
    /// </summary>
    static class DataUse
    {
        static readonly object L = new object(); static Dictionary<string, Dictionary<string, long>> _days; static Timer _timer; static int _busy; static long _saved; static readonly LiveUse.Meter Count = new LiveUse.Meter();
        static string FilePath => Path.Combine(Paths.DataDir, "usage.json");
        static string Day(int back) => DateTime.Today.AddDays(-back).ToString("yyyy-MM-dd");

        public static void Start()
        {
            lock (L)
            {
                if (_timer != null) return; _days = new Dictionary<string, Dictionary<string, long>>();
                try { if (File.Exists(FilePath)) foreach (var d in Json.Obj(File.ReadAllText(FilePath)) ?? new Dictionary<string, object>()) if (string.CompareOrdinal(d.Key, Day(35)) >= 0 && d.Value is Dictionary<string, object> v) _days[d.Key] = v.ToDictionary(x => x.Key, x => Convert.ToInt64(x.Value), StringComparer.OrdinalIgnoreCase); } catch (Exception e) { Log.Error("DataUse.Load", e); }
                _timer = new Timer(_ => { if (Interlocked.Exchange(ref _busy, 1) == 1) return; try { Tick(); } catch (Exception e) { Log.Error("DataUse", e); } finally { _busy = 0; } }, null, 3000, 4000);
            }
        }

        static void Tick()
        {
            var used = Count.Take(LiveUse.Online()); if (used.Count == 0) return;
            lock (L)
            {
                var day = Day(0); if (!_days.TryGetValue(day, out var d)) _days[day] = d = new Dictionary<string, long>(StringComparer.OrdinalIgnoreCase);
                foreach (var u in used) { if (Own.IsMatch(u.Key)) continue; d.TryGetValue(u.Key, out var n); d[u.Key] = n + u.Value.bytes; }
                if (Environment.TickCount - _saved > 60000 || _saved == 0) { _saved = Environment.TickCount; Save(); }
            }
        }
        static readonly Regex Own = new Regex(@"\\(xray|xray-test|v2link[^\\]*)\.exe$", RegexOptions.IgnoreCase); // they carry what the others use
        public static bool IsOwn(string path) => Own.IsMatch(path);
        static void Save() { try { Sys.WriteAtomic(FilePath, Json.Stringify(_days.ToDictionary(x => x.Key, x => (object)x.Value.Where(v => v.Value > 100000).ToDictionary(v => v.Key, v => (object)v.Value)))); } catch (Exception e) { Log.Error("DataUse.Save", e); } }
        public static void Stop() { lock (L) { if (_timer == null) return; _timer.Dispose(); _timer = null; Save(); } }

        /// <summary>{ since, rows: [{ path, name, bytes, days: [oldest … today] }] } for today (1) or the last days.</summary>
        public static Dictionary<string, object> Get(int days)
        {
            days = Math.Max(1, Math.Min(31, days)); var keys = Enumerable.Range(0, days).Select(i => Day(days - 1 - i)).ToArray();
            lock (L)
            {
                var sum = new Dictionary<string, long[]>(StringComparer.OrdinalIgnoreCase);
                for (int i = 0; i < days; i++) if (_days != null && _days.TryGetValue(keys[i], out var d)) foreach (var x in d) { if (!sum.TryGetValue(x.Key, out var r)) sum[x.Key] = r = new long[days]; r[i] += x.Value; }
                return new Dictionary<string, object> { ["since"] = _days == null || _days.Count == 0 ? null : _days.Keys.Min(), ["rows"] = sum.OrderByDescending(x => x.Value.Sum()).Take(200).Select(x => (object)new Dictionary<string, object> { ["path"] = x.Key, ["name"] = File.Exists(x.Key) ? Guard.NameOf(x.Key) : Path.GetFileNameWithoutExtension(x.Key), ["bytes"] = x.Value.Sum(), ["days"] = x.Value }).ToArray() };
            }
        }
    }

    /// <summary>Small network tools: ping, the route to a host, devices on the home network, the names of the networks this PC is on, the clock.</summary>
    static class NetTools
    {
        static (IPAddress ip, string id) Me() { int i = Links.MainIndex(); var l = Links.All().FirstOrDefault(x => x.Index == i) ?? throw new Exception("No internet connection."); return (IPAddress.Parse(l.Ip), l.Id); }
        static async Task<IPAddress> Find(string host)
        {
            host = (host ?? "").Trim(); if (IPAddress.TryParse(host, out var ip)) return ip; var t = Dns.GetHostAddressesAsync(host); if (await Task.WhenAny(t, Task.Delay(4000)) != t) throw new Exception("The name was not found.");
            try { return (await t).FirstOrDefault(a => a.AddressFamily == AddressFamily.InterNetwork) ?? throw new Exception("This name has no IPv4 address."); } catch (SocketException) { throw new Exception("The name was not found."); }
        }

        /// <summary>One ping over the main connection, without the VPN. Hosts that ignore pings are asked for a connection on port 443 instead.</summary>
        public static async Task<Dictionary<string, object>> Ping(string host, bool tcp)
        {
            var to = await Find(host); var me = Me().ip; var r = new Dictionary<string, object> { ["ip"] = to.ToString(), ["ms"] = null, ["tcp"] = tcp };
            if (!tcp) { var e = await Task.Run(() => Links.Ping(me, to, 1800)); if (e.Ok) r["ms"] = e.Ms; return r; }
            var sw = Stopwatch.StartNew(); using (var s = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp))
            {
                Links.Pin(s, Links.MainIndex()); var c = Task.Factory.FromAsync(s.BeginConnect(to, 443, null, null), s.EndConnect);
                if (await Task.WhenAny(c, Task.Delay(1800)) == c) try { await c; r["ms"] = (int)sw.ElapsedMilliseconds; } catch (SocketException e) { if (e.SocketErrorCode == SocketError.ConnectionRefused) r["ms"] = (int)sw.ElapsedMilliseconds; } else _ = c.ContinueWith(x => x.Exception);
            }
            return r;
        }

        /// <summary>Every router on the way: all distances at once, three packets each.</summary>
        public static async Task<Dictionary<string, object>> Trace(string host)
        {
            var to = await Find(host); var me = Me().ip; var hops = new List<Links.Echo>[31];
            using (var gate = new SemaphoreSlim(45)) await Task.WhenAll(Enumerable.Range(1, 30).SelectMany(t => Enumerable.Range(0, 3).Select(async k => { await gate.WaitAsync(); try { var e = await Links.PingAsync(me, to, 1500, 32, false, t); lock (hops) (hops[t] = hops[t] ?? new List<Links.Echo>()).Add(e); } finally { gate.Release(); } })));
            var rows = new List<object>(); int last = Enumerable.Range(1, 30).FirstOrDefault(t => hops[t].Any(h => h.Ok)); if (last == 0) last = Enumerable.Range(1, 30).LastOrDefault(t => hops[t].Any(h => h.From != null && h.Status == 11013));
            IPAddress At(int t) => hops[t].Where(h => h.Ok || h.Status == 11013).Select(h => h.From).FirstOrDefault(x => x != null);
            var names = Enumerable.Range(1, last).Select(t => At(t)).Where(x => x != null).Distinct().ToDictionary(x => x, x => Dns.GetHostEntryAsync(x)); await Task.WhenAny(Task.WhenAll(names.Values), Task.Delay(1500)); foreach (var n in names.Values) _ = n.ContinueWith(x => x.Exception);
            for (int t = 1; t <= last; t++)
            {
                var ok = hops[t].Where(h => h.Ok || h.Status == 11013).ToList(); var ip = At(t); string name = ip != null && names[ip].Status == TaskStatus.RanToCompletion ? names[ip].Result.HostName : null; if (name == ip?.ToString()) name = null;
                rows.Add(new Dictionary<string, object> { ["n"] = t, ["ip"] = ip?.ToString(), ["name"] = name, ["cc"] = ip == null ? "" : GeoIp.Lookup(ip), ["ms"] = ok.Count > 0 ? (object)ok.Min(h => h.Ms) : null, ["lost"] = 3 - ok.Count });
            }
            return new Dictionary<string, object> { ["ip"] = to.ToString(), ["reached"] = last > 0 && hops[last].Any(h => h.Ok), ["hops"] = rows };
        }

        // ---------- devices ----------
        [DllImport("iphlpapi.dll")] static extern int GetIpNetTable(IntPtr table, ref int size, bool sort);
        static readonly (int port, string what)[] Signs = { (62078, "iPhone or iPad"), (8009, "Chromecast or Android TV"), (9100, "Printer"), (631, "Printer"), (554, "Camera"), (445, "Windows PC or storage"), (3389, "Windows PC"), (548, "Mac or storage"), (22, "Linux device"), (1400, "Speaker"), (5555, "Android device"), (80, "Device with a web page"), (443, "Device with a web page") };

        public static async Task<object[]> Devices(string link, Action<int> progress)
        {
            var on = Links.All(); var pick = on.FirstOrDefault(l => l.Id == link) ?? on.FirstOrDefault(l => l.Kind == "cable" || l.Kind == "wifi") ?? on.FirstOrDefault() ?? throw new Exception("No network."); var me = IPAddress.Parse(pick.Ip); var id = pick.Id; var nic = NetworkInterface.GetAllNetworkInterfaces().First(n => n.Id == id).GetIPProperties(); var mask = nic.UnicastAddresses.First(a => a.Address.Equals(me)).IPv4Mask; var gw = nic.GatewayAddresses.Select(g => g.Address).First(a => a.AddressFamily == AddressFamily.InterNetwork);
            uint Num(IPAddress a) { var b = a.GetAddressBytes(); return (uint)(b[0] << 24 | b[1] << 16 | b[2] << 8 | b[3]); } IPAddress Ip(uint n) => new IPAddress(new[] { (byte)(n >> 24), (byte)(n >> 16), (byte)(n >> 8), (byte)n });
            uint m = Num(mask) | 0xffffff00, net = Num(me) & m; int card = pick.Index, total = (int)~m - 1; var found = new List<Dictionary<string, object>>(); // at most the 254 neighbours around this PC
            // a packet to each address makes Windows ask who has it; whoever answers appears in its table
            using (var u = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp))
            {
                Links.Pin(u, card); u.Bind(new IPEndPoint(me, 0));
                for (int round = 0; round < 2; round++) { for (int i = 1; i <= total; i++) { try { u.SendTo(new byte[1], new IPEndPoint(Ip(net + (uint)i), 137)); } catch (SocketException) { } if (i % 32 == 0) { await Task.Delay(40); progress?.Invoke((round * total + i) * 60 / (2 * total)); } } await Task.Delay(700); }
            }
            int size = 0; GetIpNetTable(IntPtr.Zero, ref size, true); var t0 = Marshal.AllocHGlobal(size += 4096);
            try
            {
                if (GetIpNetTable(t0, ref size, true) == 0)
                    for (int i = 0, n = Marshal.ReadInt32(t0); i < n; i++)
                    {
                        var row = t0 + 4 + i * 24; if (Marshal.ReadInt32(row) != card || Marshal.ReadInt32(row, 4) != 6 || Marshal.ReadInt32(row, 20) == 2) continue;
                        var ip = new IPAddress(BitConverter.GetBytes(Marshal.ReadInt32(row, 16))); var mac = new byte[6]; Marshal.Copy(row + 8, mac, 0, 6); uint k = Num(ip); if ((k & m) != net || k == net + ~m || mac.All(x => x == 0) || mac.All(x => x == 255)) continue;
                        found.Add(new Dictionary<string, object> { ["ip"] = ip.ToString(), ["mac"] = string.Join(":", mac.Select(x => x.ToString("X2"))), ["me"] = false, ["router"] = ip.Equals(gw), ["hidden"] = (mac[0] & 2) != 0, ["order"] = (int)(k - net) });
                    }
            }
            finally { Marshal.FreeHGlobal(t0); }
            found.Add(new Dictionary<string, object> { ["ip"] = me.ToString(), ["mac"] = "", ["me"] = true, ["router"] = false, ["hidden"] = false, ["order"] = (int)(Num(me) - net), ["name"] = Environment.MachineName }); progress?.Invoke(70);
            await Task.WhenAll(found.Select(async d =>
            {
                var ip = IPAddress.Parse((string)d["ip"]); if ((bool)d["me"]) { d["kind"] = "This PC"; return; } var name = Dns.GetHostEntryAsync(ip); if (await Task.WhenAny(name, Task.Delay(1500)) == name && name.Status == TaskStatus.RanToCompletion) d["name"] = name.Result.HostName; else _ = name.ContinueWith(x => x.Exception);
                var open = await Task.WhenAll(Signs.Select(async s => { using (var c = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp)) { try { Links.Pin(c, card); } catch { } var t = Task.Factory.FromAsync(c.BeginConnect(ip, s.port, null, null), c.EndConnect); if (await Task.WhenAny(t, Task.Delay(700)) == t && t.Status == TaskStatus.RanToCompletion) return s; _ = t.ContinueWith(x => x.Exception); return (0, null); } }));
                d["kind"] = (bool)d["router"] ? "Router" : open.Select(o => o.Item2).FirstOrDefault(x => x != null) ?? ((bool)d["hidden"] ? "Phone or tablet" : "Device"); d["ports"] = open.Where(o => o.Item1 > 0).Select(o => o.Item1).Distinct().ToArray();
            }));
            return found.OrderBy(d => (int)d["order"]).Cast<object>().ToArray();
        }

        // ---------- which networks ----------
        /// <summary>[{ id, name, known }]: the networks Windows says this PC is on, for "connect on networks I don't know".</summary>
        public static object[] Networks()
        {
            var res = new List<object>();
            try
            {
                dynamic nlm = Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("DCB00C01-570F-4A9B-8D69-199FDBA5723B")));
                foreach (dynamic n in (IEnumerable)nlm.GetNetworks(1)) { string name = (string)n.GetName(); if (name == "V2Link" || name == "V2Link Network" || name.StartsWith("Tailscale", StringComparison.OrdinalIgnoreCase)) continue; res.Add(new Dictionary<string, object> { ["name"] = name, ["private"] = Convert.ToInt32(n.GetCategory()) != 0 }); }
            }
            catch (Exception e) { Log.Error("Networks", e); }
            return res.ToArray();
        }

        /// <summary>How far this PC's clock is off, in seconds. Encrypted connections fail when it is more than a minute or two.</summary>
        public static async Task<object> Clock(int proxyPort)
        {
            using (var h = new HttpClientHandler { UseProxy = proxyPort > 0, Proxy = proxyPort > 0 ? new WebProxy("127.0.0.1", proxyPort) : null, AllowAutoRedirect = false }) using (var c = new HttpClient(h) { Timeout = TimeSpan.FromSeconds(8) })
                foreach (var url in new[] { "http://www.gstatic.com/generate_204", "http://cp.cloudflare.com/generate_204" })
                    try { var t0 = DateTimeOffset.UtcNow; var r = await c.GetAsync(url); var t1 = DateTimeOffset.UtcNow; if (r.Headers.Date is DateTimeOffset d) return (int)Math.Round((t0 + TimeSpan.FromTicks((t1 - t0).Ticks / 2) - d).TotalSeconds); } catch (Exception) { }
            return null;
        }

        /// <summary>Is there a way out with IPv6 that doesn't go through the VPN?</summary>
        public static async Task<bool> SixOut()
        {
            using (var s = new Socket(AddressFamily.InterNetworkV6, SocketType.Stream, ProtocolType.Tcp))
                try { var c = Task.Factory.FromAsync(s.BeginConnect(IPAddress.Parse("2606:4700:4700::1111"), 443, null, null), s.EndConnect); if (await Task.WhenAny(c, Task.Delay(3000)) != c) { _ = c.ContinueWith(x => x.Exception); return false; } await c; return !(s.LocalEndPoint is IPEndPoint l) || !l.Address.ToString().StartsWith("fdfe:dcba:9876"); } catch (Exception) { return false; }
        }
    }
}
