using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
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
        /// <summary>The sites that were opened, for the Activity page. It exists only while connected.</summary>
        public static string AccessLog => Path.Combine(Paths.RunDir, "access.log");
        public static void ForgetSites() { try { File.Delete(AccessLog); } catch (Exception e) { Log.Write("The list of sites could not be deleted: " + e.Message); } }
        /// <summary>Empties a file that the core is writing to.</summary>
        public static void Empty(string path) { try { if (File.Exists(path)) using (var f = new FileStream(path, FileMode.Open, FileAccess.Write, FileShare.ReadWrite | FileShare.Delete)) f.SetLength(0); } catch (Exception e) { Log.Error("Empty " + Path.GetFileName(path), e); } }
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
            Stop(); if (mode == "tun") await CardAway(CardName, 5000);
            if (!File.Exists(Paths.Xray)) throw new Exception("Xray core is missing. Open Settings → Core and download it.");
            if (mode == "tun")
            {
                if (!Sys.IsAdmin) throw new Exception("TUN mode needs administrator rights. Use “Restart as Administrator”.");
                if (!File.Exists(Path.Combine(Paths.CoreDir, "wintun.dll"))) throw new Exception("wintun.dll is missing. Open Settings → Core and download it.");
            }
            foreach (var port in new[] { socksPort, httpPort, metricsPort })
                if (port > 0 && PortBusy(port)) throw new Exception($"Port {port} is already in use by another program. Change it in Settings.");

            File.WriteAllText(ConfigPath, configJson, new UTF8Encoding(false)); Traffic.OwnPorts(new[] { socksPort, httpPort });
            ForgetSites();
            try { var l = new FileInfo(ErrorLog); if (l.Exists && l.Length > 4_000_000) { var end = Log.Tail(ErrorLog, 3000); File.WriteAllText(ErrorLog, end, new UTF8Encoding(false)); } } catch (Exception e) { Log.Error("xray.log", e); }

            var psi = new ProcessStartInfo(Paths.Xray, $"run -c \"{ConfigPath}\"")
            {
                UseShellExecute = false, CreateNoWindow = true,
                RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8, StandardErrorEncoding = Encoding.UTF8,
                WorkingDirectory = Paths.CoreDir,
            };
            psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir; psi.EnvironmentVariables["GOGC"] = "50";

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

            // wait until the core is listening (or died). Reading the site lists takes a while on a busy PC
            var deadline = DateTime.UtcNow.AddSeconds(30);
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
            if (mode == "tun") { _cardSeen = false; _cardGone = 0; _cardAt = DateTime.UtcNow; int pid = p.Id; var since = DateTime.UtcNow; _card = new System.Threading.Timer(_ => { try { WatchCard(pid, since); } catch (Exception e) { Log.Error("Core.Card", e); } }, null, 2000, 2500); }
        }

        // ---------- the virtual network card of Whole PC mode ----------
        [DllImport("iphlpapi.dll", CharSet = CharSet.Unicode)] static extern int ConvertInterfaceAliasToLuid(string alias, out ulong luid);
        [DllImport("iphlpapi.dll")] static extern int GetIfEntry2(IntPtr row);
        public static string CardName = "V2Link"; System.Threading.Timer _card; bool _cardSeen; int _cardGone; DateTime _cardAt;
        /// <summary>The engine runs, but its network card is gone: programs are online without the VPN, or not at all.</summary>
        public event Action CardLost;

        /// <summary>0: there is no such network card, 1: it is on, more: it is there but not on. (Windows remembers the name of a card long after it is gone, so the card itself is asked for.)</summary>
        static int Card(string name)
        {
            if (ConvertInterfaceAliasToLuid(name, out var luid) != 0) return 0; var row = Marshal.AllocHGlobal(1360);
            try { for (int i = 0; i < 1360; i += 8) Marshal.WriteInt64(row, i, 0); Marshal.WriteInt64(row, (long)luid); return GetIfEntry2(row) == 0 ? Marshal.ReadInt32(row, 1156) : 0; } finally { Marshal.FreeHGlobal(row); }
        }
        public static bool CardUp(string name) => Card(name) == 1;
        /// <summary>
        /// Windows takes the card of an engine away a moment after that engine has ended. A new one with the same name, made in that
        /// time, is taken away with it. So a new engine waits until the old card is gone.
        /// </summary>
        public static async Task CardAway(string name, int ms)
        {
            if (Card(name) == 0) return; var w = Stopwatch.StartNew(); while (w.ElapsedMilliseconds < ms && Card(name) != 0) await Task.Delay(60);
            await Task.Delay(300); Log.Write($"The network card of the engine before was gone after {w.ElapsedMilliseconds} ms");
        }
        void WatchCard(int pid, DateTime since)
        {
            if (Mode != "tun" || Pid != pid) return; var now = DateTime.UtcNow; bool slept = now - _cardAt > TimeSpan.FromSeconds(12); _cardAt = now; if (slept) _cardGone = -4; // the PC has just woken up: its cards need some seconds
            if (CardUp(CardName)) { _cardSeen = true; _cardGone = Math.Min(0, _cardGone); return; }
            if (!_cardSeen ? now - since < TimeSpan.FromSeconds(60) : ++_cardGone < 3) return; // on a busy PC it takes its time to appear
            _card?.Dispose(); _card = null; Log.Write(_cardSeen ? "The virtual network card has disappeared" : "The virtual network card did not appear"); CardLost?.Invoke();
        }

        public void Stop()
        {
            Process p;
            lock (_lock) { p = _proc; _proc = null; }
            _stopping = true; _card?.Dispose(); _card = null;
            SysProxy.Restore();
            if (p == null) return;
            try
            {
                if (!p.HasExited) { p.Kill(); p.WaitForExit(4000); }
            }
            catch (Exception e) { Log.Error("Core.Stop", e); }
            finally { p.Dispose(); }
            ForgetSites();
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
            if (line == null || line.Contains("find local process name")) return; // said for every connection that ended before it was looked up; it filled the disk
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

        /// <summary>
        /// Gives the running core new routing rules, and the servers that only rules use, without restarting it. Connections that
        /// are open stay open; new ones follow the new rules.
        /// </summary>
        public void Reroute(int apiPort, string routing, string add, List<string> remove)
        {
            if (!Running) throw new Exception("Not connected");
            string Tool(string cmd, string arg)
            {
                var psi = new ProcessStartInfo(Paths.Xray, $"api {cmd} --server=127.0.0.1:{apiPort} -timeout 30 \"{arg}\"") { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true, WorkingDirectory = Paths.CoreDir };
                psi.EnvironmentVariables["XRAY_LOCATION_ASSET"] = Paths.CoreDir;
                using (var p = Process.Start(psi))
                {
                    var o = p.StandardOutput.ReadToEndAsync(); var e = p.StandardError.ReadToEndAsync(); if (!p.WaitForExit(45000)) { try { p.Kill(); } catch { } throw new Exception("The core did not answer"); }
                    if (p.ExitCode != 0) throw new Exception((e.Result + o.Result).Trim()); return o.Result;
                }
            }
            string File_(string name, string text) { var f = Path.Combine(Paths.RunDir, name); File.WriteAllText(f, text, new UTF8Encoding(false)); return f; }
            var files = new List<string>();
            try
            {
                // the new ways and the rules that lead there, side by side: on a busy PC each takes a second or two. Should the rules be
                // first, connections use the first server for that moment. The old ways go later, nobody has to wait for that.
                Task more = Task.CompletedTask; var n = DateTime.Now.Ticks;
                if (!string.IsNullOrEmpty(add)) { var f = File_($"add{n}.json", add); files.Add(f); more = Task.Run(() => Tool("ado", f)); }
                var r = File_($"routes{n}.json", routing); files.Add(r); Tool("adrules", r); more.GetAwaiter().GetResult();
                if (remove.Count > 0) { int pid = Pid; Task.Delay(4000).ContinueWith(_ => { foreach (var tag in remove) try { if (Pid == pid) Tool("rmo", tag); } catch (Exception e) { Log.Write($"{tag} could not be removed: {e.Message}"); } }); }
                Log.Write(string.IsNullOrEmpty(add) ? "Rules changed without reconnecting" : "New way out without reconnecting");
            }
            finally { foreach (var f in files) try { File.Delete(f); } catch { } } // they can hold server keys
        }

        /// <summary>
        /// Does any program listen on this port? Asking Windows' own list finds every kind of listener. (Trying to open the port
        /// ourselves missed Xray whenever "share with other devices" was on: it then listens on the IPv6 wildcard, which Windows
        /// lets us bind next to, so connecting always waited until the time was up.)
        /// </summary>
        public static bool PortBusy(int port)
        {
            try { return System.Net.NetworkInformation.IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners().Any(e => e.Port == port); }
            catch (System.Net.NetworkInformation.NetworkInformationException) { return false; }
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
