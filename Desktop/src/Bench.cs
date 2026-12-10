using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// Server tests: a separate Xray process (xray-test.exe) with one HTTP and one SOCKS port per server, so every server
    /// can be measured on its own while the VPN keeps running. Plus a UDP round-trip test and the live server switch.
    /// </summary>
    sealed class Bench
    {
        public static readonly Bench I = new Bench();

        Process _proc;
        readonly object _lock = new object();
        readonly StringBuilder _err = new StringBuilder();
        public CancellationTokenSource Cts { get; private set; } = new CancellationTokenSource();

        static string ConfigPath => Path.Combine(Paths.RunDir, "bench.json");

        /// <summary>Copies xray.exe to xray-test.exe when it is missing or out of date.</summary>
        static void EnsureExe()
        {
            var src = new FileInfo(Paths.Xray);
            if (!src.Exists) throw new Exception("Xray core is missing.");
            var dst = new FileInfo(Paths.XrayTest);
            if (dst.Exists && dst.Length == src.Length && dst.LastWriteTimeUtc >= src.LastWriteTimeUtc) return;
            File.Copy(src.FullName, dst.FullName, true);
        }

        public async Task Start(string config, int waitPort)
        {
            Stop();
            EnsureExe();
            Cts = new CancellationTokenSource();
            File.WriteAllText(ConfigPath, config, new UTF8Encoding(false));
            var psi = new ProcessStartInfo(Paths.XrayTest, $"run -c \"{ConfigPath}\"")
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8, WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;
            lock (_err) _err.Clear();
            var p = new Process { StartInfo = psi };
            p.OutputDataReceived += (s, e) => OnLine(e.Data);
            p.ErrorDataReceived += (s, e) => OnLine(e.Data);
            p.Start();
            Job.Add(p);
            p.BeginOutputReadLine(); p.BeginErrorReadLine();
            lock (_lock) _proc = p;
            for (int i = 0; i < 40; i++)
            {
                await Task.Delay(100);
                if (p.HasExited) break;
                if (waitPort > 0 && Listening(waitPort)) break;
            }
            try { File.Delete(ConfigPath); } catch { } // it holds server keys
            if (p.HasExited)
            {
                lock (_lock) _proc = null;
                string t; lock (_err) t = _err.ToString();
                var lines = t.Split('\n').Select(x => x.Trim()).Where(x => x.Length > 0 && !x.StartsWith("Xray ") && !x.StartsWith("A unified") && !x.Contains("Reading config")).ToList();
                throw new Exception("Server test could not start: " + (lines.Count == 0 ? "no output" : lines.Last()));
            }
        }

        public void Stop()
        {
            try { Cts.Cancel(); } catch { }
            Process p;
            lock (_lock) { p = _proc; _proc = null; }
            if (p == null) return;
            try { if (!p.HasExited) { p.Kill(); p.WaitForExit(3000); } } catch { }
            finally { p.Dispose(); }
        }

        void OnLine(string line)
        {
            if (line == null) return;
            lock (_err) { _err.AppendLine(line); if (_err.Length > 16_000) _err.Remove(0, _err.Length - 12_000); }
        }

        static bool Listening(int port)
        {
            try { return System.Net.NetworkInformation.IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners().Any(e => e.Port == port); }
            catch { return false; }
        }

        /// <summary>
        /// UDP round trips through a SOCKS5 port (UDP ASSOCIATE): small DNS questions to a public resolver,
        /// the same kind of traffic as voice chat and games. Returns median, jitter and loss.
        /// </summary>
        public static async Task<Dictionary<string, object>> UdpPing(int socksPort, string target, int count, int timeoutMs, CancellationToken ct)
        {
            var times = new List<double>();
            int lost = 0;
            using (var tcp = new TcpClient())
            {
                var conn = tcp.ConnectAsync(IPAddress.Loopback, socksPort);
                if (await Task.WhenAny(conn, Task.Delay(3000, ct)) != conn) throw new Exception("Test port did not answer");
                await conn;
                var s = tcp.GetStream();
                s.ReadTimeout = 5000;
                await s.WriteAsync(new byte[] { 5, 1, 0 }, 0, 3, ct);
                var b = new byte[512];
                if (await ReadN(s, b, 2, ct) < 2 || b[1] != 0) throw new Exception("SOCKS handshake failed");
                await s.WriteAsync(new byte[] { 5, 3, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10, ct);
                if (await ReadN(s, b, 10, ct) < 10 || b[1] != 0) throw new Exception("This server does not carry UDP");
                int relayPort = b[8] << 8 | b[9];

                using (var udp = new UdpClient(new IPEndPoint(IPAddress.Loopback, 0)))
                {
                    var ip = IPAddress.Parse(target).GetAddressBytes();
                    var hdr = new byte[] { 0, 0, 0, 1, ip[0], ip[1], ip[2], ip[3], 0, 53 };
                    var rnd = new Random();
                    for (int i = 0; i < count && !ct.IsCancellationRequested; i++)
                    {
                        if (i >= 6 && times.Count == 0) break; // no UDP through this server
                        // DNS question for a random name under example.com (never cached, always answered)
                        var name = "v" + rnd.Next(100000, 999999);
                        var q = new List<byte> { (byte)rnd.Next(256), (byte)rnd.Next(256), 1, 0, 0, 1, 0, 0, 0, 0, 0, 0, (byte)name.Length };
                        q.AddRange(Encoding.ASCII.GetBytes(name));
                        q.Add(7); q.AddRange(Encoding.ASCII.GetBytes("example")); q.Add(3); q.AddRange(Encoding.ASCII.GetBytes("com")); q.Add(0);
                        q.AddRange(new byte[] { 0, 1, 0, 1 });
                        var pkt = hdr.Concat(q).ToArray();
                        var sw = Stopwatch.StartNew();
                        await udp.SendAsync(pkt, pkt.Length, new IPEndPoint(IPAddress.Loopback, relayPort));
                        var recv = udp.ReceiveAsync();
                        if (await Task.WhenAny(recv, Task.Delay(timeoutMs, ct)) == recv) { await recv; times.Add(sw.Elapsed.TotalMilliseconds); }
                        else lost++;
                        await Task.Delay(120, ct).ContinueWith(_ => { });
                    }
                }
            }
            if (times.Count == 0) throw new Exception("No UDP answers");
            var sorted = times.OrderBy(x => x).ToList();
            double median = sorted[sorted.Count / 2];
            double jitter = times.Count > 1 ? times.Zip(times.Skip(1), (a, c) => Math.Abs(a - c)).Average() : 0;
            return new Dictionary<string, object>
            {
                ["ms"] = (int)Math.Round(median), ["min"] = (int)Math.Round(sorted[0]), ["max"] = (int)Math.Round(sorted.Last()),
                ["jitter"] = (int)Math.Round(jitter), ["loss"] = (int)Math.Round(100.0 * lost / (lost + times.Count)),
            };
        }

        static async Task<int> ReadN(Stream s, byte[] b, int n, CancellationToken ct)
        {
            int got = 0;
            while (got < n)
            {
                var r = s.ReadAsync(b, got, n - got, ct);
                if (await Task.WhenAny(r, Task.Delay(5000, ct)) != r) return got;
                int k = await r;
                if (k <= 0) return got;
                got += k;
            }
            return got;
        }

        /// <summary>Points a balancer of the running VPN at one server (or back to automatic) without reconnecting.</summary>
        public static string Override(int apiPort, string balancer, string target)
        {
            var args = string.IsNullOrEmpty(target)
                ? $"api bo --server=127.0.0.1:{apiPort} -b {balancer} -r"
                : $"api bo --server=127.0.0.1:{apiPort} -b {balancer} {target}";
            var psi = new ProcessStartInfo(Paths.Xray, args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true };
            using (var p = Process.Start(psi))
            {
                var o = p.StandardOutput.ReadToEndAsync(); var e = p.StandardError.ReadToEndAsync();
                if (!p.WaitForExit(6000)) { try { p.Kill(); } catch { } throw new Exception("Switching servers timed out"); }
                if (p.ExitCode != 0) throw new Exception("Could not switch servers: " + (e.Result + o.Result).Trim());
                return (o.Result + e.Result).Trim();
            }
        }
    }
}
