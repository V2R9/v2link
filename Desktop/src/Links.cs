using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Management;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Security;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Authentication;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>
    /// The internet connections of this PC (home cable, Wi-Fi, a phone on USB...): which there are, how good each one is right
    /// now, and which one Windows uses first. Every measurement is pinned to its network card, so it is right even while V2Link's
    /// own adapter (TUN) takes all other traffic.
    /// </summary>
    static class Links
    {
        public sealed class Link
        {
            public string Id, Name, Kind, Desc, Ip, Gateway, Ssid; public int Index, Mtu, Signal = -1, Channel; public long Rate, Rx, Tx;
        }

        static readonly string[] NotReal = { "V2Link", "Wintun", "WireGuard", "TAP-", "Tailscale", "ZeroTier", "OpenVPN", "Radmin", "Hamachi", "Hyper-V", "VMware", "VirtualBox", "vEthernet", "Npcap", "Fortinet", "Cisco AnyConnect" };
        static string FilePath => Path.Combine(Paths.DataDir, "links.json");

        // ---------- which connections there are ----------
        /// <summary>Kept for a second and a half: listing the cards is slow on a busy PC, and several parts ask at the same time.</summary>
        public static List<Link> All()
        {
            lock (Cache) { if (_list == null || Environment.TickCount - _listAt > 1500) { _list = Read(); _listAt = Environment.TickCount; } return _list.ToList(); }
        }
        static List<Link> _list; static int _listAt; static readonly object Cache = new object();

        [DllImport("iphlpapi.dll")] static extern int GetAdaptersAddresses(int family, int flags, IntPtr reserved, IntPtr buffer, ref int size);
        [DllImport("iphlpapi.dll")] static extern int GetIfEntry2(IntPtr row);

        /// <summary>
        /// The cards with a way to the internet, asked from Windows directly. .NET's own list also collects DNS and DHCP settings
        /// each time and takes two hundred times as long; asked every few seconds, that alone was most of V2Link's CPU time.
        /// </summary>
        static List<Link> Read()
        {
            var res = new List<Link>(); int size = 40000; var buf = Marshal.AllocHGlobal(size); var row = Marshal.AllocHGlobal(1360);
            try
            {
                int e = 111; for (int k = 0; k < 3 && e == 111; k++) { e = GetAdaptersAddresses(2 /*IPv4*/, 0x80 | 2 | 4 | 8 /*gateways; no anycast, multicast, DNS*/, IntPtr.Zero, buf, ref size); if (e == 111) buf = Marshal.ReAllocHGlobal(buf, (IntPtr)size); }
                if (e != 0) return res;
                IPAddress First(IntPtr at, Func<IPAddress, bool> good) { for (; at != IntPtr.Zero; at = Marshal.ReadIntPtr(at, 8)) { var a = Marshal.ReadIntPtr(at, 16); if (a == IntPtr.Zero || Marshal.ReadInt16(a) != 2) continue; var ip = new IPAddress((uint)Marshal.ReadInt32(a, 4)); if (good(ip)) return ip; } return null; }
                for (var n = buf; n != IntPtr.Zero; n = Marshal.ReadIntPtr(n, 8))
                {
                    try
                    {
                        int type = Marshal.ReadInt32(n, 100); if (Marshal.ReadInt32(n, 104) != 1 /*up*/ || type == 24 /*loopback*/ || type == 131 /*tunnel*/) continue;
                        string name = Marshal.PtrToStringUni(Marshal.ReadIntPtr(n, 72)) ?? "", desc = Marshal.PtrToStringUni(Marshal.ReadIntPtr(n, 64)) ?? ""; if (NotReal.Any(x => desc.IndexOf(x, StringComparison.OrdinalIgnoreCase) >= 0 || name.IndexOf(x, StringComparison.OrdinalIgnoreCase) >= 0)) continue;
                        var gw = First(Marshal.ReadIntPtr(n, 208), a => !a.Equals(IPAddress.Any)); if (gw == null) continue; var ip = First(Marshal.ReadIntPtr(n, 24), a => !a.ToString().StartsWith("169.254.")); if (ip == null) continue;
                        var l = new Link { Id = Marshal.PtrToStringAnsi(Marshal.ReadIntPtr(n, 16)), Name = name, Desc = desc, Ip = ip.ToString(), Gateway = gw.ToString(), Index = Marshal.ReadInt32(n, 4), Mtu = Marshal.ReadInt32(n, 96), Rate = Marshal.ReadInt64(n, 192) };
                        for (int k = 0; k < 1360; k += 8) Marshal.WriteInt64(row, k, 0); Marshal.WriteInt32(row, 8, l.Index); if (GetIfEntry2(row) == 0) { l.Rx = Marshal.ReadInt64(row, 1208); l.Tx = Marshal.ReadInt64(row, 1280); }
                        l.Kind = Regex.IsMatch(desc, "Remote NDIS|RNDIS|Apple Mobile Device|iPhone", RegexOptions.IgnoreCase) ? "phone"
                            : Regex.IsMatch(desc, "Bluetooth", RegexOptions.IgnoreCase) ? "bluetooth"
                            : type == 243 || type == 244 ? "mobile"
                            : type == 71 ? (Regex.IsMatch(l.Gateway, @"^(172\.20\.10\.1|192\.168\.4[39]\.1|192\.168\.137\.1)$") ? "hotspot" : "wifi") : "cable";
                        if (type == 71) Wifi.Fill(l);
                        res.Add(l);
                    }
                    catch (Exception x) { Log.Error("Links.All", x); }
                }
            }
            finally { Marshal.FreeHGlobal(buf); Marshal.FreeHGlobal(row); }
            return res.OrderBy(l => l.Index).ToList();
        }

        static Link Find(string id) => All().FirstOrDefault(l => string.Equals(l.Id, id, StringComparison.OrdinalIgnoreCase)) ?? throw new Exception("This connection is gone.");

        public static Dictionary<string, object> State()
        {
            var links = All(); var metric = Metrics();
            var first = links.OrderBy(l => metric.TryGetValue(l.Index, out var m) ? m : 9999).FirstOrDefault();
            return new Dictionary<string, object>
            {
                ["admin"] = Sys.IsAdmin, ["first"] = first?.Id, ["changed"] = Saved().Count > 0,
                ["links"] = links.Select(l =>
                {
                    Watch.Stats.TryGetValue(l.Id, out var w);
                    return (object)new Dictionary<string, object>
                    {
                        ["id"] = l.Id, ["name"] = l.Name, ["kind"] = l.Kind, ["desc"] = l.Desc, ["ip"] = l.Ip, ["gateway"] = l.Gateway, ["mtu"] = l.Mtu, ["rate"] = l.Rate, ["rx"] = l.Rx, ["tx"] = l.Tx,
                        ["ssid"] = l.Ssid, ["signal"] = l.Signal, ["channel"] = l.Channel, ["metric"] = metric.TryGetValue(l.Index, out var m) ? m : 0, ["metered"] = IsMetered(l.Id),
                        ["up"] = w == null || w.Up, ["ms"] = w?.Ms, ["loss"] = w?.Loss, ["jitter"] = w?.Jitter, ["refused"] = w?.Refused, ["n"] = w?.Count ?? 0,
                    };
                }).ToArray(),
            };
        }

        [DllImport("iphlpapi.dll")] static extern int GetIpInterfaceEntry(IntPtr row);
        /// <summary>The number by which Windows orders its connections: the lowest goes first.</summary>
        static Dictionary<int, int> Metrics()
        {
            var res = new Dictionary<int, int>(); var row = Marshal.AllocHGlobal(256); // MIB_IPINTERFACE_ROW, 168 bytes
            try
            {
                foreach (var l in All())
                {
                    for (int i = 0; i < 256; i += 8) Marshal.WriteInt64(row, i, 0); Marshal.WriteInt16(row, 2); Marshal.WriteInt32(row, 16, l.Index); // IPv4, this card
                    if (GetIpInterfaceEntry(row) == 0) res[l.Index] = Marshal.ReadInt32(row, 148);
                }
            }
            finally { Marshal.FreeHGlobal(row); }
            return res;
        }

        [DllImport("iphlpapi.dll")] static extern int SetIpInterfaceEntry(IntPtr row);
        /// <summary>
        /// Order, packet size and no wait for "does anybody else have this address?", for one adapter of V2Link's own, by name.
        /// With metric = 0 nothing is changed. Returns the packet size Windows uses now, or 0 when it can't be read.
        /// </summary>
        public static int Shape(string name, int metric, int mtu)
        {
            var row = Marshal.AllocHGlobal(256);
            try
            {
                int index = NetworkInterface.GetAllNetworkInterfaces().First(x => x.Name == name).GetIPProperties().GetIPv4Properties().Index;
                bool Read() { for (int i = 0; i < 256; i += 8) Marshal.WriteInt64(row, i, 0); Marshal.WriteInt16(row, 2); Marshal.WriteInt32(row, 16, index); return GetIpInterfaceEntry(row) == 0; }
                if (!Read()) return 0;
                if (metric > 0)
                {
                    Marshal.WriteByte(row, 44, 0); Marshal.WriteInt32(row, 56, 0); Marshal.WriteInt32(row, 144, 0); Marshal.WriteInt32(row, 148, metric); Marshal.WriteInt32(row, 152, mtu); // UseAutomaticMetric, DadTransmits, SitePrefixLength, Metric, NlMtu
                    int e = SetIpInterfaceEntry(row); if (e != 0) { Log.Write($"Adapter settings: error {e}"); return 0; } if (!Read()) return 0;
                }
                return Marshal.ReadInt32(row, 152);
            }
            catch (Exception e) { Log.Error("Links.Shape", e); return 0; }
            finally { Marshal.FreeHGlobal(row); }
        }

        // ---------- pinned to one card ----------
        /// <summary>Makes a socket leave through this card, whatever the routing table says (IP_UNICAST_IF).</summary>
        public static void Pin(Socket s, int index)
        {
            if (s.AddressFamily == AddressFamily.InterNetwork) s.SetSocketOption(SocketOptionLevel.IP, (SocketOptionName)31, IPAddress.HostToNetworkOrder(index));
            else s.SetSocketOption(SocketOptionLevel.IPv6, (SocketOptionName)31, index);
        }

        /// <summary>The card V2Link's own direct sockets should use: the main one if the user chose it, otherwise the one Windows prefers.</summary>
        public static int MainIndex() { lock (Metric) { if (_mainAt == 0 || Environment.TickCount - _mainAt > 8000) { _mainIndex = FindMain(); _mainAt = Environment.TickCount | 1; } return _mainIndex; } }
        static int _mainIndex, _mainAt; static readonly object Metric = new object();
        static int FindMain()
        {
            var links = All(); if (links.Count == 0) return 0;
            var main = links.FirstOrDefault(l => string.Equals(l.Id, _main, StringComparison.OrdinalIgnoreCase)); if (main != null) return main.Index;
            if (links.Count == 1) return links[0].Index;
            var m = Metrics(); return links.OrderBy(l => m.TryGetValue(l.Index, out var x) ? x : 9999).First().Index;
        }
        static string _main = "";
        public static void SetMain(string id) { _main = id ?? ""; _mainAt = 0; }

        static async Task<Socket> Connect(Link l, IPAddress ip, int port, int timeout, CancellationToken ct)
        {
            var s = new Socket(AddressFamily.InterNetwork, SocketType.Stream, ProtocolType.Tcp) { NoDelay = true };
            try
            {
                Pin(s, l.Index);
                var c = Task.Factory.FromAsync(s.BeginConnect(ip, port, null, null), s.EndConnect);
                if (await Task.WhenAny(c, Task.Delay(timeout, ct)) != c) { _ = c.ContinueWith(t => t.Exception); s.Dispose(); throw new TimeoutException("no answer"); }
                await c; return s;
            }
            catch { s.Dispose(); throw; }
        }

        static async Task<Stream> Tls(Link l, IPAddress ip, string host, CancellationToken ct)
        {
            var s = await Connect(l, ip, 443, 5000, ct); s.ReceiveTimeout = s.SendTimeout = 8000;
            var t = new SslStream(new NetworkStream(s, true)); var h = t.AuthenticateAsClientAsync(host, null, SslProtocols.Tls12, false);
            if (await Task.WhenAny(h, Task.Delay(8000, ct)) != h) { _ = h.ContinueWith(x => x.Exception); t.Dispose(); throw new TimeoutException("no answer"); }
            await h; return t;
        }

        /// <summary>An address for a name, asked through this card. A filtered answer (10.10.34.x) is replaced by one from encrypted DNS.</summary>
        static async Task<IPAddress> Resolve(Link l, string host, CancellationToken ct)
        {
            bool Good(IPAddress a) => a.AddressFamily == AddressFamily.InterNetwork && !Regex.IsMatch(a.ToString(), @"^(10|127|0|192\.168|172\.(1[6-9]|2\d|3[01]))\.");
            try { var look = Dns.GetHostAddressesAsync(host); if (await Task.WhenAny(look, Task.Delay(3000, ct)) == look) { var a = (await look).FirstOrDefault(Good); if (a != null) return a; } } catch (SocketException) { }
            foreach (var dns in new[] { "1.1.1.1", "1.0.0.1", "8.8.8.8" })
                try
                {
                    using (var t = await Tls(l, IPAddress.Parse(dns), dns == "8.8.8.8" ? "dns.google" : "cloudflare-dns.com", ct))
                    {
                        var h = dns == "8.8.8.8" ? "dns.google" : "cloudflare-dns.com"; var path = dns == "8.8.8.8" ? "/resolve" : "/dns-query";
                        var q = Encoding.ASCII.GetBytes($"GET {path}?name={host}&type=A HTTP/1.1\r\nHost: {h}\r\nAccept: application/dns-json\r\nConnection: close\r\n\r\n"); await t.WriteAsync(q, 0, q.Length, ct);
                        using (var r = new StreamReader(t)) { var text = await r.ReadToEndAsync(); foreach (Match m in Regex.Matches(text, "\"data\"\\s*:\\s*\"([0-9.]+)\"")) if (IPAddress.TryParse(m.Groups[1].Value, out var a) && Good(a)) return a; }
                    }
                }
                catch (Exception e) when (!(e is OperationCanceledException)) { }
            throw new Exception($"The name {host} could not be looked up on this connection.");
        }

        // ---------- ping from one card ----------
        [DllImport("iphlpapi.dll")] static extern IntPtr IcmpCreateFile();
        [DllImport("iphlpapi.dll")] static extern bool IcmpCloseHandle(IntPtr h);
        [DllImport("iphlpapi.dll", SetLastError = true)] static extern int IcmpSendEcho2Ex(IntPtr h, IntPtr ev, IntPtr apc, IntPtr ctx, uint from, uint to, byte[] data, short size, ref Options opt, byte[] reply, int replySize, int timeout);
        [StructLayout(LayoutKind.Sequential)] struct Options { public byte Ttl, Tos, Flags, Size; public IntPtr Data; }

        public struct Echo { public bool Ok; public int Ms, Status; public IPAddress From; }
        /// <summary>One ping that leaves through the card owning the address "from". noFragment: the packet may not be cut (to find the largest size).</summary>
        public static Echo Ping(IPAddress from, IPAddress to, int timeout = 1500, int size = 32, bool noFragment = false, int ttl = 128)
        {
            var h = IcmpCreateFile();
            try
            {
                var o = new Options { Ttl = (byte)ttl, Flags = (byte)(noFragment ? 2 : 0) }; var reply = new byte[64 + size + 64];
                int n = IcmpSendEcho2Ex(h, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, BitConverter.ToUInt32(from.GetAddressBytes(), 0), BitConverter.ToUInt32(to.GetAddressBytes(), 0), new byte[size], (short)size, ref o, reply, reply.Length, timeout);
                if (n == 0) return new Echo { Status = Marshal.GetLastWin32Error() };
                int st = BitConverter.ToInt32(reply, 4); return new Echo { Ok = st == 0, Status = st, Ms = BitConverter.ToInt32(reply, 8), From = new IPAddress(BitConverter.ToUInt32(reply, 0)) };
            }
            finally { IcmpCloseHandle(h); }
        }

        /// <summary>The same on a thread of its own: many pings at once must not wait for the thread pool.</summary>
        public static Task<Echo> PingAsync(IPAddress from, IPAddress to, int timeout = 1500, int size = 32, bool noFragment = false, int ttl = 128) => Task.Factory.StartNew(() => Ping(from, to, timeout, size, noFragment, ttl), CancellationToken.None, TaskCreationOptions.LongRunning, TaskScheduler.Default);

        static readonly IPAddress[] Far = { IPAddress.Parse("1.1.1.1"), IPAddress.Parse("8.8.8.8"), IPAddress.Parse("9.9.9.9") };
        static Dictionary<string, object> Sum(List<Echo> r)
        {
            var ok = r.Where(x => x.Ok).Select(x => x.Ms).ToList(); var s = ok.OrderBy(x => x).ToList();
            return new Dictionary<string, object> { ["ms"] = s.Count > 0 ? (object)s[s.Count / 2] : null, ["loss"] = r.Count == 0 ? 0 : (int)Math.Round(100.0 * (r.Count - s.Count) / r.Count), ["jitter"] = ok.Count > 1 ? (int)Math.Round(ok.Zip(ok.Skip(1), (a, b) => Math.Abs(a - b)).Average()) : 0 };
        }

        /// <summary>Router, internet and new connections, all through this one card.</summary>
        public static async Task<Dictionary<string, object>> Quality(string id, int count)
        {
            var l = Find(id); var me = IPAddress.Parse(l.Ip); count = Math.Max(4, Math.Min(40, count));
            var far = Task.Run(async () => { var r = new List<Task<Echo>>(); for (int i = 0; i < count; i++) { var to = Far[i % Far.Length]; r.Add(Task.Run(() => Ping(me, to))); await Task.Delay(120); } return (await Task.WhenAll(r)).ToList(); });
            var near = Task.Run(async () => { var r = new List<Echo>(); for (int i = 0; i < 8; i++) { r.Add(Ping(me, IPAddress.Parse(l.Gateway), 1000)); await Task.Delay(100); } return r; });
            var tcp = Task.WhenAll(Enumerable.Range(0, 8).Select(async i =>
            {
                await Task.Delay(i * 200); var sw = Stopwatch.StartNew();
                try { using (await Connect(l, Far[i % 2], 443, 3000, CancellationToken.None)) return new Echo { Ok = true, Ms = (int)sw.ElapsedMilliseconds }; } catch (Exception) { return new Echo(); }
            }));
            await Task.WhenAll(far, near, tcp);
            return new Dictionary<string, object> { ["net"] = Sum(far.Result), ["router"] = Sum(near.Result), ["tcp"] = Sum(tcp.Result.ToList()) };
        }

        // ---------- speed of one card ----------
        /// <summary>Several downloads (or uploads) at once through this card, with the ping under load. limit: most bytes to use, for mobile data.</summary>
        public static async Task<Dictionary<string, object>> Speed(string id, string kind, int seconds, long limit, Action<Dictionary<string, object>> report)
        {
            const string host = "speed.cloudflare.com"; var l = Find(id); var me = IPAddress.Parse(l.Ip); seconds = Math.Max(3, Math.Min(15, seconds)); if (limit <= 0) limit = 10000000;
            using (var cts = new CancellationTokenSource(seconds * 1000 + 9000))
            {
                var ip = await Resolve(l, host, cts.Token); long total = 0, warm = 0; var clock = new Stopwatch(); double warmAt = 0; string error = null; var stop = new CancellationTokenSource();
                async Task One()
                {
                    try
                    {
                        using (var t = await Tls(l, ip, host, cts.Token))
                        {
                            lock (clock) if (!clock.IsRunning) clock.Start();
                            var buf = new byte[65536]; long part = limit / 4;
                            if (kind == "up")
                            {
                                new Random().NextBytes(buf); var head = Encoding.ASCII.GetBytes($"POST /__up HTTP/1.1\r\nHost: {host}\r\nContent-Length: {part}\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"); await t.WriteAsync(head, 0, head.Length, stop.Token);
                                for (long sent = 0; sent < part && !stop.IsCancellationRequested;) { int n = (int)Math.Min(16384, part - sent); await t.WriteAsync(buf, 0, n, stop.Token); sent += n; Interlocked.Add(ref total, n); }
                            }
                            else
                            {
                                var ask = Encoding.ASCII.GetBytes($"GET /__down?bytes={part} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"); await t.WriteAsync(ask, 0, ask.Length, stop.Token);
                                while (!stop.IsCancellationRequested) { int n = await t.ReadAsync(buf, 0, buf.Length); if (n <= 0) break; Interlocked.Add(ref total, n); }
                            }
                        }
                    }
                    catch (Exception e) when (stop.IsCancellationRequested) { _ = e; }
                    catch (Exception e) { error = (e.InnerException ?? e).Message; }
                }
                var idle = new List<Echo>(); for (int i = 0; i < 3; i++) idle.Add(Ping(me, Far[i], 1200));
                var work = Enumerable.Range(0, 4).Select(_ => Task.Run(One)).ToArray(); var all = Task.WhenAll(work); var load = new List<Task<Echo>>(); int k = 0;
                while (!all.IsCompleted)
                {
                    await Task.WhenAny(all, Task.Delay(250)); double at = clock.Elapsed.TotalSeconds;
                    if (at > .8 && warm == 0) { warm = Math.Max(1, Interlocked.Read(ref total)); warmAt = at; }
                    if (at > .5) { var to = Far[k++ % 2]; load.Add(Task.Run(() => Ping(me, to, 2500))); }
                    if (at > 0) report?.Invoke(new Dictionary<string, object> { ["id"] = id, ["kind"] = kind, ["mbps"] = Mbps(total, at), ["p"] = Math.Min(1, at / seconds) });
                    if (at >= seconds || cts.IsCancellationRequested) { stop.Cancel(); if (at >= seconds + 2 || cts.IsCancellationRequested) break; }
                }
                clock.Stop(); double t2 = clock.Elapsed.TotalSeconds; var bytes = Interlocked.Read(ref total);
                if (bytes < 20000) throw new Exception(error ?? "Nothing came through on this connection.");
                var pings = (await Task.WhenAll(load)).ToList(); var a = Sum(idle); var b = Sum(pings);
                return new Dictionary<string, object> { ["mbps"] = warm > 1 && t2 - warmAt > .6 ? Mbps(bytes - warm, t2 - warmAt) : Mbps(bytes, t2), ["bytes"] = bytes, ["idle"] = a["ms"], ["loaded"] = b["ms"], ["loadedLoss"] = b["loss"] };
            }
        }
        static double Mbps(long bytes, double s) => s <= 0 ? 0 : Math.Round(bytes * 8 / s / 1e6, 1);

        /// <summary>The largest packet that gets through this connection in one piece.</summary>
        public static Dictionary<string, object> PathMtu(string id)
        {
            var l = Find(id); var me = IPAddress.Parse(l.Ip); IPAddress to = Far.FirstOrDefault(f => Ping(me, f, 1500, 32, true).Ok || Ping(me, f, 1500, 32, true).Ok) ?? throw new Exception("This connection doesn't answer pings, so its packet size can't be measured.");
            bool Fits(int mtu) { for (int i = 0; i < 3; i++) { var e = Ping(me, to, 1500, mtu - 28, true); if (e.Ok) return true; if (e.Status == 11009 || e.Status == 11010 && i == 2) return false; } return false; } // 11009: too big
            int lo = 1280, hi = Math.Min(1500, Math.Max(1280, l.Mtu)); if (Fits(hi)) lo = hi; else { if (!Fits(lo)) lo = 1200; while (hi - lo > 1) { int mid = (lo + hi) / 2; if (Fits(mid)) lo = mid; else hi = mid; } }
            return new Dictionary<string, object> { ["mtu"] = lo, ["card"] = l.Mtu, ["index"] = l.Index };
        }

        // ---------- what Windows uses first, packet size, metered: all of it can be undone ----------
        static Dictionary<string, object> Saved() { try { return File.Exists(FilePath) ? Json.Obj(File.ReadAllText(FilePath)) ?? new Dictionary<string, object>() : new Dictionary<string, object>(); } catch { return new Dictionary<string, object>(); } }
        static void Remember(string key, object old) { var d = Saved(); if (d.ContainsKey(key)) return; d[key] = old; Sys.WriteAtomic(FilePath, Json.Stringify(d)); }
        static void Forget(string key) { var d = Saved(); if (!d.Remove(key)) return; if (d.Count == 0) try { File.Delete(FilePath); } catch { } else Sys.WriteAtomic(FilePath, Json.Stringify(d)); }
        static void NeedAdmin() { if (!Sys.IsAdmin) throw new Exception("This needs administrator rights."); }
        static int Netsh(string args) { using (var p = Process.Start(new ProcessStartInfo("netsh.exe", args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true })) { p.StandardOutput.ReadToEnd(); p.WaitForExit(8000); return p.ExitCode; } }
        static object OwnMetric(string guid) { using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\" + guid)) return k?.GetValue("InterfaceMetric"); }

        /// <summary>Makes Windows prefer this connection for everything outside V2Link too. Empty id: Windows decides again.</summary>
        public static void Prefer(string id)
        {
            NeedAdmin();
            if (string.IsNullOrEmpty(id))
            {
                foreach (var kv in Saved().Where(x => x.Key.StartsWith("metric:")).ToList())
                {
                    var l = All().FirstOrDefault(x => x.Id == kv.Key.Substring(7)); if (l != null) Netsh($"interface ipv4 set interface interface={l.Index} metric={(Convert.ToInt32(kv.Value) > 0 ? kv.Value.ToString() : "automatic")}");
                    Forget(kv.Key);
                }
                return;
            }
            foreach (var l in All())
            {
                Remember("metric:" + l.Id, Convert.ToInt32(OwnMetric(l.Id) ?? 0));
                if (Netsh($"interface ipv4 set interface interface={l.Index} metric={(string.Equals(l.Id, id, StringComparison.OrdinalIgnoreCase) ? 5 : 60 + l.Index % 30)}") != 0) throw new Exception("Windows did not accept the change.");
            }
            Log.Write("Main internet connection: " + Find(id).Name);
        }

        public static void SetMtu(string id, int mtu)
        {
            NeedAdmin(); var l = Find(id); if (mtu == 0) { var d = Saved(); if (!d.TryGetValue("mtu:" + l.Id, out var old)) return; Netsh($"interface ipv4 set subinterface interface={l.Index} mtu={old} store=persistent"); Forget("mtu:" + l.Id); return; }
            if (mtu < 1200 || mtu > 1500) throw new Exception("Use a packet size from 1200 to 1500."); Remember("mtu:" + l.Id, l.Mtu);
            if (Netsh($"interface ipv4 set subinterface interface={l.Index} mtu={mtu} store=persistent") != 0) throw new Exception("Windows did not accept the change.");
        }

        const string Cost = @"SOFTWARE\Microsoft\DusmSvc\Profiles\";
        static bool IsMetered(string id) { try { using (var k = Registry.LocalMachine.OpenSubKey(Cost + id + @"\*")) return Convert.ToInt32(k?.GetValue("UserCost") ?? 0) == 2; } catch { return false; } }
        /// <summary>Windows holds updates, OneDrive and Store downloads back on a metered connection: right for a phone.</summary>
        public static void SetMetered(string id, bool on)
        {
            NeedAdmin(); using (var k = Registry.LocalMachine.CreateSubKey(Cost + Find(id).Id + @"\*")) k.SetValue("UserCost", on ? 2 : 0, RegistryValueKind.DWord);
            // the service that keeps this setting reads it when it starts; Windows sometimes starts it again before we do
            try { using (var s = new System.ServiceProcess.ServiceController("DusmSvc")) { if (s.Status == System.ServiceProcess.ServiceControllerStatus.Running) { s.Stop(); s.WaitForStatus(System.ServiceProcess.ServiceControllerStatus.Stopped, TimeSpan.FromSeconds(8)); } for (int i = 0; i < 4; i++) { s.Refresh(); if (s.Status == System.ServiceProcess.ServiceControllerStatus.Running) break; try { s.Start(); } catch (InvalidOperationException) { Thread.Sleep(700); } } } } catch (Exception e) { Log.Error("DusmSvc", e); }
        }

        // ---------- keeping an eye on them ----------
        /// <summary>Checks every connection every few seconds, so V2Link can leave one that stops working and come back to it later.</summary>
        public static class Watch
        {
            public sealed class Stat { public readonly Queue<Echo> Last = new Queue<Echo>(); public bool Up = true; public int Bad, Good, Count; public int? Ms; public int Loss, Jitter, Refused; public readonly Queue<bool> Tcp = new Queue<bool>(); }
            public static readonly ConcurrentDictionary<string, Stat> Stats = new ConcurrentDictionary<string, Stat>(StringComparer.OrdinalIgnoreCase);
            public static event Action Changed;
            static System.Threading.Timer _timer; static int _busy; static string _seen = "";

            static System.Threading.Timer _soon; static string _cards;
            /// <summary>A cable plugged in, a Wi-Fi joined, a phone connected: Windows tells, so nothing has to be asked for that.</summary>
            public static void Listen()
            {
                string Cards() => string.Join(",", All().Select(l => l.Id + l.Ip)); _cards = Cards();
                _soon = new System.Threading.Timer(_ => { try { var now = Cards(); if (now == _cards) return; _cards = now; Changed?.Invoke(); } catch (Exception e) { Log.Error("Links.Listen", e); } });
                NetworkChange.NetworkAddressChanged += (s, e) => _soon.Change(1600, Timeout.Infinite); // after the last of several changes; the list of cards is kept for 1.5 seconds
            }

            public static void Set(bool on, int every)
            {
                if (!on) { _timer?.Dispose(); _timer = null; Stats.Clear(); return; }
                every = Math.Max(2, Math.Min(60, every)) * 1000;
                if (_timer == null) _timer = new System.Threading.Timer(_ => { if (Interlocked.Exchange(ref _busy, 1) == 1) return; Task.Run(Tick).ContinueWith(t => { _busy = 0; if (t.Exception != null) Log.Error("Links.Watch", t.Exception.InnerException); }); }, null, 200, every); else _timer.Change(200, every);
            }

            static async Task Tick()
            {
                var links = All(); bool news = false;
                await Task.WhenAll(links.Select(async l =>
                {
                    var me = IPAddress.Parse(l.Ip); var s = Stats.GetOrAdd(l.Id, _ => new Stat());
                    // a line can answer every ping and still drop new connections (mobile networks do), so one of those is tried as well
                    async Task<bool> Tcp(int i) { try { using (await Connect(l, Far[i], 443, 2500, CancellationToken.None)) return true; } catch (Exception) { return false; } }
                    var conn = Tcp(s.Count % 2); var r = await Task.WhenAll(Enumerable.Range(0, 3).Select(i => PingAsync(me, Far[i], 1800))); bool tcp = await conn, alive = tcp || r.Any(x => x.Ok) || Road.Hears(l.Id, 7000); // behind a big upload no ping comes back for many seconds; the line is full then, not dead
                    lock (s)
                    {
                        foreach (var x in r) { s.Last.Enqueue(x); if (s.Last.Count > 24) s.Last.Dequeue(); }
                        var sum = Sum(s.Last.ToList()); s.Ms = (int?)sum["ms"]; s.Loss = (int)sum["loss"]; s.Jitter = (int)sum["jitter"]; s.Count++; s.Tcp.Enqueue(tcp); if (s.Tcp.Count > 12) s.Tcp.Dequeue(); s.Refused = (int)Math.Round(100.0 * s.Tcp.Count(x => !x) / s.Tcp.Count);
                        if (alive) { s.Good++; s.Bad = 0; if (!s.Up && s.Good >= 4) { s.Up = true; news = true; } } else { s.Bad++; s.Good = 0; if (s.Up && s.Bad >= 3) { s.Up = false; news = true; } }
                    }
                }));
                foreach (var id in Stats.Keys.Where(k => links.All(l => l.Id != k)).ToList()) Stats.TryRemove(id, out _);
                var now = string.Join("|", links.Select(l => l.Id)); if (now != _seen) { _seen = now; news = true; }
                if (news) { Log.Write("Internet connections: " + string.Join(", ", links.Select(l => l.Name + (Stats.TryGetValue(l.Id, out var s) && !s.Up ? " (down)" : "")))); Changed?.Invoke(); }
            }
        }
    }

    /// <summary>What Windows knows about the Wi-Fi connection (wlanapi).</summary>
    static class Wifi
    {
        [DllImport("wlanapi.dll")] static extern int WlanOpenHandle(int ver, IntPtr r, out int neg, out IntPtr h);
        [DllImport("wlanapi.dll")] static extern int WlanCloseHandle(IntPtr h, IntPtr r);
        [DllImport("wlanapi.dll")] static extern int WlanQueryInterface(IntPtr h, ref Guid id, int op, IntPtr r, out int size, out IntPtr data, IntPtr type);
        [DllImport("wlanapi.dll")] static extern int WlanGetNetworkBssList(IntPtr h, ref Guid id, IntPtr ssid, int type, bool secure, IntPtr r, out IntPtr list);
        [DllImport("wlanapi.dll")] static extern void WlanFreeMemory(IntPtr p);

        public static void Fill(Links.Link l)
        {
            if (WlanOpenHandle(2, IntPtr.Zero, out _, out var h) != 0) return;
            try
            {
                var id = new Guid(l.Id);
                if (WlanQueryInterface(h, ref id, 7, IntPtr.Zero, out _, out var p, IntPtr.Zero) == 0) // current connection
                {
                    int n = Marshal.ReadInt32(p, 520); var name = new byte[Math.Max(0, Math.Min(32, n))]; Marshal.Copy(p + 524, name, 0, name.Length); l.Ssid = Encoding.UTF8.GetString(name);
                    l.Signal = Marshal.ReadInt32(p, 576); WlanFreeMemory(p); // 0..100
                }
                if (WlanQueryInterface(h, ref id, 8, IntPtr.Zero, out _, out p, IntPtr.Zero) == 0) { l.Channel = Marshal.ReadInt32(p); WlanFreeMemory(p); }
            }
            catch (Exception e) { Log.Error("Wifi", e); }
            finally { WlanCloseHandle(h, IntPtr.Zero); }
        }

        /// <summary>How many networks around here use each channel, so a crowded one can be named: [{ channel, count, strongest }].</summary>
        public static object[] Around(string adapter)
        {
            var seen = new Dictionary<int, (int n, int best)>(); if (WlanOpenHandle(2, IntPtr.Zero, out _, out var h) != 0) return new object[0];
            try
            {
                var id = new Guid(adapter); if (WlanGetNetworkBssList(h, ref id, IntPtr.Zero, 3, false, IntPtr.Zero, out var list) != 0) return new object[0];
                int count = Marshal.ReadInt32(list, 4), size = 360;
                for (int i = 0; i < count; i++) { var e = list + 8 + i * size; int rssi = Marshal.ReadInt32(e, 56), khz = Marshal.ReadInt32(e, 92); int mhz = khz / 1000, ch = mhz == 2484 ? 14 : mhz < 2500 ? (mhz - 2407) / 5 : mhz < 5925 ? (mhz - 5000) / 5 : (mhz - 5950) / 5; seen.TryGetValue(ch, out var c); seen[ch] = (c.n + 1, c.n == 0 ? rssi : Math.Max(c.best, rssi)); }
                WlanFreeMemory(list);
            }
            catch (Exception e) { Log.Error("Wifi.Around", e); }
            finally { WlanCloseHandle(h, IntPtr.Zero); }
            return seen.OrderBy(x => x.Key).Select(x => (object)new Dictionary<string, object> { ["channel"] = x.Key, ["count"] = x.Value.n, ["strongest"] = x.Value.best }).ToArray();
        }
    }

    /// <summary>Which programs move the most data right now. Windows counts socket traffic as "other" I/O of a process; no administrator rights needed.</summary>
    static class LiveUse
    {
        [StructLayout(LayoutKind.Sequential)] struct Io { public ulong ROps, WOps, OOps, R, W, O; }
        [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(int access, bool inherit, int pid);
        [DllImport("kernel32.dll")] static extern bool GetProcessIoCounters(IntPtr h, out Io io);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
        static readonly Stopwatch Clock = Stopwatch.StartNew();
        static readonly Meter Live = new Meter();

        /// <summary>Programs that have a connection to the internet, or to V2Link's own ports, which is the way there.</summary>
        public static List<KeyValuePair<int, string>> Online() => NetStat.Snapshot().Where(c => c.Int("pid") > 4 && !string.IsNullOrEmpty(c.Str("path")) && c.Str("s") != "LISTEN" && c.Str("s") != "TIME_WAIT" && Away(c.Str("ra"), c.Int("rp"))).GroupBy(c => c.Int("pid")).Select(g => new KeyValuePair<int, string>(g.Key, Programs.Key(g.Key, g.First().Str("path")))).ToList();
        static bool Away(string ip, int port) => !string.IsNullOrEmpty(ip) && ((ip.StartsWith("127.") || ip == "::1") ? Traffic.IsOwnPort(port) : !(ip.StartsWith("10.") || ip.StartsWith("192.168.") || ip.StartsWith("169.254.") || ip.StartsWith("fe80:")));

        public sealed class Meter
        {
            readonly Dictionary<int, (ulong bytes, long at)> _before = new Dictionary<int, (ulong, long)>();
            /// <summary>What each program moved since the last call: bytes, and bytes per second.</summary>
            public Dictionary<string, (long bytes, double rate)> Take(IEnumerable<KeyValuePair<int, string>> pids)
            {
                var sum = new Dictionary<string, (long, double)>(StringComparer.OrdinalIgnoreCase); var alive = new HashSet<int>();
                lock (_before)
                {
                    foreach (var kv in pids)
                    {
                        if (!alive.Add(kv.Key) || string.IsNullOrEmpty(kv.Value)) continue; var h = OpenProcess(0x1000, false, kv.Key); if (h == IntPtr.Zero) continue;
                        try
                        {
                            if (!GetProcessIoCounters(h, out var io)) continue; long now = Clock.ElapsedMilliseconds;
                            if (_before.TryGetValue(kv.Key, out var old) && now - old.at > 200 && io.O >= old.bytes) { long n = (long)(io.O - old.bytes); sum.TryGetValue(kv.Value, out var s); sum[kv.Value] = (s.Item1 + n, s.Item2 + n * 1000.0 / (now - old.at)); }
                            _before[kv.Key] = (io.O, now);
                        }
                        finally { CloseHandle(h); }
                    }
                    // a program without a connection right now: whatever it does meanwhile (its work on the disk, for one) is not internet traffic
                    foreach (var off in _before.Keys.Where(p => !alive.Contains(p)).ToList()) { var h = OpenProcess(0x1000, false, off); if (h == IntPtr.Zero) { _before.Remove(off); continue; } if (GetProcessIoCounters(h, out var io)) _before[off] = (io.O, Clock.ElapsedMilliseconds); else _before.Remove(off); CloseHandle(h); }
                }
                return sum;
            }
        }

        static Dictionary<string, (double down, double up)> _rates = new Dictionary<string, (double, double)>(); static long _ratesAt = -9999;
        /// <summary>An estimate of the bytes per second of every program that is online, for when Windows doesn't tell (see Traffic).</summary>
        public static Dictionary<string, (double down, double up)> Rates()
        {
            lock (Live)
            {
                if (Clock.ElapsedMilliseconds - _ratesAt < 1200) return _rates; bool old = Clock.ElapsedMilliseconds - _ratesAt > 30000; _ratesAt = Clock.ElapsedMilliseconds; var r = Live.Take(Online());
                return _rates = old ? new Dictionary<string, (double, double)>() : r.Where(x => x.Value.rate > 200 && !DataUse.IsOwn(x.Key)).ToDictionary(x => x.Key, x => (x.Value.rate, 0.0), StringComparer.OrdinalIgnoreCase);
            }
        }

        /// <summary>{ exact, rows: [{ path, name, rate }] } in bytes per second, busiest first.</summary>
        public static Dictionary<string, object> Top()
        {
            bool exact = Traffic.Running; var r = exact ? Traffic.Rates() : Rates();
            return new Dictionary<string, object> { ["exact"] = exact, ["rows"] = r.Where(x => x.Value.down + x.Value.up > 1500).OrderByDescending(x => x.Value.down + x.Value.up).Take(12).Select(x => (object)new Dictionary<string, object> { ["path"] = x.Key, ["name"] = Programs.Name(x.Key), ["rate"] = (long)(x.Value.down + x.Value.up), ["down"] = (long)x.Value.down, ["up"] = (long)x.Value.up }).ToArray() };
        }
    }

    /// <summary>Weak internet mode: Windows' own downloads wait, and the apps the user chose stay offline. All of it ends with the mode, also after a crash.</summary>
    static class WeakMode
    {
        static readonly string[] Loud = { "BITS", "DoSvc", "UsoSvc", "wuauserv" }; static readonly List<string> Paused = new List<string>(); static System.Threading.Timer _again;
        static string FilePath => Path.Combine(Paths.DataDir, "weak.json");

        public static Dictionary<string, object> Set(bool pause, List<string> hold)
        {
            if (pause && Sys.IsAdmin) { Quiet(); if (_again == null) _again = new System.Threading.Timer(_ => { try { Quiet(); } catch (Exception e) { Log.Error("WeakMode", e); } }, null, 60000, 60000); } // Windows starts them again by itself
            else Wake();
            string error = null; try { Guard.Hold("weak", hold); } catch (Exception e) { error = e.Message; }
            return new Dictionary<string, object> { ["paused"] = Paused.ToArray(), ["held"] = hold.Count, ["error"] = error, ["admin"] = Sys.IsAdmin };
        }
        static void Quiet()
        {
            lock (Paused)
                foreach (var s in Loud) if (Tweaks.ServiceRunning(s)) { if (!Paused.Contains(s)) { Paused.Add(s); Sys.WriteAtomic(FilePath, Json.Stringify(new Dictionary<string, object> { ["services"] = Paused.ToArray() })); } Tweaks.Service("stop", s); }
        }
        static void Wake()
        {
            _again?.Dispose(); _again = null;
            lock (Paused) { foreach (var s in Paused) if (Tweaks.ServiceStart(s) != 4) Tweaks.Service("start", s); Paused.Clear(); try { File.Delete(FilePath); } catch { } }
        }
        public static void Stop() { if (Paused.Count > 0) Wake(); }
        public static void Recover()
        {
            try { if (!File.Exists(FilePath)) return; lock (Paused) { Paused.Clear(); Paused.AddRange(Json.Obj(File.ReadAllText(FilePath)).Strings("services")); } if (Sys.IsAdmin) Wake(); } catch (Exception e) { Log.Error("WeakMode.Recover", e); }
        }
    }

    /// <summary>Power saving and TCP settings that can cost speed: read them, fix them, put them back.</summary>
    static class Card
    {
        const string Class = @"SYSTEM\CurrentControlSet\Control\Class\{4d36e972-e325-11ce-bfc1-08002be10318}\";
        // value names that drivers use for "save power by slowing the network down", and what turns them off
        static readonly (string key, int off, string what)[] Known = { ("*EEE", 0, "eee"), ("EEELinkAdvertisement", 0, "eee"), ("EnableGreenEthernet", 0, "green"), ("GreenEthernet", 0, "green"), ("AdvancedEEE", 0, "eee"), ("GigaLite", 0, "green"), ("PowerSavingMode", 0, "green"), ("AutoPowerSaveModeEnabled", 0, "green"), ("ULPMode", 0, "ulp"), ("*SelectiveSuspend", 0, "sleep"), ("PnPCapabilities", 24, "sleep") };
        static string FilePath => Path.Combine(Paths.DataDir, "card.json");

        static string KeyFor(string guid)
        {
            using (var root = Registry.LocalMachine.OpenSubKey(Class.TrimEnd('\\')))
                foreach (var n in root?.GetSubKeyNames() ?? new string[0]) { if (!Regex.IsMatch(n, "^\\d{4}$")) continue; using (var k = root.OpenSubKey(n)) if (string.Equals(k?.GetValue("NetCfgInstanceId") as string, guid, StringComparison.OrdinalIgnoreCase)) return Class + n; }
            return null;
        }

        public static Dictionary<string, object> Get(string guid)
        {
            var path = KeyFor(guid); int saving = 0, can = 0;
            if (path != null) using (var k = Registry.LocalMachine.OpenSubKey(path)) foreach (var x in Known) { var v = k.GetValue(x.key); if (v == null || x.key == "PnPCapabilities") continue; can++; if (int.TryParse(v.ToString(), out var n) && n != x.off) saving++; }
            int tuning = -1, congestion = -1;
            try { using (var s = new ManagementObjectSearcher(@"root\StandardCimv2", "SELECT * FROM MSFT_NetTCPSetting WHERE SettingName='Internet'")) foreach (ManagementObject o in s.Get()) using (o) { tuning = Convert.ToInt32(o["AutoTuningLevelLocal"] ?? -1); congestion = Convert.ToInt32(o["CongestionProvider"] ?? -1); } } catch (Exception e) { Log.Error("Card.Tcp", e); }
            return new Dictionary<string, object> { ["saving"] = saving, ["can"] = can, ["changed"] = File.Exists(FilePath), ["tuning"] = tuning, ["congestion"] = congestion, ["admin"] = Sys.IsAdmin };
        }

        /// <summary>full = true: the card stops saving power. false: the values from before come back. The card restarts, so the internet drops for a few seconds.</summary>
        public static void Power(string guid, bool full)
        {
            if (!Sys.IsAdmin) throw new Exception("This needs administrator rights.");
            var path = KeyFor(guid) ?? throw new Exception("The settings of this network card were not found."); var old = new Dictionary<string, object>();
            using (var k = Registry.LocalMachine.OpenSubKey(path, true))
            {
                if (full)
                {
                    foreach (var x in Known) { var v = k.GetValue(x.key); if (v == null) continue; if (v.ToString() == x.off.ToString()) continue; old[x.key] = v.ToString(); if (k.GetValueKind(x.key) == RegistryValueKind.String) k.SetValue(x.key, x.off.ToString()); else k.SetValue(x.key, x.off, RegistryValueKind.DWord); }
                    if (!File.Exists(FilePath)) Sys.WriteAtomic(FilePath, Json.Stringify(new Dictionary<string, object> { ["card"] = guid, ["values"] = old }));
                }
                else if (File.Exists(FilePath))
                {
                    var d = Json.Obj(File.ReadAllText(FilePath)); foreach (var kv in d.Dict("values") ?? new Dictionary<string, object>()) if (k.GetValueKind(kv.Key) == RegistryValueKind.String) k.SetValue(kv.Key, kv.Value.ToString()); else k.SetValue(kv.Key, Convert.ToInt32(kv.Value), RegistryValueKind.DWord);
                    File.Delete(FilePath);
                }
            }
            Tweaks.Repair("adapter:" + guid);
        }

        /// <summary>Windows' receive window: some "optimizers" switch it off, which caps every download on a line with a high ping.</summary>
        public static void FixTuning() { if (!Sys.IsAdmin) throw new Exception("This needs administrator rights."); using (var p = Process.Start(new ProcessStartInfo("netsh.exe", "int tcp set global autotuninglevel=normal") { UseShellExecute = false, CreateNoWindow = true })) p.WaitForExit(8000); }
    }
}
