using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Linq;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>Lists every TCP/UDP socket on the machine with its owning process (like netstat -ano).</summary>
    static class NetStat
    {
        static readonly string[] TcpStates = { "", "CLOSED", "LISTEN", "SYN_SENT", "SYN_RCVD", "ESTABLISHED", "FIN_WAIT1", "FIN_WAIT2", "CLOSE_WAIT", "CLOSING", "LAST_ACK", "TIME_WAIT", "DELETE_TCB" };

        sealed class ProcInfo { public string Name, Path; public DateTime At; }
        static readonly ConcurrentDictionary<int, ProcInfo> Procs = new ConcurrentDictionary<int, ProcInfo>();

        public static List<Dictionary<string, object>> Snapshot()
        {
            var list = new List<Dictionary<string, object>>(512);
            ReadTcp(2, list);   // AF_INET
            ReadTcp(23, list);  // AF_INET6
            ReadUdp(2, list);
            ReadUdp(23, list);
            // drop process cache entries that are gone
            if (Procs.Count > 600) Procs.Clear();
            return list;
        }

        static readonly HashSet<string> Over = new HashSet<string> { "TIME_WAIT", "CLOSED", "DELETE_TCB", "LAST_ACK", "CLOSING", "FIN_WAIT1", "FIN_WAIT2", "CLOSE_WAIT" };

        /// <summary>
        /// The same for the window, shorter and clearer: without connections that are over and without what V2Link's own programs do
        /// among themselves. Their connections to one address are one entry with a count. Short-lived UDP ports (every program opens
        /// one to ask something) are only a list of numbers.
        /// </summary>
        public static Dictionary<string, object> Page()
        {
            var list = new List<object>(256); var own = new Dictionary<string, Dictionary<string, object>>(); var udp = new HashSet<int>();
            foreach (var c in Snapshot())
            {
                int pid = c.Int("pid"), lp = c.Int("lp"); if (pid == 0 || Over.Contains(c.Str("s"))) continue; string path = c.Str("path"), ra = c.Str("ra"); bool mine = DataUse.IsOwn(path), listen = c.Str("s") == "LISTEN";
                if (c.Str("p") == "UDP") { if (lp >= 49152) { if (!mine) udp.Add(lp); continue; } }
                else if (mine && !listen)
                {
                    if (ra.StartsWith("127.") || ra == "::1") continue; var k = pid + " " + ra + " " + c.Int("rp");
                    if (own.TryGetValue(k, out var o)) { o["count"] = (int)o["count"] + 1; continue; } own[k] = c; c["count"] = 1;
                }
                var key = Programs.Key(pid, path); c["key"] = string.IsNullOrEmpty(key) ? c.Str("n") : key; c["name"] = string.IsNullOrEmpty(key) ? pid == 4 ? "Windows (kernel)" : Path.GetFileNameWithoutExtension(c.Str("n")) : Programs.Name(key); if (mine) c["own"] = true; var s = Programs.Services(pid); if (s.Count > 0) c["svc"] = string.Join(", ", s.Select(x => x.title)); list.Add(c);
            }
            return new Dictionary<string, object> { ["list"] = list, ["udp"] = udp.ToArray() };
        }

        /// <summary>Which process has a local port open: by "t" or "u" and the port.</summary>
        public static Dictionary<string, int> Owners() { var r = new Dictionary<string, int>(); foreach (var c in Snapshot()) { int pid = c.Int("pid"); if (pid != 0) r[(c.Str("p") == "UDP" ? "u" : "t") + c.Int("lp")] = pid; } return r; }

        [StructLayout(LayoutKind.Sequential)] struct Row4 { public uint State, La, Lp, Ra, Rp; }
        [DllImport("iphlpapi.dll")] static extern uint SetTcpEntry(ref Row4 row);
        /// <summary>Ends the open connections of these programs (IPv4; Windows Firewall takes care of the rest). Needs administrator rights.</summary>
        public static int Close(HashSet<string> paths)
        {
            int size = 0, closed = 0; GetExtendedTcpTable(IntPtr.Zero, ref size, false, 2, 5, 0); var buf = Marshal.AllocHGlobal(size += 4096);
            try
            {
                if (GetExtendedTcpTable(buf, ref size, false, 2, 5, 0) != 0) return 0; int n = Marshal.ReadInt32(buf);
                for (int i = 0; i < n; i++)
                {
                    var at = buf + 4 + i * 24; if (Marshal.ReadInt32(at) == 2) continue; var path = Proc(Marshal.ReadInt32(at + 20)).Path; if (string.IsNullOrEmpty(path) || !paths.Contains(path)) continue;
                    var row = new Row4 { State = 12 /*DELETE_TCB*/, La = (uint)Marshal.ReadInt32(at + 4), Lp = (uint)Marshal.ReadInt32(at + 8), Ra = (uint)Marshal.ReadInt32(at + 12), Rp = (uint)Marshal.ReadInt32(at + 16) }; if (SetTcpEntry(ref row) == 0) closed++;
                }
            }
            finally { Marshal.FreeHGlobal(buf); }
            return closed;
        }

        static void Add(List<Dictionary<string, object>> list, string proto, string state, IPAddress la, int lp, IPAddress ra, int rp, int pid)
        {
            var pi = Proc(pid);
            var rip = ra == null ? "" : Norm(ra);
            list.Add(new Dictionary<string, object>
            {
                ["p"] = proto, ["s"] = state,
                ["la"] = Norm(la), ["lp"] = lp,
                ["ra"] = rip, ["rp"] = rp,
                ["pid"] = pid, ["n"] = pi.Name, ["path"] = pi.Path,
                ["cc"] = ra == null || rip.Length == 0 ? "" : GeoIp.Lookup(ra),
            });
        }

        static string Norm(IPAddress a)
        {
            if (a.IsIPv4MappedToIPv6) a = a.MapToIPv4();
            return a.ToString();
        }

        static ProcInfo Proc(int pid)
        {
            if (Procs.TryGetValue(pid, out var p) && (DateTime.UtcNow - p.At).TotalSeconds < 30) return p;
            p = new ProcInfo { At = DateTime.UtcNow };
            if (pid == 0) { p.Name = "System Idle"; p.Path = ""; }
            else if (pid == 4) { p.Name = "System"; p.Path = ""; }
            else
            {
                p.Path = ImagePath(pid) ?? Programs.ImageOf(pid);
                if (p.Path.Length > 0) p.Name = System.IO.Path.GetFileName(p.Path);
                else
                {
                    try { using (var pr = Process.GetProcessById(pid)) p.Name = pr.ProcessName + ".exe"; }
                    catch { p.Name = "pid " + pid; }
                }
            }
            Procs[pid] = p;
            return p;
        }

        public static string ImagePath(int pid)
        {
            IntPtr h = OpenProcess(0x1000 /*QUERY_LIMITED_INFORMATION*/, false, pid);
            if (h == IntPtr.Zero) return null;
            try
            {
                var sb = new StringBuilder(1024);
                int size = sb.Capacity;
                return QueryFullProcessImageName(h, 0, sb, ref size) ? sb.ToString() : null;
            }
            finally { CloseHandle(h); }
        }

        static int Port(uint raw) => (int)(((raw & 0xFF) << 8) | ((raw >> 8) & 0xFF));

        static void ReadTcp(int af, List<Dictionary<string, object>> list)
        {
            int size = 0;
            GetExtendedTcpTable(IntPtr.Zero, ref size, false, af, 5 /*OWNER_PID_ALL*/, 0);
            IntPtr buf = Marshal.AllocHGlobal(size += 4096);
            try
            {
                if (GetExtendedTcpTable(buf, ref size, false, af, 5, 0) != 0) return;
                int n = Marshal.ReadInt32(buf);
                IntPtr row = buf + 4;
                for (int i = 0; i < n; i++)
                {
                    if (af == 2)
                    {
                        uint state = (uint)Marshal.ReadInt32(row);
                        var la = new IPAddress((uint)Marshal.ReadInt32(row + 4));
                        int lp = Port((uint)Marshal.ReadInt32(row + 8));
                        var ra = new IPAddress((uint)Marshal.ReadInt32(row + 12));
                        int rp = Port((uint)Marshal.ReadInt32(row + 16));
                        int pid = Marshal.ReadInt32(row + 20);
                        Add(list, "TCP", state < TcpStates.Length ? TcpStates[state] : "?", la, lp, state == 2 ? null : ra, rp, pid);
                        row += 24;
                    }
                    else
                    {
                        var lb = new byte[16]; Marshal.Copy(row, lb, 0, 16);
                        uint lscope = (uint)Marshal.ReadInt32(row + 16);
                        int lp = Port((uint)Marshal.ReadInt32(row + 20));
                        var rb = new byte[16]; Marshal.Copy(row + 24, rb, 0, 16);
                        uint rscope = (uint)Marshal.ReadInt32(row + 40);
                        int rp = Port((uint)Marshal.ReadInt32(row + 44));
                        uint state = (uint)Marshal.ReadInt32(row + 48);
                        int pid = Marshal.ReadInt32(row + 52);
                        Add(list, "TCP", state < TcpStates.Length ? TcpStates[state] : "?", new IPAddress(lb, lscope), lp, state == 2 ? null : new IPAddress(rb, rscope), rp, pid);
                        row += 56;
                    }
                }
            }
            finally { Marshal.FreeHGlobal(buf); }
        }

        static void ReadUdp(int af, List<Dictionary<string, object>> list)
        {
            int size = 0;
            GetExtendedUdpTable(IntPtr.Zero, ref size, false, af, 1 /*OWNER_PID*/, 0);
            IntPtr buf = Marshal.AllocHGlobal(size += 4096);
            try
            {
                if (GetExtendedUdpTable(buf, ref size, false, af, 1, 0) != 0) return;
                int n = Marshal.ReadInt32(buf);
                IntPtr row = buf + 4;
                for (int i = 0; i < n; i++)
                {
                    if (af == 2)
                    {
                        var la = new IPAddress((uint)Marshal.ReadInt32(row));
                        int lp = Port((uint)Marshal.ReadInt32(row + 4));
                        int pid = Marshal.ReadInt32(row + 8);
                        Add(list, "UDP", "", la, lp, null, 0, pid);
                        row += 12;
                    }
                    else
                    {
                        var lb = new byte[16]; Marshal.Copy(row, lb, 0, 16);
                        uint scope = (uint)Marshal.ReadInt32(row + 16);
                        int lp = Port((uint)Marshal.ReadInt32(row + 20));
                        int pid = Marshal.ReadInt32(row + 24);
                        Add(list, "UDP", "", new IPAddress(lb, scope), lp, null, 0, pid);
                        row += 28;
                    }
                }
            }
            finally { Marshal.FreeHGlobal(buf); }
        }

        // ---------- process icons ----------
        static readonly ConcurrentDictionary<string, string> Icons = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        /// <summary>The program's icon as a PNG data URL (cached), or "" when there is none.</summary>
        public static string Icon(string path)
        {
            if (string.IsNullOrEmpty(path)) return "";
            return Icons.GetOrAdd(path, p =>
            {
                try
                {
                    if (!File.Exists(p)) return "";
                    using (var ico = System.Drawing.Icon.ExtractAssociatedIcon(p))
                    using (var bmp = new Bitmap(32, 32))
                    {
                        using (var g = Graphics.FromImage(bmp))
                        {
                            g.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                            g.DrawIcon(ico, new Rectangle(0, 0, 32, 32));
                        }
                        using (var ms = new MemoryStream())
                        {
                            bmp.Save(ms, ImageFormat.Png);
                            return "data:image/png;base64," + Convert.ToBase64String(ms.ToArray());
                        }
                    }
                }
                catch { return ""; }
            });
        }

        public static string Description(string path)
        {
            try { var v = FileVersionInfo.GetVersionInfo(path); return string.IsNullOrWhiteSpace(v.FileDescription) ? "" : v.FileDescription.Trim(); }
            catch { return ""; }
        }

        // ---------- names of addresses ----------
        static readonly ConcurrentDictionary<string, string> Rdns = new ConcurrentDictionary<string, string>(); static long _noNames = -1;
        [DllImport("dnsapi.dll", CharSet = CharSet.Unicode)] static extern int DnsQuery_W(string name, ushort type, uint options, IntPtr extra, out IntPtr records, IntPtr reserved);
        [DllImport("dnsapi.dll")] static extern void DnsRecordListFree(IntPtr list, int type);

        /// <summary>
        /// The name a program asked for is the best one, and Windows remembers those. An address nobody asked for by name is looked up
        /// backwards, at the DNS server only: the usual way also asks every device at home, several times for each address, and while
        /// a VPN is on every one of these questions keeps a connection open for minutes.
        /// </summary>
        /// quick: only what Windows knows already
        public static async Task<Dictionary<string, object>> ReverseDns(IEnumerable<string> ips, bool quick = false)
        {
            var res = new ConcurrentDictionary<string, object>(); var left = new List<string>(); var list = ips.Distinct().Where(x => IPAddress.TryParse(x, out _)).Take(300).ToList(); await Task.Run(() => DnsNames.Read());
            foreach (var ip in list) { var n = DnsNames.Of(ip); if (n.Length > 0) res[ip] = Rdns[ip] = n; else if (Rdns.TryGetValue(ip, out var known)) res[ip] = known; else left.Add(ip); }
            if (quick || left.Count == 0 || (_noNames > 0 && Clock.ElapsedMilliseconds < _noNames)) return new Dictionary<string, object>(res);
            int late = 0, ok = 0; using (var gate = new System.Threading.SemaphoreSlim(4))
                await Task.WhenAll(left.Take(24).Select(async ip =>
                {
                    await gate.WaitAsync();
                    try
                    {
                        if (late >= 4 && ok == 0) return; var t = Task.Factory.StartNew(() => Backwards(IPAddress.Parse(ip)), TaskCreationOptions.LongRunning);
                        if (await Task.WhenAny(t, Task.Delay(2500)) == t && t.Status == TaskStatus.RanToCompletion) { System.Threading.Interlocked.Increment(ref ok); res[ip] = Rdns[ip] = t.Result; } else System.Threading.Interlocked.Increment(ref late);
                    }
                    finally { gate.Release(); }
                }));
            _noNames = late >= 4 && ok == 0 ? Clock.ElapsedMilliseconds + 600000 : -1; // this DNS server doesn't answer such questions: leave it alone for ten minutes
            return new Dictionary<string, object>(res);
        }
        static readonly Stopwatch Clock = Stopwatch.StartNew();
        static string Backwards(IPAddress a)
        {
            var b = a.GetAddressBytes(); Array.Reverse(b); var name = b.Length == 4 ? string.Join(".", b) + ".in-addr.arpa" : string.Join(".", b.Select(x => $"{x & 15:x}.{x >> 4:x}")) + ".ip6.arpa";
            if (DnsQuery_W(name, 12 /*PTR*/, 0x8C0 /*no hosts file, no NetBIOS, nobody at home*/, IntPtr.Zero, out var list, IntPtr.Zero) != 0 || list == IntPtr.Zero) return "";
            try { for (var r = list; r != IntPtr.Zero; r = Marshal.ReadIntPtr(r)) if (Marshal.ReadInt16(r, 2 * IntPtr.Size) == 12) return Marshal.PtrToStringUni(Marshal.ReadIntPtr(r, 2 * IntPtr.Size + 16)) ?? ""; return ""; } finally { DnsRecordListFree(list, 1); }
        }

        [DllImport("iphlpapi.dll")] static extern uint GetExtendedTcpTable(IntPtr table, ref int size, bool order, int af, int cls, uint reserved);
        [DllImport("iphlpapi.dll")] static extern uint GetExtendedUdpTable(IntPtr table, ref int size, bool order, int af, int cls, uint reserved);
        [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageName(IntPtr h, int flags, StringBuilder name, ref int size);
    }

    /// <summary>Offline IP → country lookup using Xray's geoip.dat (protobuf GeoIPList).</summary>
    static class GeoIp
    {
        struct R4 { public uint S, E; public ushort C; }
        struct R6 { public ulong S, E; public ushort C; }
        static R4[] _v4 = new R4[0];
        static R6[] _v6 = new R6[0];
        static readonly List<string> Codes = new List<string>();
        static volatile bool _loaded;
        static readonly object L = new object();

        public static bool Loaded => _loaded;

        public static void LoadAsync() => Task.Run(() => Load());

        public static void Load()
        {
            lock (L)
            {
                var file = Path.Combine(Paths.CoreDir, "geoip.dat");
                if (!File.Exists(file)) return;
                try
                {
                    var sw = Stopwatch.StartNew();
                    var data = File.ReadAllBytes(file);
                    var v4 = new List<R4>(400_000);
                    var v6 = new List<R6>(200_000);
                    Codes.Clear();
                    int pos = 0;
                    while (pos < data.Length)
                    {
                        ulong key = Varint(data, ref pos);
                        int field = (int)(key >> 3), wt = (int)(key & 7);
                        if (wt != 2) { Skip(data, ref pos, wt); continue; }
                        int len = (int)Varint(data, ref pos);
                        if (field == 1) ParseEntry(data, pos, pos + len, v4, v6);
                        pos += len;
                    }
                    v4.Sort((a, b) => a.S.CompareTo(b.S));
                    v6.Sort((a, b) => a.S.CompareTo(b.S));
                    _v4 = v4.ToArray(); _v6 = v6.ToArray(); v4 = null; v6 = null; data = null;
                    _loaded = true; Memory.Soon();
                    Log.Write($"GeoIP loaded: {_v4.Length} IPv4 + {_v6.Length} IPv6 ranges, {Codes.Count} countries in {sw.ElapsedMilliseconds} ms");
                }
                catch (Exception e) { Log.Error("GeoIp.Load", e); }
            }
        }

        static void ParseEntry(byte[] d, int pos, int end, List<R4> v4, List<R6> v6)
        {
            string code = null;
            var cidrs = new List<(int s, int e)>();
            bool reverse = false;
            while (pos < end)
            {
                ulong key = Varint(d, ref pos);
                int field = (int)(key >> 3), wt = (int)(key & 7);
                if (wt == 2)
                {
                    int len = (int)Varint(d, ref pos);
                    if (field == 1) code = Encoding.ASCII.GetString(d, pos, len);
                    else if (field == 2) cidrs.Add((pos, pos + len));
                    pos += len;
                }
                else if (wt == 0 && field == 3) reverse = Varint(d, ref pos) != 0;
                else Skip(d, ref pos, wt);
            }
            // only real countries (2 letters); skip lists such as "private", "cloudflare", "telegram"
            if (code == null || code.Length != 2 || reverse) return;
            code = code.ToUpperInvariant();
            int ci = Codes.IndexOf(code);
            if (ci < 0) { Codes.Add(code); ci = Codes.Count - 1; }
            foreach (var (s, e) in cidrs)
            {
                byte[] ip = null; int prefix = 0; int p = s;
                while (p < e)
                {
                    ulong key = Varint(d, ref p);
                    int field = (int)(key >> 3), wt = (int)(key & 7);
                    if (wt == 2) { int len = (int)Varint(d, ref p); if (field == 1) { ip = new byte[len]; Buffer.BlockCopy(d, p, ip, 0, len); } p += len; }
                    else if (wt == 0) { var v = Varint(d, ref p); if (field == 2) prefix = (int)v; }
                    else Skip(d, ref p, wt);
                }
                if (ip == null) continue;
                if (ip.Length == 4)
                {
                    uint start = (uint)(ip[0] << 24 | ip[1] << 16 | ip[2] << 8 | ip[3]);
                    uint mask = prefix == 0 ? 0 : uint.MaxValue << (32 - prefix);
                    start &= mask;
                    v4.Add(new R4 { S = start, E = start | ~mask, C = (ushort)ci });
                }
                else if (ip.Length == 16)
                {
                    ulong hi = 0; for (int i = 0; i < 8; i++) hi = hi << 8 | ip[i];
                    int pf = Math.Min(prefix, 64);
                    ulong mask = pf == 0 ? 0 : ulong.MaxValue << (64 - pf);
                    hi &= mask;
                    v6.Add(new R6 { S = hi, E = hi | ~mask, C = (ushort)ci });
                }
            }
        }

        public static string Lookup(IPAddress a)
        {
            if (!_loaded || a == null) return "";
            if (a.IsIPv4MappedToIPv6) a = a.MapToIPv4();
            var b = a.GetAddressBytes();
            if (b.Length == 4)
            {
                uint v = (uint)(b[0] << 24 | b[1] << 16 | b[2] << 8 | b[3]);
                if (b[0] == 10 || b[0] == 127 || (b[0] == 192 && b[1] == 168) || (b[0] == 172 && b[1] >= 16 && b[1] < 32) || (b[0] == 169 && b[1] == 254)) return "LAN";
                if (v == 0) return "";
                var arr = _v4;
                int lo = 0, hi = arr.Length - 1, best = -1;
                while (lo <= hi) { int mid = (lo + hi) >> 1; if (arr[mid].S <= v) { best = mid; lo = mid + 1; } else hi = mid - 1; }
                for (int i = best, k = 0; i >= 0 && k < 12; i--, k++) if (arr[i].E >= v) return Codes[arr[i].C];
                return "";
            }
            if (b.Length == 16)
            {
                if (a.IsIPv6LinkLocal || a.IsIPv6SiteLocal || IPAddress.IPv6Loopback.Equals(a) || (b[0] & 0xFE) == 0xFC) return "LAN";
                ulong v = 0; for (int i = 0; i < 8; i++) v = v << 8 | b[i];
                if (v == 0) return "";
                var arr = _v6;
                int lo = 0, hi = arr.Length - 1, best = -1;
                while (lo <= hi) { int mid = (lo + hi) >> 1; if (arr[mid].S <= v) { best = mid; lo = mid + 1; } else hi = mid - 1; }
                for (int i = best, k = 0; i >= 0 && k < 12; i--, k++) if (arr[i].E >= v) return Codes[arr[i].C];
            }
            return "";
        }

        public static string Lookup(string ip) => IPAddress.TryParse(ip, out var a) ? Lookup(a) : "";

        static ulong Varint(byte[] d, ref int p)
        {
            ulong r = 0; int shift = 0;
            while (p < d.Length)
            {
                byte b = d[p++];
                r |= (ulong)(b & 0x7F) << shift;
                if ((b & 0x80) == 0) break;
                shift += 7;
            }
            return r;
        }

        static void Skip(byte[] d, ref int p, int wt)
        {
            switch (wt)
            {
                case 0: Varint(d, ref p); break;
                case 1: p += 8; break;
                case 2: p += (int)Varint(d, ref p); break;
                case 5: p += 4; break;
                default: p = d.Length; break;
            }
        }
    }
}
