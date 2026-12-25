using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Http;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// The second Xray process that runs V2Link LAN (hosting a network and/or the networks you joined).
    /// It is independent of the VPN connection: the VPN can be on or off.
    /// </summary>
    sealed class LanCore
    {
        public static readonly LanCore I = new LanCore();

        Process _proc;
        bool _stopping;
        readonly object _lock = new object();
        readonly StringBuilder _err = new StringBuilder();
        static readonly HttpClient Local = new HttpClient(new HttpClientHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(2) };

        public int MetricsPort { get; private set; }
        public bool Tun { get; private set; }
        public DateTime StartedAt { get; private set; }
        public bool Running { get { lock (_lock) return _proc != null && !_proc.HasExited; } }
        public event Action<string> Crashed;

        static string ConfigPath => Path.Combine(Paths.RunDir, "lan.json");
        public static string LogPath => Path.Combine(Paths.LogDir, "lan.log");

        public async Task Start(string config, int metricsPort, bool tun)
        {
            Stop();
            if (!File.Exists(Paths.Xray)) throw new Exception("Xray core is missing.");
            if (tun && !Sys.IsAdmin) throw new Exception("The LAN adapter needs administrator rights.");
            File.WriteAllText(ConfigPath, config, new UTF8Encoding(false));
            try { if (File.Exists(LogPath) && new FileInfo(LogPath).Length > 2_000_000) File.Delete(LogPath); } catch { }
            var psi = new ProcessStartInfo(Paths.Xray, $"run -c \"{ConfigPath}\"")
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8, WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;
            lock (_err) _err.Clear();
            var p = new Process { StartInfo = psi, EnableRaisingEvents = true };
            p.OutputDataReceived += (s, e) => OnLine(e.Data);
            p.ErrorDataReceived += (s, e) => OnLine(e.Data);
            p.Exited += OnExited;
            _stopping = false;
            p.Start();
            Job.Add(p);
            p.BeginOutputReadLine(); p.BeginErrorReadLine();
            lock (_lock) _proc = p;
            MetricsPort = metricsPort; Tun = tun; StartedAt = DateTime.UtcNow;
            for (int i = 0; i < (tun ? 30 : 12); i++)
            {
                await Task.Delay(150);
                if (p.HasExited) break;
            }
            if (p.HasExited)
            {
                lock (_lock) _proc = null;
                throw new Exception("V2Link LAN stopped: " + LastError());
            }
            Log.Write($"LAN started (pid {p.Id}, adapter {(tun ? "on" : "off")})");
        }

        public void Stop()
        {
            Process p;
            lock (_lock) { p = _proc; _proc = null; }
            _stopping = true;
            if (p == null) return;
            try { if (!p.HasExited) { p.Kill(); p.WaitForExit(4000); } } catch (Exception e) { Log.Error("Lan.Stop", e); }
            finally { p.Dispose(); }
            Log.Write("LAN stopped");
        }

        void OnExited(object sender, EventArgs e)
        {
            if (_stopping) return;
            lock (_lock) { if (_proc != sender) return; _proc = null; }
            Log.Write("LAN exited unexpectedly: " + LastError());
            Task.Run(async () => { await Task.Delay(200); Crashed?.Invoke(LastError()); });
        }

        void OnLine(string line)
        {
            if (line == null) return;
            lock (_err) { _err.AppendLine(line); if (_err.Length > 32_000) _err.Remove(0, _err.Length - 24_000); }
            try { File.AppendAllText(LogPath, line + Environment.NewLine, Encoding.UTF8); } catch { }
        }

        public string LastError()
        {
            string t; lock (_err) t = _err.ToString();
            var lines = t.Split('\n').Select(x => x.Trim()).Where(x => x.Length > 0 && !x.StartsWith("Xray ") && !x.StartsWith("A unified") && !x.Contains("Reading config")).ToList();
            return lines.Count == 0 ? "no output" : string.Join("\n", lines.Skip(Math.Max(0, lines.Count - 4)));
        }

        public async Task<object> Stats()
        {
            if (!Running || MetricsPort <= 0) return null;
            try { return Json.Obj(await Local.GetStringAsync($"http://127.0.0.1:{MetricsPort}/debug/vars")).Dict("stats"); }
            catch { return null; }
        }
    }

    static class LanTools
    {
        /// <summary>A REALITY key pair from "xray x25519".</summary>
        public static Dictionary<string, object> X25519()
        {
            var psi = new ProcessStartInfo(Paths.Xray, "x25519") { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true };
            using (var p = Process.Start(psi))
            {
                var text = p.StandardOutput.ReadToEnd();
                p.WaitForExit(5000);
                string Get(params string[] keys)
                {
                    foreach (var line in text.Split('\n'))
                        foreach (var k in keys)
                            if (line.TrimStart().StartsWith(k, StringComparison.OrdinalIgnoreCase)) return line.Substring(line.IndexOf(':') + 1).Trim();
                    return null;
                }
                var priv = Get("PrivateKey", "Private key");
                var pub = Get("Password", "PublicKey", "Public key");
                if (string.IsNullOrEmpty(priv) || string.IsNullOrEmpty(pub)) throw new Exception("Could not create keys: " + text);
                return new Dictionary<string, object> { ["privateKey"] = priv, ["publicKey"] = pub };
            }
        }

        /// <summary>This PC's address on its home network (the adapter with the default gateway).</summary>
        public static string LocalIp()
        {
            foreach (var n in NetworkInterface.GetAllNetworkInterfaces())
            {
                if (n.OperationalStatus != OperationalStatus.Up || n.Description.StartsWith("V2Link") || n.NetworkInterfaceType == NetworkInterfaceType.Loopback) continue;
                var ip = n.GetIPProperties();
                if (!ip.GatewayAddresses.Any(g => g.Address.AddressFamily == AddressFamily.InterNetwork && !g.Address.Equals(IPAddress.Any))) continue;
                var a = ip.UnicastAddresses.FirstOrDefault(x => x.Address.AddressFamily == AddressFamily.InterNetwork);
                if (a != null) return a.Address.ToString();
            }
            return null;
        }

        /// <summary>The address the internet sees (asked without the VPN).</summary>
        public static async Task<string> PublicIp()
        {
            using (var c = new HttpClient(new HttpClientHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(8) })
            {
                foreach (var url in new[] { "https://api.ipify.org", "https://www.cloudflare.com/cdn-cgi/trace", "https://icanhazip.com" })
                {
                    try
                    {
                        var body = (await c.GetStringAsync(url)).Trim();
                        if (url.Contains("trace")) body = body.Split('\n').Select(l => l.Trim()).FirstOrDefault(l => l.StartsWith("ip="))?.Substring(3) ?? "";
                        if (IPAddress.TryParse(body, out _)) return body;
                    }
                    catch { }
                }
            }
            return null;
        }

        /// <summary>Asks the router (UPnP) to forward a port to this PC. Returns the router's internet address or throws.</summary>
        public static Task<Dictionary<string, object>> Upnp(int port, bool on, string proto = "TCP")
        {
            var tcs = new TaskCompletionSource<Dictionary<string, object>>();
            var th = new Thread(() =>
            {
                try
                {
                    dynamic nat = Activator.CreateInstance(Type.GetTypeFromProgID("HNetCfg.NATUPnP"));
                    dynamic maps = nat.StaticPortMappingCollection;
                    if (maps == null) throw new Exception("Your router did not answer. Turn on UPnP in the router, or forward the port by hand.");
                    try { maps.Remove(port, proto); } catch { }
                    var r = new Dictionary<string, object> { ["ok"] = true };
                    if (on)
                    {
                        var local = LocalIp() ?? throw new Exception("No network connection");
                        dynamic m = maps.Add(port, proto, port, local, true, "V2Link LAN");
                        try { r["external"] = (string)m.ExternalIPAddress; } catch { }
                        r["local"] = local;
                    }
                    tcs.TrySetResult(r);
                }
                catch (Exception e) { tcs.TrySetException(e is System.Runtime.InteropServices.COMException ? new Exception("The router refused the port forward (UPnP). Forward the port by hand.") : e); }
            }) { IsBackground = true };
            th.SetApartmentState(ApartmentState.STA);
            th.Start();
            return Task.WhenAny(tcs.Task, Task.Delay(15000)).ContinueWith(t =>
            {
                if (t.Result != tcs.Task) throw new Exception("The router did not answer (UPnP). Forward the port by hand.");
                return tcs.Task.Result;
            });
        }

        /// <summary>Lets friends reach the hosting port through Windows Firewall (admin).</summary>
        public static bool FirewallAllow(int port, bool on)
        {
            if (!Sys.IsAdmin) return false;
            Run("netsh.exe", "advfirewall firewall delete rule name=\"V2Link LAN\"");
            if (on) Run("netsh.exe", $"advfirewall firewall add rule name=\"V2Link LAN\" dir=in action=allow protocol=TCP localport={port} program=\"{Paths.Xray}\" enable=yes");
            return true;
        }

        internal static int Run(string exe, string args)
        {
            try
            {
                var psi = new ProcessStartInfo(exe, args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true };
                using (var p = Process.Start(psi)) { p.StandardOutput.ReadToEnd(); p.WaitForExit(10000); return p.ExitCode; }
            }
            catch { return -1; }
        }
    }
}
