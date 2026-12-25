using System;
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
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>DNS: test servers (plain UDP and DoH), detect filtered (fake) answers, and change Windows' own DNS.</summary>
    static class DnsTools
    {
        static string BackupFile => Path.Combine(Paths.DataDir, "sysdns-backup.json");

        public static byte[] BuildQuery(string name, ushort id, ushort qtype = 1)
        {
            var ms = new MemoryStream();
            ms.Write(new byte[] { (byte)(id >> 8), (byte)id, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 12);
            foreach (var label in name.Trim().TrimEnd('.').Split('.'))
            {
                var b = Encoding.ASCII.GetBytes(label);
                if (b.Length == 0 || b.Length > 63) throw new Exception("Invalid domain name");
                ms.WriteByte((byte)b.Length); ms.Write(b, 0, b.Length);
            }
            ms.WriteByte(0);
            ms.Write(new byte[] { (byte)(qtype >> 8), (byte)qtype, 0, 1 }, 0, 4);
            return ms.ToArray();
        }

        static int SkipName(byte[] r, int p)
        {
            while (p < r.Length)
            {
                byte l = r[p];
                if (l == 0) return p + 1;
                if ((l & 0xC0) == 0xC0) return p + 2;
                p += l + 1;
            }
            throw new Exception("Bad DNS answer");
        }

        /// <summary>A / AAAA addresses in a DNS answer; rcode != 0 → error.</summary>
        public static List<string> ParseAnswer(byte[] r, out int rcode)
        {
            var ips = new List<string>();
            rcode = r.Length > 3 ? r[3] & 0xF : 2;
            if (r.Length < 12) return ips;
            int qd = r[4] << 8 | r[5], an = r[6] << 8 | r[7], p = 12;
            for (int i = 0; i < qd; i++) p = SkipName(r, p) + 4;
            for (int i = 0; i < an && p + 10 <= r.Length; i++)
            {
                p = SkipName(r, p);
                int type = r[p] << 8 | r[p + 1], len = r[p + 8] << 8 | r[p + 9];
                p += 10;
                if (type == 1 && len == 4) ips.Add(new IPAddress(new[] { r[p], r[p + 1], r[p + 2], r[p + 3] }).ToString());
                else if (type == 28 && len == 16) { var b = new byte[16]; Array.Copy(r, p, b, 0, 16); ips.Add(new IPAddress(b).ToString()); }
                p += len;
            }
            return ips;
        }

        /// <summary>Iran's filter answers with 10.10.34.x; any private address for a public name is fake.</summary>
        public static bool IsFake(string ip)
        {
            if (!IPAddress.TryParse(ip, out var a) || a.AddressFamily != AddressFamily.InterNetwork) return false;
            var b = a.GetAddressBytes();
            return b[0] == 10 || b[0] == 127 || (b[0] == 192 && b[1] == 168) || (b[0] == 172 && b[1] >= 16 && b[1] < 32) || b[0] == 0;
        }

        /// <summary>card: straight out of the network card, past a VPN that may be on.</summary>
        static async Task<byte[]> QueryUdp(string server, byte[] q, int timeout, bool card = false)
        {
            var host = server; int port = 53;
            var m = System.Text.RegularExpressions.Regex.Match(server, @"^(?:udp://)?\[?([^\]]+?)\]?(?::(\d+))?$");
            if (m.Success && !server.Contains("::")) { host = m.Groups[1].Value; if (m.Groups[2].Success) port = int.Parse(m.Groups[2].Value); }
            if (!IPAddress.TryParse(host, out var ip)) throw new Exception("Not an IP address");
            using (var u = new UdpClient(ip.AddressFamily))
            {
                if (card) Links.Pin(u.Client, Links.MainIndex());
                u.Connect(ip, port);
                for (int attempt = 0; attempt < 2; attempt++)
                {
                    await u.SendAsync(q, q.Length);
                    var rx = u.ReceiveAsync();
                    if (await Task.WhenAny(rx, Task.Delay(timeout / 2)) == rx) return rx.Result.Buffer;
                }
                throw new TimeoutException("No answer");
            }
        }

        static async Task<byte[]> QueryDoh(string url, byte[] q, int timeout, int proxyPort)
        {
            var h = new HttpClientHandler { UseProxy = proxyPort > 0 };
            if (proxyPort > 0) h.Proxy = new WebProxy("127.0.0.1", proxyPort);
            using (var c = new HttpClient(h) { Timeout = TimeSpan.FromMilliseconds(timeout) })
            {
                var b64 = Convert.ToBase64String(q).TrimEnd('=').Replace('+', '-').Replace('/', '_');
                var req = new HttpRequestMessage(HttpMethod.Get, url + (url.Contains("?") ? "&" : "?") + "dns=" + b64);
                req.Headers.Accept.ParseAdd("application/dns-message");
                using (var r = await c.SendAsync(req))
                {
                    if (!r.IsSuccessStatusCode) throw new Exception("HTTP " + (int)r.StatusCode);
                    return await r.Content.ReadAsByteArrayAsync();
                }
            }
        }

        /// <summary>Resolves a name with each server; returns {id: {ms, ips, fake, error}}.</summary>
        public static async Task<Dictionary<string, object>> Test(List<Dictionary<string, object>> servers, string domain, int timeout, int proxyPort)
        {
            var res = new ConcurrentDictionary<string, object>();
            var rnd = new Random();
            await Task.WhenAll(servers.Select(async s =>
            {
                var id = s.Str("id"); var addr = s.Str("addr", "").Trim();
                var d = new Dictionary<string, object>();
                var sw = Stopwatch.StartNew();
                try
                {
                    var q = BuildQuery(domain, (ushort)rnd.Next(1, 65535));
                    byte[] ans;
                    if (addr.StartsWith("https://")) ans = await QueryDoh(addr, q, timeout, s.Bool("viaVpn") ? proxyPort : 0);
                    else if (addr == "system" || addr == "localhost")
                    {
                        var t = Dns.GetHostAddressesAsync(domain);
                        if (await Task.WhenAny(t, Task.Delay(timeout)) != t) throw new TimeoutException("No answer");
                        var list = t.Result.Select(x => x.ToString()).ToList();
                        d["ms"] = (int)sw.ElapsedMilliseconds; d["ips"] = list.ToArray(); d["fake"] = list.Any(IsFake);
                        res[id] = d; return;
                    }
                    else ans = await QueryUdp(addr, q, timeout, s.Bool("card"));
                    d["ms"] = (int)sw.ElapsedMilliseconds;
                    var ips = ParseAnswer(ans, out int rcode);
                    d["ips"] = ips.ToArray();
                    d["fake"] = ips.Any(IsFake);
                    if (rcode == 3) d["error"] = "Name not found";
                    else if (rcode != 0) d["error"] = "Server refused (code " + rcode + ")";
                }
                catch (Exception e) { d["error"] = e is TimeoutException || e is TaskCanceledException ? "No answer" : e.Message; }
                res[id] = d;
            }));
            return new Dictionary<string, object>(res);
        }

        // ---------- Windows DNS (the network adapters' own servers) ----------
        static IEnumerable<NetworkInterface> ActiveAdapters() => NetworkInterface.GetAllNetworkInterfaces().Where(n =>
            n.OperationalStatus == OperationalStatus.Up &&
            n.NetworkInterfaceType != NetworkInterfaceType.Loopback && n.NetworkInterfaceType != NetworkInterfaceType.Tunnel &&
            !n.Description.StartsWith("V2Link", StringComparison.OrdinalIgnoreCase) && !n.Name.StartsWith("V2Link", StringComparison.OrdinalIgnoreCase) &&
            n.GetIPProperties().GatewayAddresses.Any(g => g.Address.AddressFamily == AddressFamily.InterNetwork && !g.Address.Equals(IPAddress.Any)));

        static string StaticDns(string id)
        {
            using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\" + id))
                return (k?.GetValue("NameServer") as string ?? "").Trim();
        }

        public static List<Dictionary<string, object>> SystemList() => ActiveAdapters().Select(n => new Dictionary<string, object>
        {
            ["name"] = n.Name, ["desc"] = n.Description, ["id"] = n.Id,
            ["dns"] = n.GetIPProperties().DnsAddresses.Select(a => a.ToString()).Where(a => !a.StartsWith("fec0:")).ToArray(),
            ["manual"] = StaticDns(n.Id).Length > 0,
        }).ToList();

        static int Netsh(string args)
        {
            var psi = new ProcessStartInfo("netsh.exe", args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true };
            using (var p = Process.Start(psi)) { p.StandardOutput.ReadToEnd(); p.WaitForExit(15000); return p.ExitCode; }
        }

        /// <summary>Sets the IPv4 DNS servers of every connected adapter (admin). Remembers manual settings so Reset can restore them.</summary>
        public static void SystemSet(List<string> servers)
        {
            if (!Sys.IsAdmin) throw new Exception("Changing Windows DNS needs administrator rights. Use “Restart as Administrator”.");
            servers = servers.Where(s => IPAddress.TryParse(s, out var a) && a.AddressFamily == AddressFamily.InterNetwork).Take(3).ToList();
            if (servers.Count == 0) throw new Exception("Choose a DNS with IPv4 addresses");
            var backup = File.Exists(BackupFile) ? Json.Obj(File.ReadAllText(BackupFile)) ?? new Dictionary<string, object>() : new Dictionary<string, object>();
            int done = 0;
            foreach (var n in ActiveAdapters())
            {
                if (!backup.ContainsKey(n.Id)) backup[n.Id] = StaticDns(n.Id); // "" = automatic (DHCP)
                var name = n.Name.Replace("\"", "");
                if (Netsh($"interface ipv4 set dnsservers name=\"{name}\" source=static address={servers[0]} register=primary validate=no") != 0) continue;
                for (int i = 1; i < servers.Count; i++) Netsh($"interface ipv4 add dnsservers name=\"{name}\" address={servers[i]} index={i + 1} validate=no");
                done++;
            }
            Sys.WriteAtomic(BackupFile, Json.Stringify(backup));
            Flush();
            if (done == 0) throw new Exception("No connected network adapter could be changed");
        }

        /// <summary>Puts every adapter back to the DNS it had before V2Link changed it (usually automatic).</summary>
        public static void SystemReset()
        {
            if (!Sys.IsAdmin) throw new Exception("Changing Windows DNS needs administrator rights. Use “Restart as Administrator”.");
            var backup = File.Exists(BackupFile) ? Json.Obj(File.ReadAllText(BackupFile)) ?? new Dictionary<string, object>() : new Dictionary<string, object>();
            foreach (var n in ActiveAdapters())
            {
                var name = n.Name.Replace("\"", "");
                var old = backup.Str(n.Id, "");
                var list = old.Split(new[] { ',', ' ' }, StringSplitOptions.RemoveEmptyEntries);
                if (list.Length == 0) Netsh($"interface ipv4 set dnsservers name=\"{name}\" source=dhcp");
                else
                {
                    Netsh($"interface ipv4 set dnsservers name=\"{name}\" source=static address={list[0]} register=primary validate=no");
                    for (int i = 1; i < list.Length; i++) Netsh($"interface ipv4 add dnsservers name=\"{name}\" address={list[i]} index={i + 1} validate=no");
                }
            }
            try { File.Delete(BackupFile); } catch { }
            Flush();
        }

        [DllImport("dnsapi.dll")] static extern bool DnsFlushResolverCache();
        public static void Flush() { try { DnsFlushResolverCache(); } catch { } }
    }

    /// <summary>Speed test (Cloudflare's speed endpoints) and site probes, direct or through V2Link.</summary>
    static class NetTest
    {
        static CancellationTokenSource _cts;

        static HttpClient Client(int proxyPort, int timeoutSec, bool redirects = true)
        {
            var h = new HttpClientHandler { UseProxy = proxyPort > 0, AllowAutoRedirect = redirects, AutomaticDecompression = DecompressionMethods.None };
            if (proxyPort > 0) h.Proxy = new WebProxy("127.0.0.1", proxyPort);
            var c = new HttpClient(h) { Timeout = TimeSpan.FromSeconds(timeoutSec) };
            c.DefaultRequestHeaders.UserAgent.ParseAdd("Mozilla/5.0 (Windows NT 10.0; Win64; x64) V2Link");
            c.DefaultRequestHeaders.ExpectContinue = false; // otherwise the server can answer before the upload body is sent
            return c;
        }

        public static void Stop() { try { _cts?.Cancel(); } catch { } }

        // what uploads send: random, so nothing on the way can compress it; one block for all tests, however many run together
        static readonly Lazy<byte[]> Noise = new Lazy<byte[]>(() => { var b = new byte[8 * 1024 * 1024]; new Random().NextBytes(b); return b; });
        // where downloads come from; the later ones are for when the first turns a server's address away ("too many requests")
        static readonly string[] Sources = { "https://speed.cloudflare.com/__down?bytes=50000000", "https://cachefly.cachefly.net/50mb.test", "https://fsn1-speed.hetzner.com/100MB.bin", "https://proof.ovh.net/files/100Mb.dat" };

        /// <summary>
        /// kind: ping | down | up. Reports progress through report(mbps, fraction).
        /// </summary>
        public static async Task<Dictionary<string, object>> Speed(string kind, int proxyPort, int seconds, Action<Dictionary<string, object>> report, CancellationTokenSource own = null)
        {
            // server tests bring their own cancel token, so they don't stop (or get stopped by) the Tools speed test
            CancellationTokenSource cts;
            if (own != null) cts = CancellationTokenSource.CreateLinkedTokenSource(own.Token);
            else { Stop(); cts = _cts = new CancellationTokenSource(); }
            report = report ?? (_ => { });
            seconds = Math.Max(2, Math.Min(seconds, 20));
            using (var c = Client(proxyPort, seconds + 15))
            {
                if (kind == "ping")
                {
                    var times = new List<double>();
                    for (int i = 0; i < 8 && !cts.IsCancellationRequested; i++)
                    {
                        if (i >= 2 && times.Count == 0) break; // a server that answered nothing twice is down: don't wait for the others
                        var sw = Stopwatch.StartNew();
                        try
                        {
                            using (var one = CancellationTokenSource.CreateLinkedTokenSource(cts.Token))
                            {
                                one.CancelAfter(8000);
                                using (var r = await c.GetAsync("https://speed.cloudflare.com/__down?bytes=0", HttpCompletionOption.ResponseHeadersRead, one.Token))
                                    if (r.IsSuccessStatusCode) times.Add(sw.Elapsed.TotalMilliseconds);
                            }
                        }
                        catch (Exception) when (!cts.IsCancellationRequested) { }
                        report(new Dictionary<string, object> { ["kind"] = "ping", ["p"] = (i + 1) / 8.0, ["ms"] = times.Count > 0 ? (object)(int)times.Min() : null });
                    }
                    if (times.Count == 0) throw new Exception("Speed test server did not answer");
                    var warm = times.Count > 1 ? times.Skip(1).ToList() : times; // the first request includes the TLS handshake
                    double avg = warm.Average();
                    double jitter = warm.Count > 1 ? warm.Zip(warm.Skip(1), (a, b) => Math.Abs(a - b)).Average() : 0;
                    return new Dictionary<string, object> { ["ms"] = (int)warm.Min(), ["avg"] = (int)avg, ["jitter"] = (int)jitter, ["first"] = (int)times[0], ["lost"] = 8 - times.Count };
                }

                long total = 0;
                var start = Stopwatch.StartNew();
                var deadline = TimeSpan.FromSeconds(seconds);
                string error = null;
                int src = 0;
                // upload: .NET sends a request body only after buffering it, so bytes count when each request completes;
                // request sizes grow while they finish quickly, so slow and fast links both get many samples
                var upData = Noise.Value;
                long upDoneAt = 0; // ms of the last completed upload
                var workers = Enumerable.Range(0, 4).Select(async w =>
                {
                    var buf = new byte[64 * 1024];
                    int upSize = 64 * 1024; // grows with every piece that is through quickly
                    while (start.Elapsed < deadline && !cts.IsCancellationRequested)
                    {
                        try
                        {
                            if (kind == "down")
                            {
                                int at = src;
                                using (var r = await c.GetAsync(Sources[at], HttpCompletionOption.ResponseHeadersRead, cts.Token))
                                {
                                    if (!r.IsSuccessStatusCode) Interlocked.CompareExchange(ref src, (at + 1) % Sources.Length, at);
                                    r.EnsureSuccessStatusCode();
                                    using (var s = await r.Content.ReadAsStreamAsync())
                                    {
                                        int n;
                                        while (start.Elapsed < deadline && (n = await s.ReadAsync(buf, 0, buf.Length, cts.Token)) > 0) Interlocked.Add(ref total, n);
                                    }
                                }
                            }
                            else
                            {
                                var content = new ByteArrayContent(upData, 0, upSize);
                                content.Headers.ContentType = new System.Net.Http.Headers.MediaTypeHeaderValue("application/octet-stream");
                                var t0 = start.Elapsed;
                                using (var r = await c.PostAsync("https://speed.cloudflare.com/__up", content, cts.Token)) r.EnsureSuccessStatusCode();
                                Interlocked.Add(ref total, upSize);
                                Interlocked.Exchange(ref upDoneAt, (long)start.Elapsed.TotalMilliseconds);
                                var took = (start.Elapsed - t0).TotalSeconds;
                                if (took < 1.5) upSize = Math.Min(upSize * (took < 0.6 ? 4 : 2), upData.Length);
                            }
                        }
                        catch (Exception e) when (!cts.IsCancellationRequested && start.Elapsed < deadline)
                        {
                            error = e.InnerException?.Message ?? e.Message;
                            if (Interlocked.Read(ref total) == 0) await Task.Delay(500);
                        }
                        catch { break; }
                    }
                }).ToArray();

                // progress: speed over the last second
                long lastBytes = 0; double lastT = 0; double peak = 0;
                var samples = new List<double>();
                while (!workers.All(t => t.IsCompleted))
                {
                    await Task.Delay(250);
                    double t = start.Elapsed.TotalSeconds; long b = Interlocked.Read(ref total);
                    if (t - lastT >= 0.5)
                    {
                        double mbps = kind == "up" ? b * 8 / t / 1e6 : (b - lastBytes) * 8 / (t - lastT) / 1e6;
                        lastBytes = b; lastT = t;
                        if (t > 1.5) samples.Add(mbps); // skip the ramp-up
                        peak = Math.Max(peak, mbps);
                        report(new Dictionary<string, object> { ["kind"] = kind, ["p"] = Math.Min(1, t / seconds), ["mbps"] = Math.Round(mbps, 2), ["bytes"] = b });
                    }
                    if (t > seconds + 3) { cts.Cancel(); break; }
                }
                try { await Task.WhenAll(workers); } catch { }
                long all = Interlocked.Read(ref total);
                if (all == 0) throw new Exception(cts.IsCancellationRequested && error == null ? "Stopped" : "Speed test failed: " + (error ?? "no data"));
                samples.Sort();
                double result;
                if (kind == "up") result = all * 8 / Math.Max(0.5, Interlocked.Read(ref upDoneAt) / 1000.0) / 1e6; // bytes that finished ÷ time until they finished
                // download: the typical speed after ramp-up (upper half average) — what a long download would get
                else result = samples.Count >= 4 ? samples.Skip(samples.Count / 2).Average() : all * 8 / start.Elapsed.TotalSeconds / 1e6;
                return new Dictionary<string, object> { ["mbps"] = Math.Round(result, 2), ["peak"] = Math.Round(peak, 2), ["bytes"] = all, ["seconds"] = Math.Round(start.Elapsed.TotalSeconds, 1) };
            }
        }

        /// <summary>
        /// The first port of a free block: every port of it can be opened right now. The usual place is tried first; other programs,
        /// a second V2Link and ranges Windows keeps for itself (Hyper-V) can be in the way.
        /// </summary>
        public static int FreePorts(int count, int from)
        {
            foreach (var b in new[] { from, from + 1000, 20840, 23840, 28840, 33840, 38840, 43840 })
            {
                var open = new List<TcpListener>();
                try
                {
                    var used = new HashSet<int>(System.Net.NetworkInformation.IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners().Select(e => e.Port));
                    if (Enumerable.Range(b, count).Any(used.Contains)) continue;
                    for (int i = 0; i < count; i++) { var l = new TcpListener(IPAddress.Loopback, b + i); l.Start(); open.Add(l); }
                    return b;
                }
                catch (SocketException) { }
                finally { foreach (var l in open) try { l.Stop(); } catch { } }
            }
            throw new Exception("No free ports for the test");
        }

        /// <summary>One HTTP(S) request: status, time and what went wrong (reset, timeout, certificate…).</summary>
        public static async Task<Dictionary<string, object>> Probe(string url, int proxyPort, int timeoutMs)
        {
            var d = new Dictionary<string, object> { ["url"] = url };
            using (var c = Client(proxyPort, Math.Max(2, timeoutMs / 1000), false))
            {
                var sw = Stopwatch.StartNew();
                try
                {
                    using (var cts = new CancellationTokenSource(timeoutMs))
                    using (var r = await c.GetAsync(url, HttpCompletionOption.ResponseHeadersRead, cts.Token))
                    {
                        d["ms"] = (int)sw.ElapsedMilliseconds;
                        d["status"] = (int)r.StatusCode;
                        d["server"] = r.Headers.Server?.ToString() ?? "";
                        d["location"] = r.Headers.Location?.ToString() ?? "";
                        if (proxyPort > 0 && r.StatusCode == HttpStatusCode.ServiceUnavailable && string.IsNullOrEmpty(d.Str("server"))) d["error"] = "V2Link could not reach the site";
                        else d["ok"] = true;
                    }
                }
                catch (TaskCanceledException) { d["ms"] = (int)sw.ElapsedMilliseconds; d["error"] = "Timed out"; }
                catch (Exception e)
                {
                    d["ms"] = (int)sw.ElapsedMilliseconds;
                    var inner = e; while (inner.InnerException != null) inner = inner.InnerException;
                    var m = inner.Message;
                    if (inner is SocketException se) m = se.SocketErrorCode == SocketError.ConnectionReset ? "Connection reset (filtered)" : se.SocketErrorCode == SocketError.HostNotFound ? "Name not found" : m;
                    else if (m.Contains("forcibly closed") || m.Contains("connection was closed")) m = "Connection reset (filtered)";
                    else if (m.Contains("trust relationship") || m.Contains("certificate")) m = "Wrong certificate (intercepted)";
                    d["error"] = m;
                }
            }
            return d;
        }
    }
}
