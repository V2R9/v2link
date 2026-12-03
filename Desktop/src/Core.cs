using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Net.Http;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>Runs and stops Xray, and keeps Windows proxy settings in sync with it.</summary>
    sealed class Core
    {
        public static readonly Core I = new Core();

        Process _proc;
        bool _stopping;
        readonly object _lock = new object();
        readonly StringBuilder _err = new StringBuilder();
        static readonly HttpClient Local = new HttpClient(new HttpClientHandler { UseProxy = false }) { Timeout = TimeSpan.FromSeconds(2) };

        public string Mode { get; private set; } = "";
        public DateTime StartedAt { get; private set; }
        public int SocksPort { get; private set; }
        public int HttpPort { get; private set; }
        public int MetricsPort { get; private set; }
        public bool Running { get { lock (_lock) return _proc != null && !_proc.HasExited; } }
        public int Pid { get { lock (_lock) return _proc != null && !_proc.HasExited ? _proc.Id : 0; } }

        /// <summary>Raised when Xray stops by itself (crash, bad config). Argument: last error lines.</summary>
        public event Action<string> Crashed;

        public static string ConfigPath => Path.Combine(Paths.RunDir, "config.json");
        public static string AccessLog => Path.Combine(Paths.RunDir, "access.log");
        public static string ErrorLog => Path.Combine(Paths.LogDir, "xray.log");

        public string Version()
        {
            if (!File.Exists(Paths.Xray)) return null;
            try
            {
                var psi = new ProcessStartInfo(Paths.Xray, "version") { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true };
                using (var p = Process.Start(psi))
                {
                    var line = p.StandardOutput.ReadLine() ?? "";
                    p.WaitForExit(3000);
                    var parts = line.Split(' ');
                    return parts.Length > 1 ? parts[1] : line;
                }
            }
            catch { return null; }
        }

        /// <summary>Runs "xray run -test" on a config; returns null when valid, else the error text.</summary>
        public string Test(string configJson)
        {
            var f = Path.Combine(Paths.RunDir, "test.json");
            File.WriteAllText(f, configJson, new UTF8Encoding(false));
            var psi = new ProcessStartInfo(Paths.Xray, $"run -test -c \"{f}\"")
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
                WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;
            using (var p = Process.Start(psi))
            {
                var outTask = p.StandardOutput.ReadToEndAsync();
                var errTask = p.StandardError.ReadToEndAsync();
                if (!p.WaitForExit(15000)) { try { p.Kill(); } catch { } return "Config test timed out"; }
                var all = outTask.Result + errTask.Result;
                try { File.Delete(f); } catch { }
                return p.ExitCode == 0 ? null : Clean(all);
            }
        }

        /// <summary>Starts Xray with the given config. mode: "proxy" (system proxy), "tun" or "manual" (ports only).</summary>
        public async Task Start(string configJson, string mode, int socksPort, int httpPort, int metricsPort, string bypass)
        {
            Stop();
            if (!File.Exists(Paths.Xray)) throw new Exception("Xray core is missing. Open Settings → Core and download it.");
            if (mode == "tun")
            {
                if (!Sys.IsAdmin) throw new Exception("TUN mode needs administrator rights. Use “Restart as Administrator”.");
                if (!File.Exists(Path.Combine(Paths.CoreDir, "wintun.dll"))) throw new Exception("wintun.dll is missing. Open Settings → Core and download it.");
            }
            foreach (var port in new[] { socksPort, httpPort, metricsPort })
                if (port > 0 && PortBusy(port)) throw new Exception($"Port {port} is already in use by another program. Change it in Settings.");

            File.WriteAllText(ConfigPath, configJson, new UTF8Encoding(false));
            try { if (File.Exists(AccessLog) && new FileInfo(AccessLog).Length > 4_000_000) File.Delete(AccessLog); } catch { }

            var psi = new ProcessStartInfo(Paths.Xray, $"run -c \"{ConfigPath}\"")
            {
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8,
                WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;

            lock (_err) _err.Clear();
            var p = new Process { StartInfo = psi, EnableRaisingEvents = true };
            p.OutputDataReceived += (s, e) => OnLine(e.Data);
            p.ErrorDataReceived += (s, e) => OnLine(e.Data);
            p.Exited += OnExited;
            _stopping = false;
            p.Start();
            Job.Add(p);   // Xray dies with V2Link even if V2Link crashes
            p.BeginOutputReadLine();
            p.BeginErrorReadLine();
            lock (_lock) _proc = p;

            Mode = mode; SocksPort = socksPort; HttpPort = httpPort; MetricsPort = metricsPort;
            StartedAt = DateTime.UtcNow;

            // wait until the core is listening (or died)
            var deadline = DateTime.UtcNow.AddSeconds(mode == "tun" ? 12 : 6);
            while (DateTime.UtcNow < deadline)
            {
                await Task.Delay(150);
                if (p.HasExited) break;
                if (PortBusy(socksPort) && (mode != "tun" || DateTime.UtcNow - StartedAt > TimeSpan.FromSeconds(1.5))) break;
            }
            if (p.HasExited)
            {
                lock (_lock) _proc = null;
                await Task.Delay(100);
                throw new Exception("Xray stopped: " + LastError());
            }

            if (mode == "proxy") SysProxy.Set("127.0.0.1:" + httpPort, bypass);
            Log.Write($"Core started (mode {mode}, pid {p.Id})");
        }

        public void Stop()
        {
            Process p;
            lock (_lock) { p = _proc; _proc = null; }
            _stopping = true;
            SysProxy.Restore();
            if (p == null) return;
            try
            {
                if (!p.HasExited) { p.Kill(); p.WaitForExit(4000); }
            }
            catch (Exception e) { Log.Error("Core.Stop", e); }
            finally { p.Dispose(); }
            Mode = "";
            Log.Write("Core stopped");
        }

        void OnExited(object sender, EventArgs e)
        {
            if (_stopping) return;
            Process p;
            lock (_lock) { p = _proc; if (p == sender) _proc = null; else return; }
            SysProxy.Restore();
            Mode = "";
            var err = LastError();
            Log.Write("Core exited unexpectedly: " + err);
            Task.Run(async () => { await Task.Delay(200); Crashed?.Invoke(LastError()); });
        }

        void OnLine(string line)
        {
            if (line == null) return;
            lock (_err)
            {
                _err.AppendLine(line);
                if (_err.Length > 64_000) _err.Remove(0, _err.Length - 48_000);
            }
            try { File.AppendAllText(ErrorLog, line + Environment.NewLine, Encoding.UTF8); } catch { }
        }

        public string LastError()
        {
            string text;
            lock (_err) text = _err.ToString();
            return Clean(text);
        }

        static string Clean(string text)
        {
            var lines = new List<string>();
            foreach (var raw in text.Split('\n'))
            {
                var l = raw.Trim();
                if (l.Length == 0 || l.StartsWith("Xray ") || l.StartsWith("A unified platform") || l.Contains("Reading config")) continue;
                lines.Add(l);
            }
            var start = Math.Max(0, lines.Count - 6);
            var s = string.Join("\n", lines.GetRange(start, lines.Count - start));
            return s.Length > 0 ? s : "no output (check Logs)";
        }

        /// <summary>Traffic counters from Xray's metrics endpoint.</summary>
        public async Task<object> Stats()
        {
            if (!Running || MetricsPort <= 0) return null;
            try
            {
                var body = await Local.GetStringAsync($"http://127.0.0.1:{MetricsPort}/debug/vars");
                var d = Json.Obj(body);
                var st = d.Dict("stats");
                // Auto (best server): which servers answer and how fast
                if (st != null && d.TryGetValue("observatory", out var ob) && ob != null) st["observatory"] = ob;
                return st;
            }
            catch { return null; }
        }

        public static bool PortBusy(int port)
        {
            try
            {
                var l = new TcpListener(System.Net.IPAddress.Loopback, port);
                l.Start(); l.Stop();
                // also check 0.0.0.0 bindings
                var any = new TcpListener(System.Net.IPAddress.Any, port);
                any.Start(); any.Stop();
                return false;
            }
            catch { return true; }
        }
    }

    /// <summary>A Windows job object that kills child processes when V2Link exits.</summary>
    static class Job
    {
        static IntPtr _h;

        public static void Add(Process p)
        {
            try
            {
                if (_h == IntPtr.Zero)
                {
                    _h = CreateJobObject(IntPtr.Zero, null);
                    var info = new JOBOBJECT_EXTENDED_LIMIT_INFORMATION();
                    info.BasicLimitInformation.LimitFlags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    int len = Marshal.SizeOf(typeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION));
                    var ptr = Marshal.AllocHGlobal(len);
                    Marshal.StructureToPtr(info, ptr, false);
                    SetInformationJobObject(_h, 9, ptr, (uint)len);
                    Marshal.FreeHGlobal(ptr);
                }
                AssignProcessToJobObject(_h, p.Handle);
            }
            catch (Exception e) { Log.Error("Job", e); }
        }

        [StructLayout(LayoutKind.Sequential)]
        struct JOBOBJECT_BASIC_LIMIT_INFORMATION
        {
            public long PerProcessUserTimeLimit, PerJobUserTimeLimit;
            public uint LimitFlags;
            public UIntPtr MinimumWorkingSetSize, MaximumWorkingSetSize;
            public uint ActiveProcessLimit;
            public UIntPtr Affinity;
            public uint PriorityClass, SchedulingClass;
        }
        [StructLayout(LayoutKind.Sequential)]
        struct IO_COUNTERS { public ulong a, b, c, d, e, f; }
        [StructLayout(LayoutKind.Sequential)]
        struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION
        {
            public JOBOBJECT_BASIC_LIMIT_INFORMATION BasicLimitInformation;
            public IO_COUNTERS IoInfo;
            public UIntPtr ProcessMemoryLimit, JobMemoryLimit, PeakProcessMemoryUsed, PeakJobMemoryUsed;
        }
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateJobObject(IntPtr a, string name);
        [DllImport("kernel32.dll")] static extern bool SetInformationJobObject(IntPtr job, int type, IntPtr info, uint len);
        [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr proc);
    }
}
