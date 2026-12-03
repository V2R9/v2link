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
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>
    /// V2Link for Chrome talks to this exe through Native Messaging (the same protocol as the old PowerShell helper),
    /// so installing V2Link for Windows is all the extension needs. Each Chrome connection runs its own Xray, which
    /// stops when Chrome closes.
    /// </summary>
    static class NativeHost
    {
        public const string Name = "com.v2chrome.host"; // keep: older installs use this name
        static readonly string[] Origins =
        {
            "chrome-extension://hmlmoegjpjafonephabhgnhdgphmlhkp/", // V2Link for Chrome (shared package)
            "chrome-extension://glokocacbockfeekejjpgidpabbnpmkl/", // Chrome Web Store id
        };
        static readonly string[] Browsers =
        {
            @"Software\Google\Chrome", @"Software\Microsoft\Edge", @"Software\BraveSoftware\Brave-Browser",
            @"Software\Chromium", @"Software\Vivaldi", @"Software\Yandex\YandexBrowser",
        };

        static string ManifestPath => Path.Combine(Paths.DataDir, "browser-host.json");
        static string ConfigPath => Path.Combine(Paths.RunDir, "chrome.json");
        static string LogPath => Path.Combine(Paths.LogDir, "chrome-xray.log");
        static string PidPath => Path.Combine(Paths.RunDir, "chrome-xray.pid");

        /// <summary>Chrome starts a native host with the extension's origin as an argument.</summary>
        public static bool IsLaunch(string[] args) => args.Any(a => a.StartsWith("chrome-extension://", StringComparison.OrdinalIgnoreCase));

        // ---------- registration ----------
        public static bool Registered()
        {
            try
            {
                using (var k = Registry.CurrentUser.OpenSubKey(Browsers[0] + @"\NativeMessagingHosts\" + Name))
                    return k != null && string.Equals(k.GetValue("") as string, ManifestPath, StringComparison.OrdinalIgnoreCase) && File.Exists(ManifestPath);
            }
            catch { return false; }
        }

        /// <summary>Lets Chrome, Edge, Brave… start this exe for the V2Link extension (current user only).</summary>
        public static void Register(bool on)
        {
            if (on)
            {
                var manifest = new Dictionary<string, object>
                {
                    ["name"] = Name, ["description"] = "V2Link for Windows", ["path"] = Paths.ExePath, ["type"] = "stdio",
                    ["allowed_origins"] = Origins,
                };
                File.WriteAllText(ManifestPath, Json.Stringify(manifest), new UTF8Encoding(false));
            }
            foreach (var b in Browsers)
            {
                var key = b + @"\NativeMessagingHosts\" + Name;
                try
                {
                    if (on) using (var k = Registry.CurrentUser.CreateSubKey(key)) k.SetValue("", ManifestPath);
                    else
                    {
                        // only remove what points at V2Link for Windows (never the old helper's registration)
                        string cur;
                        using (var k = Registry.CurrentUser.OpenSubKey(key)) cur = k?.GetValue("") as string;
                        if (string.Equals(cur, ManifestPath, StringComparison.OrdinalIgnoreCase)) Registry.CurrentUser.DeleteSubKeyTree(key, false);
                    }
                }
                catch (Exception e) { Log.Error("NativeHost.Register " + b, e); }
            }
            if (!on) try { File.Delete(ManifestPath); } catch { }
        }

        // ---------- the host ----------
        static Process _proc;
        static readonly UTF8Encoding Utf8 = new UTF8Encoding(false);

        public static void Run()
        {
            var stdin = Console.OpenStandardInput();
            var stdout = Console.OpenStandardOutput();
            try
            {
                while (true)
                {
                    var lenBuf = ReadExact(stdin, 4);
                    if (lenBuf == null) break;
                    int len = BitConverter.ToInt32(lenBuf, 0);
                    if (len <= 0 || len > 16 * 1024 * 1024) break;
                    var body = ReadExact(stdin, len);
                    if (body == null) break;
                    Dictionary<string, object> res;
                    object id = null;
                    try
                    {
                        var msg = Json.Obj(Utf8.GetString(body));
                        msg.TryGetValue("id", out id);
                        res = Handle(msg);
                    }
                    catch (Exception e) { res = new Dictionary<string, object> { ["ok"] = false, ["error"] = e.Message }; }
                    res["id"] = id;
                    var outBytes = Utf8.GetBytes(Json.Stringify(res));
                    stdout.Write(BitConverter.GetBytes(outBytes.Length), 0, 4);
                    stdout.Write(outBytes, 0, outBytes.Length);
                    stdout.Flush();
                }
            }
            finally { StopCore(); } // Chrome closed the connection
        }

        static byte[] ReadExact(Stream s, int n)
        {
            var buf = new byte[n];
            int off = 0;
            while (off < n)
            {
                int r = s.Read(buf, off, n - off);
                if (r <= 0) return null;
                off += r;
            }
            return buf;
        }

        static Dictionary<string, object> Ok(params (string k, object v)[] kv)
        {
            var d = new Dictionary<string, object> { ["ok"] = true };
            foreach (var (k, v) in kv) d[k] = v;
            return d;
        }

        static Dictionary<string, object> Handle(Dictionary<string, object> m)
        {
            switch (m.Str("cmd"))
            {
                case "start": return StartCore(m.Str("config", ""));
                case "stop": StopCore(); return Ok();
                case "status": return Ok(("running", _proc != null && !_proc.HasExited));
                case "ping":
                    return Ok(("dir", Paths.CoreDir), ("xray", File.Exists(Paths.Xray)), ("version", XrayVersion()),
                              ("desktop", true), ("app", System.Windows.Forms.Application.ProductVersion));
                case "tcping": return Ok(("results", TcPing(m.List("targets"))));
                case "log": return Ok(("log", Log.Tail(LogPath, 60)));
                default: return new Dictionary<string, object> { ["ok"] = false, ["error"] = "unknown cmd: " + m.Str("cmd") };
            }
        }

        static string XrayVersion()
        {
            if (!File.Exists(Paths.Xray)) return "";
            try
            {
                var psi = new ProcessStartInfo(Paths.Xray, "version") { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true };
                using (var p = Process.Start(psi))
                {
                    var line = p.StandardOutput.ReadLine();
                    p.WaitForExit(5000);
                    return line ?? "";
                }
            }
            catch { return ""; }
        }

        static Dictionary<string, object> StartCore(string config)
        {
            if (!File.Exists(Paths.Xray))
            {
                try { Bundle.ExtractCore(); } catch { }
                if (!File.Exists(Paths.Xray)) return new Dictionary<string, object> { ["ok"] = false, ["error"] = "Xray core is missing. Open V2Link for Windows once to install it." };
            }
            StopCore();
            // the extension's local ports must be free (V2Link for Windows uses its own ports)
            try
            {
                foreach (var ib in (Json.Obj(config).List("inbounds") ?? new List<object>()).OfType<Dictionary<string, object>>())
                {
                    int port = ib.Int("port");
                    if (port > 0 && PortBusy(port))
                        return new Dictionary<string, object> { ["ok"] = false, ["error"] = $"Port {port} is already in use by another app (maybe V2Link for Windows or v2rayN). Choose another port in the extension's Settings." };
                }
            }
            catch { }
            File.WriteAllText(ConfigPath, config, Utf8);
            try { if (File.Exists(LogPath) && new FileInfo(LogPath).Length > 2_000_000) File.Delete(LogPath); } catch { }
            var psi = new ProcessStartInfo(Paths.Xray, $"run -c \"{ConfigPath}\"")
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true, RedirectStandardInput = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8, WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;
            var lines = new StringBuilder();
            DataReceivedEventHandler onLine = (s, e) =>
            {
                if (e.Data == null) return;
                lock (lines) lines.AppendLine(e.Data);
                try { File.AppendAllText(LogPath, e.Data + Environment.NewLine, Encoding.UTF8); } catch { }
            };
            var p = new Process { StartInfo = psi };
            p.OutputDataReceived += onLine; p.ErrorDataReceived += onLine;
            p.Start();
            Job.Add(p); // dies with this host
            p.BeginOutputReadLine(); p.BeginErrorReadLine();
            if (p.WaitForExit(1200))
            {
                Thread.Sleep(200);
                string tail; lock (lines) tail = lines.ToString().Trim();
                var last = string.Join("\n", tail.Split('\n').Select(x => x.Trim()).Where(x => x.Length > 0 && !x.StartsWith("Xray ") && !x.StartsWith("A unified") && !x.Contains("Reading config")).Reverse().Take(6).Reverse());
                return new Dictionary<string, object> { ["ok"] = false, ["error"] = $"Xray exited (code {p.ExitCode}):\n{last}" };
            }
            _proc = p;
            try { File.WriteAllText(PidPath, p.Id.ToString()); } catch { }
            return Ok(("pid", p.Id));
        }

        static void StopCore()
        {
            try { if (_proc != null && !_proc.HasExited) { _proc.Kill(); _proc.WaitForExit(3000); } } catch { }
            _proc = null;
            // an Xray left by a host that crashed
            try
            {
                if (File.Exists(PidPath) && int.TryParse(File.ReadAllText(PidPath).Trim(), out var pid))
                {
                    try { using (var old = Process.GetProcessById(pid)) if (old.ProcessName.Equals("xray", StringComparison.OrdinalIgnoreCase) && old.MainModule.FileName.Equals(Paths.Xray, StringComparison.OrdinalIgnoreCase)) old.Kill(); }
                    catch { }
                }
                File.Delete(PidPath);
            }
            catch { }
        }

        static bool PortBusy(int port)
        {
            try { var l = new TcpListener(IPAddress.Loopback, port); l.Start(); l.Stop(); return false; }
            catch { return true; }
        }

        static Dictionary<string, object> TcPing(List<object> targets)
        {
            var res = new Dictionary<string, object>();
            var tasks = (targets ?? new List<object>()).OfType<Dictionary<string, object>>().Select(async t =>
            {
                var id = t.Str("id", "");
                var sw = Stopwatch.StartNew();
                using (var c = new TcpClient())
                {
                    try
                    {
                        var conn = c.ConnectAsync(t.Str("host", ""), t.Int("port"));
                        if (await Task.WhenAny(conn, Task.Delay(4000)) == conn && !conn.IsFaulted) lock (res) res[id] = (int)sw.ElapsedMilliseconds;
                        else lock (res) res[id] = -1;
                    }
                    catch { lock (res) res[id] = -1; }
                }
            }).ToArray();
            Task.WaitAll(tasks, 6000);
            return res;
        }
    }

    /// <summary>Opens vless://, vmess://, ss://, … links and V2Link invites in V2Link (Windows "default app for links").</summary>
    static class LinkHandler
    {
        public static readonly string[] Own = { "v2link", "v2lan" };
        public static readonly string[] Proxy = { "vless", "vmess", "trojan", "ss", "ssconf", "hysteria2", "hy2" };

        public static bool IsLink(string a) => a != null && (Own.Concat(Proxy)).Any(s => a.StartsWith(s + "://", StringComparison.OrdinalIgnoreCase));
        public static string FromArgs(string[] args) => args.FirstOrDefault(IsLink);

        static string Command => $"\"{Paths.ExePath}\" \"%1\"";

        public static bool IsOurs(string scheme)
        {
            try
            {
                using (var k = Registry.CurrentUser.OpenSubKey($@"Software\Classes\{scheme}\shell\open\command"))
                    return string.Equals(k?.GetValue("") as string, Command, StringComparison.OrdinalIgnoreCase);
            }
            catch { return false; }
        }

        public static void Register(IEnumerable<string> schemes, bool on)
        {
            foreach (var s in schemes)
            {
                try
                {
                    if (on)
                    {
                        using (var k = Registry.CurrentUser.CreateSubKey($@"Software\Classes\{s}"))
                        {
                            k.SetValue("", "URL:" + s + " link (V2Link)");
                            k.SetValue("URL Protocol", "");
                            using (var ic = k.CreateSubKey("DefaultIcon")) ic.SetValue("", $"\"{Paths.ExePath}\",0");
                            using (var c = k.CreateSubKey(@"shell\open\command")) c.SetValue("", Command);
                        }
                    }
                    else if (IsOurs(s)) Registry.CurrentUser.DeleteSubKeyTree($@"Software\Classes\{s}", false);
                }
                catch (Exception e) { Log.Error("LinkHandler " + s, e); }
            }
        }
    }
}
