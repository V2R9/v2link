using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>
    /// Performance: Windows settings that use the network, the CPU or a game's smoothness.
    /// The value that was there before is saved first (tweaks.json), so every change can be undone exactly.
    /// </summary>
    static class Tweaks
    {
        /// <summary>One registry value. Default: what Windows does when the value is missing.</summary>
        sealed class Reg
        {
            public string Path, Name; public object On, Default;
            public Reg(string path, string name, object on, object def = null) { Path = path; Name = name; On = on; Default = def; }
            public string Id => Path + "|" + Name;
        }

        sealed class Tweak
        {
            public string Id, After = "";       // After: "" now, "signout", "restart"
            public Reg[] Regs = new Reg[0];
            public Func<bool> Supported;
            public Action Applied;              // tell Windows about it right away
            public string[] Services = new string[0]; // services switched off with it
            public bool Admin => Services.Length > 0 || Regs.Any(r => NeedsAdmin(r.Path));
        }

        const string CDM = @"HKCU\Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
        const string AU = @"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
        const string UX = @"HKLM\SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";

        /// <summary>Windows also protects the user's own "Policies" branch.</summary>
        static bool NeedsAdmin(string path) => path.StartsWith("HKLM") || path.StartsWith(@"HKCU\Software\Policies");

        static readonly Tweak[] All =
        {
            // ---- games
            new Tweak { Id = "recording", Regs = new[] {
                new Reg(@"HKCU\System\GameConfigStore", "GameDVR_Enabled", 0, 1),
                new Reg(@"HKCU\Software\Microsoft\Windows\CurrentVersion\GameDVR", "AppCaptureEnabled", 0, 1) } },
            new Tweak { Id = "gamemode", Regs = new[] { new Reg(@"HKCU\Software\Microsoft\GameBar", "AutoGameModeEnabled", 1, 1) } },
            new Tweak { Id = "gpu", After = "restart", Regs = new[] { new Reg(@"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", 2) },
                Supported = () => Read(@"HKLM\SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode") != null },
            new Tweak { Id = "mouse", Applied = MouseNow, Regs = new[] {
                new Reg(@"HKCU\Control Panel\Mouse", "MouseSpeed", "0", "1"), new Reg(@"HKCU\Control Panel\Mouse", "MouseThreshold1", "0", "6"), new Reg(@"HKCU\Control Panel\Mouse", "MouseThreshold2", "0", "10") } },
            new Tweak { Id = "throttle", After = "restart", Regs = new[] {
                new Reg(@"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile", "NetworkThrottlingIndex", -1, 10),
                new Reg(@"HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Multimedia\SystemProfile", "SystemResponsiveness", 10, 20) } },
            new Tweak { Id = "tcpack", After = "restart" }, // values are per network adapter, see TcpRegs
            new Tweak { Id = "effects", Applied = BroadcastTheme, Regs = new[] { new Reg(@"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "EnableTransparency", 0, 1) } },
            // ---- background traffic
            new Tweak { Id = "delivery", Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\Windows\DeliveryOptimization", "DODownloadMode", 0) } },
            new Tweak { Id = "background", After = "signout", Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\Windows\AppPrivacy", "LetAppsRunInBackground", 2) } },
            new Tweak { Id = "telemetry", Services = new[] { "DiagTrack" }, Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\Windows\DataCollection", "AllowTelemetry", 1) } },
            new Tweak { Id = "ads", Regs = new[] {
                new Reg(@"HKCU\Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", 0, 1),
                new Reg(CDM, "SilentInstalledAppsEnabled", 0, 1), new Reg(CDM, "SystemPaneSuggestionsEnabled", 0, 1), new Reg(CDM, "SoftLandingEnabled", 0, 1),
                new Reg(CDM, "SubscribedContent-338388Enabled", 0, 1), new Reg(CDM, "SubscribedContent-338389Enabled", 0, 1),
                new Reg(CDM, "SubscribedContent-353694Enabled", 0, 1), new Reg(CDM, "SubscribedContent-353696Enabled", 0, 1) } },
            new Tweak { Id = "websearch", After = "signout", Regs = new[] { new Reg(@"HKCU\Software\Policies\Microsoft\Windows\Explorer", "DisableSearchBoxSuggestions", 1) } },
            new Tweak { Id = "widgets", After = "signout", Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\Dsh", "AllowNewsAndInterests", 0) } },
            // ---- updates
            new Tweak { Id = "store", Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore", "AutoDownload", 2) } },
            new Tweak { Id = "drivers", Regs = new[] { new Reg(@"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate", "ExcludeWUDriversInQualityUpdate", 1) } },
        };

        /// <summary>The safe set behind "Use recommended": nothing here switches off updates or security.</summary>
        static readonly string[] Recommended = { "recording", "gamemode", "delivery", "ads" };

        // ---------- saved values ----------
        static readonly object L = new object();
        static string FilePath => Path.Combine(Paths.DataDir, "tweaks.json");
        static Dictionary<string, object> _saved;

        static Dictionary<string, object> Saved
        {
            get
            {
                if (_saved != null) return _saved;
                try { if (File.Exists(FilePath)) _saved = Json.Obj(File.ReadAllText(FilePath)); } catch (Exception e) { Log.Error("Tweaks.Load", e); }
                return _saved = _saved ?? new Dictionary<string, object>();
            }
        }
        static void Keep() { Sys.WriteAtomic(FilePath, Json.Stringify(Saved)); }

        static Dictionary<string, object> Backup(string id)
        {
            var b = Saved.Dict(id);
            if (b == null) Saved[id] = b = new Dictionary<string, object>();
            return b;
        }

        // ---------- registry ----------
        static RegistryKey Root(string path, out string sub)
        {
            sub = path.Substring(5);
            return RegistryKey.OpenBaseKey(path.StartsWith("HKLM") ? RegistryHive.LocalMachine : RegistryHive.CurrentUser, RegistryView.Registry64);
        }

        static object Read(string path, string name)
        {
            try { using (var root = Root(path, out var sub)) using (var k = root.OpenSubKey(sub)) return k?.GetValue(name); }
            catch { return null; }
        }

        static void Write(string path, string name, object value)
        {
            using (var root = Root(path, out var sub))
            {
                if (value == null) { using (var k = root.OpenSubKey(sub, true)) k?.DeleteValue(name, false); return; }
                using (var k = root.CreateSubKey(sub)) k.SetValue(name, value, value is int ? RegistryValueKind.DWord : value is byte[]? RegistryValueKind.Binary : RegistryValueKind.String);
            }
        }

        static bool Same(object a, object b) => a != null && b != null && Convert.ToString(a) == Convert.ToString(b);

        /// <summary>Remembers the present value (only the first time, so a second change can't overwrite the original).</summary>
        static void SaveOld(Dictionary<string, object> b, string path, string name)
        {
            var id = path + "|" + name;
            if (b.ContainsKey(id)) return;
            var v = Read(path, name);
            b[id] = v == null ? null : v is int || v is string ? v : Convert.ToString(v);
        }

        /// <summary>Policy keys that were made only for our values and are empty now go too.</summary>
        static void Tidy(string path)
        {
            while (Regex.IsMatch(path, @"\\Policies\\Microsoft\\(Windows\\.+|(?!Windows$)[^\\]+)$", RegexOptions.IgnoreCase))
            {
                int i = path.IndexOf('\\'), j = path.LastIndexOf('\\'); var root = path.StartsWith("HKLM") ? Registry.LocalMachine : Registry.CurrentUser;
                try { using (var k = root.OpenSubKey(path.Substring(i + 1))) if (k == null || k.ValueCount > 0 || k.SubKeyCount > 0) return; root.DeleteSubKey(path.Substring(i + 1), false); } catch (Exception) { return; }
                path = path.Substring(0, j);
            }
        }

        static void RestoreOld(string id)
        {
            var b = Saved.Dict(id);
            if (b == null) return;
            foreach (var kv in b.ToList())
            {
                var i = kv.Key.LastIndexOf('|');
                if (kv.Key.StartsWith("svc|")) { ServiceStart(kv.Key.Substring(4), Convert.ToInt32(kv.Value)); continue; }
                Write(kv.Key.Substring(0, i), kv.Key.Substring(i + 1), kv.Value); if (kv.Value == null) Tidy(kv.Key.Substring(0, i));
            }
            Saved.Remove(id);
            Keep();
        }

        // ---------- state ----------
        public static Dictionary<string, object> Get()
        {
            lock (L)
                return new Dictionary<string, object>
                {
                    ["admin"] = Sys.IsAdmin,
                    ["items"] = All.Select(t => (object)new Dictionary<string, object>
                    {
                        ["id"] = t.Id, ["on"] = IsOn(t), ["admin"] = t.Id == "tcpack" || t.Admin, ["after"] = t.After, ["mine"] = Saved.ContainsKey(t.Id),
                        ["supported"] = t.Supported == null || t.Supported(), ["recommended"] = Recommended.Contains(t.Id),
                    }).ToArray(),
                    ["update"] = Update(), ["power"] = Power.List(), ["battery"] = Power.HasBattery,
                    ["changed"] = Saved.Count,
                };
        }

        static bool IsOn(Tweak t)
        {
            var regs = t.Id == "tcpack" ? TcpRegs() : t.Regs;
            if (regs.Length == 0) return false;
            return regs.All(r => Same(Read(r.Path, r.Name) ?? r.Default, r.On)) && t.Services.All(s => ServiceStart(s) == 4 || ServiceStart(s) < 0);
        }

        public static object Set(string id, bool on)
        {
            lock (L)
            {
                var t = All.FirstOrDefault(x => x.Id == id) ?? throw new Exception("Unknown setting: " + id);
                if ((t.Admin || id == "tcpack") && !Sys.IsAdmin) throw new Exception("This setting needs administrator rights. Use “Restart as Administrator”.");
                var regs = id == "tcpack" ? TcpRegs() : t.Regs;
                if (on)
                {
                    var b = Backup(id);
                    foreach (var r in regs) SaveOld(b, r.Path, r.Name);
                    foreach (var s in t.Services) if (!b.ContainsKey("svc|" + s)) b["svc|" + s] = ServiceStart(s);
                    Keep(); // the old values are on disk before anything changes
                    try { foreach (var r in regs) Write(r.Path, r.Name, r.On); }
                    catch (Exception e) { try { RestoreOld(id); } catch { Saved.Remove(id); Keep(); } throw new Exception("Windows refused this change: " + e.Message); }
                    foreach (var s in t.Services) { ServiceStart(s, 4); Service("stop", s); }
                }
                else if (Saved.ContainsKey(id))
                {
                    RestoreOld(id);
                    // it was already on before V2Link: "off" then means Windows' own default
                    if (IsOn(t)) foreach (var r in regs) Write(r.Path, r.Name, r.Default);
                    foreach (var s in t.Services) if (ServiceStart(s) == 2) Service("start", s);
                }
                else
                {
                    foreach (var r in regs) Write(r.Path, r.Name, r.Default);
                    foreach (var s in t.Services) if (ServiceStart(s) == 4) { ServiceStart(s, 2); Service("start", s); }
                }
                t.Applied?.Invoke();
                Log.Write($"Performance: {id} {(on ? "on" : "off")}");
                return Get();
            }
        }

        public static object UseRecommended()
        {
            foreach (var id in Recommended)
            {
                var t = All.First(x => x.Id == id);
                if (IsOn(t) || (t.Admin && !Sys.IsAdmin)) continue;
                Set(id, true);
            }
            return Get();
        }

        /// <summary>Puts every value V2Link changed back to what it was.</summary>
        public static object UndoAll()
        {
            lock (L)
            {
                if (!Sys.IsAdmin && Saved.Any(kv => (kv.Value as Dictionary<string, object>)?.Keys.Any(k => NeedsAdmin(k) || k.StartsWith("svc|")) == true))
                    throw new Exception("Some of these settings need administrator rights. Use “Restart as Administrator”.");
                foreach (var id in Saved.Keys.ToList())
                {
                    RestoreOld(id);
                    All.FirstOrDefault(t => t.Id == id)?.Applied?.Invoke();
                    foreach (var s in All.FirstOrDefault(t => t.Id == id)?.Services ?? new string[0]) if (ServiceStart(s) == 2) Service("start", s);
                }
                Log.Write("Performance: everything undone");
                return Get();
            }
        }

        static Reg[] TcpRegs()
        {
            var res = new List<Reg>();
            const string root = @"HKLM\SYSTEM\CurrentControlSet\Services\Tcpip\Parameters\Interfaces\";
            try
            {
                foreach (var n in System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces())
                {
                    if (n.NetworkInterfaceType != System.Net.NetworkInformation.NetworkInterfaceType.Ethernet && n.NetworkInterfaceType != System.Net.NetworkInformation.NetworkInterfaceType.Wireless80211) continue;
                    if (n.OperationalStatus != System.Net.NetworkInformation.OperationalStatus.Up || n.Description.IndexOf("virtual", StringComparison.OrdinalIgnoreCase) >= 0) continue;
                    res.Add(new Reg(root + n.Id, "TcpAckFrequency", 1)); res.Add(new Reg(root + n.Id, "TCPNoDelay", 1));
                }
            }
            catch (Exception e) { Log.Error("Tweaks.Tcp", e); }
            return res.ToArray();
        }

        // ---------- Windows Update ----------
        static readonly string[] UpdateServices = { "wuauserv", "UsoSvc", "WaaSMedicSvc" };
        static readonly string[] PauseNames = { "PauseUpdatesStartTime", "PauseUpdatesExpiryTime", "PauseFeatureUpdatesStartTime", "PauseFeatureUpdatesEndTime", "PauseQualityUpdatesStartTime", "PauseQualityUpdatesEndTime" };

        /// <summary>normal | notify (asks before downloading) | pause (until a date) | off</summary>
        static Dictionary<string, object> Update()
        {
            var until = PausedUntil();
            int no = Convert.ToInt32(Read(AU, "NoAutoUpdate") ?? 0), opt = Convert.ToInt32(Read(AU, "AUOptions") ?? 0);
            string mode = no == 1 || ServiceStart("wuauserv") == 4 ? "off" : until > DateTime.UtcNow ? "pause" : opt == 2 ? "notify" : "normal";
            return new Dictionary<string, object>
            {
                ["mode"] = mode, ["until"] = until > DateTime.UtcNow ? (object)until.ToString("yyyy-MM-dd") : null, ["mine"] = Saved.ContainsKey("update"),
                // Windows can switch its update service back on by itself; say so instead of pretending
                ["woke"] = no == 1 && Saved.ContainsKey("update") && ServiceStart("wuauserv") != 4,
            };
        }

        static DateTime PausedUntil()
            => DateTime.TryParse(Read(UX, "PauseUpdatesExpiryTime") as string, System.Globalization.CultureInfo.InvariantCulture, System.Globalization.DateTimeStyles.AdjustToUniversal | System.Globalization.DateTimeStyles.AssumeUniversal, out var d) ? d : DateTime.MinValue;

        public static object SetUpdate(string mode, int days)
        {
            if (!Sys.IsAdmin) throw new Exception("Windows Update settings need administrator rights. Use “Restart as Administrator”.");
            lock (L)
            {
                if (Saved.ContainsKey("update")) RestoreOld("update");
                if (mode == "normal")
                {
                    // also clears a block that was made outside V2Link
                    Write(AU, "NoAutoUpdate", null); Write(AU, "AUOptions", null);
                    if (PausedUntil() > DateTime.UtcNow) foreach (var n in PauseNames) Write(UX, n, null);
                    if (ServiceStart("wuauserv") == 4) ServiceStart("wuauserv", 3);
                    if (ServiceStart("UsoSvc") == 4) ServiceStart("UsoSvc", 2);
                    if (ServiceStart("WaaSMedicSvc") == 4) ServiceStart("WaaSMedicSvc", 3);
                    Service("start", "UsoSvc");
                }
                else
                {
                    var b = Backup("update");
                    SaveOld(b, AU, "NoAutoUpdate"); SaveOld(b, AU, "AUOptions");
                    foreach (var n in PauseNames) SaveOld(b, UX, n);
                    foreach (var s in UpdateServices) if (!b.ContainsKey("svc|" + s)) b["svc|" + s] = ServiceStart(s);
                    Keep();
                    if (mode == "notify") { Write(AU, "NoAutoUpdate", 0); Write(AU, "AUOptions", 2); }
                    else if (mode == "pause")
                    {
                        string from = DateTime.UtcNow.ToString("yyyy-MM-ddTHH:mm:ssZ"), to = DateTime.UtcNow.AddDays(Math.Max(1, Math.Min(days <= 0 ? 35 : days, 3650))).ToString("yyyy-MM-ddTHH:mm:ssZ");
                        foreach (var n in PauseNames) Write(UX, n, n.EndsWith("StartTime") ? from : to);
                    }
                    else if (mode == "off")
                    {
                        Write(AU, "NoAutoUpdate", 1);
                        foreach (var s in UpdateServices) { ServiceStart(s, 4); Service("stop", s); }
                    }
                    else throw new Exception("Unknown choice: " + mode);
                }
                Log.Write("Performance: Windows Update " + mode);
                return Get();
            }
        }

        /// <summary>At start: Windows sometimes re-enables its update service; keep the user's "off" as chosen.</summary>
        public static void Reapply()
        {
            try
            {
                if (!Sys.IsAdmin || !Saved.ContainsKey("update") || Convert.ToInt32(Read(AU, "NoAutoUpdate") ?? 0) != 1) return;
                foreach (var s in UpdateServices) if (ServiceStart(s) > 0 && ServiceStart(s) != 4) { ServiceStart(s, 4); Service("stop", s); Log.Write("Performance: " + s + " was switched back on by Windows; off again"); }
            }
            catch (Exception e) { Log.Error("Tweaks.Reapply", e); }
        }

        // ---------- services ----------
        /// <summary>2 automatic, 3 manual, 4 disabled, -1 not installed.</summary>
        public static int ServiceStart(string name) => Convert.ToInt32(Read(@"HKLM\SYSTEM\CurrentControlSet\Services\" + name, "Start") ?? -1);

        static void ServiceStart(string name, int start)
        {
            if (start < 2 || start > 4 || ServiceStart(name) < 0) return;
            var r = Run("sc.exe", $"config {name} start= {(start == 2 ? "auto" : start == 3 ? "demand" : "disabled")}");
            // some of Windows' own services refuse "sc config"; the registry value counts from the next start
            if (r != 0) try { Write(@"HKLM\SYSTEM\CurrentControlSet\Services\" + name, "Start", start); } catch (Exception e) { Log.Write($"Service {name}: {e.Message}"); }
        }

        public static int Service(string verb, string name) => Run("sc.exe", verb + " " + name);

        public static bool ServiceRunning(string name)
        {
            try { using (var s = new System.ServiceProcess.ServiceController(name)) return s.Status == System.ServiceProcess.ServiceControllerStatus.Running; }
            catch { return false; }
        }

        public static int Run(string exe, string args, int timeout = 20000)
        {
            try
            {
                var psi = new ProcessStartInfo(exe, args) { UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true };
                using (var p = Process.Start(psi))
                {
                    p.OutputDataReceived += (s, e) => { }; p.ErrorDataReceived += (s, e) => { };
                    p.BeginOutputReadLine(); p.BeginErrorReadLine();
                    if (!p.WaitForExit(timeout)) { try { p.Kill(); } catch { } return -1; }
                    return p.ExitCode;
                }
            }
            catch { return -1; }
        }

        // ---------- make changes visible without signing out ----------
        static void MouseNow()
        {
            int I(string n, int d) => int.TryParse(Read(@"HKCU\Control Panel\Mouse", n) as string, out var v) ? v : d;
            SystemParametersInfo(4 /*SPI_SETMOUSE*/, 0, new[] { I("MouseThreshold1", 6), I("MouseThreshold2", 10), I("MouseSpeed", 1) }, 2 /*tell programs*/);
        }
        static void BroadcastTheme() => SendMessageTimeout(new IntPtr(0xFFFF), 0x1A, IntPtr.Zero, "ImmersiveColorSet", 2, 1000, out _);

        [DllImport("user32.dll")] static extern bool SystemParametersInfo(int action, int p, int[] v, int flags);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr SendMessageTimeout(IntPtr h, uint msg, IntPtr w, string l, uint flags, uint timeout, out IntPtr res);

        // ---------- repair ----------
        public static string Repair(string what)
        {
            void Admin() { if (!Sys.IsAdmin) throw new Exception("This repair needs administrator rights. Use “Restart as Administrator”."); }
            string card = null; if (what != null && what.StartsWith("adapter:")) { card = what.Substring(8); what = "adapter"; }
            switch (what)
            {
                case "dns": DnsTools.Flush(); return "";
                case "ip": Run("ipconfig.exe", "/renew", 60000); return "";
                case "winsock": Admin(); if (Run("netsh.exe", "winsock reset") != 0) throw new Exception("Windows refused the reset."); return "restart";
                case "tcpip": Admin(); Run("netsh.exe", "int ip reset"); Run("netsh.exe", "int ipv6 reset"); Run("netsh.exe", "int tcp reset"); return "restart";
                case "adapter":
                    {
                        Admin();
                        var name = (card == null ? MainAdapter() : System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(n => n.Id == card)?.Name) ?? throw new Exception("No active network adapter found.");
                        Run("netsh.exe", $"interface set interface name=\"{name}\" admin=disabled");
                        System.Threading.Thread.Sleep(1500);
                        if (Run("netsh.exe", $"interface set interface name=\"{name}\" admin=enabled") != 0) throw new Exception($"Could not switch “{name}” back on. Turn it on in Windows Settings → Network.");
                        return "";
                    }
                default: throw new Exception("Unknown repair: " + what);
            }
        }

        static string MainAdapter() => System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces()
            .Where(n => n.OperationalStatus == System.Net.NetworkInformation.OperationalStatus.Up && !n.Description.StartsWith("V2Link") &&
                (n.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Ethernet || n.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Wireless80211))
            .FirstOrDefault(n => n.GetIPProperties().GatewayAddresses.Count > 0)?.Name;
    }

    /// <summary>Windows power plans.</summary>
    static class Power
    {
        public static readonly Guid High = new Guid("8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c"), Ultimate = new Guid("e9a42b02-d5df-448d-aa00-03f14749eb61");

        public static bool HasBattery => System.Windows.Forms.SystemInformation.PowerStatus.BatteryChargeStatus != System.Windows.Forms.BatteryChargeStatus.NoSystemBattery
            && System.Windows.Forms.SystemInformation.PowerStatus.BatteryChargeStatus != System.Windows.Forms.BatteryChargeStatus.Unknown;

        public static Guid Active
        {
            get
            {
                if (PowerGetActiveScheme(IntPtr.Zero, out var p) != 0) return Guid.Empty;
                try { return (Guid)Marshal.PtrToStructure(p, typeof(Guid)); } finally { LocalFree(p); }
            }
            set { PowerSetActiveScheme(IntPtr.Zero, ref value); }
        }

        public static List<Guid> Schemes()
        {
            var res = new List<Guid>();
            for (uint i = 0; i < 64; i++)
            {
                uint size = 16; var buf = new byte[16];
                if (PowerEnumerate(IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, 16 /*ACCESS_SCHEME*/, i, buf, ref size) != 0) break;
                res.Add(new Guid(buf));
            }
            return res;
        }

        static string Name(Guid g)
        {
            uint size = 1024; var buf = new byte[size];
            return PowerReadFriendlyName(IntPtr.Zero, ref g, IntPtr.Zero, IntPtr.Zero, buf, ref size) == 0 ? Encoding.Unicode.GetString(buf, 0, (int)Math.Max(0, size - 2)) : g.ToString();
        }

        public static object[] List()
        {
            var act = Active;
            return Schemes().Select(g => (object)new Dictionary<string, object> { ["id"] = g.ToString(), ["name"] = Name(g), ["active"] = g == act }).ToArray();
        }

        /// <summary>The fastest plan this PC has.</summary>
        public static Guid Fastest()
        {
            var all = Schemes();
            foreach (var g in all) if (Name(g).IndexOf("Ultimate", StringComparison.OrdinalIgnoreCase) >= 0 || g == Ultimate) return g;
            return all.Contains(High) ? High : Guid.Empty;
        }

        [DllImport("powrprof.dll")] static extern uint PowerGetActiveScheme(IntPtr root, out IntPtr scheme);
        [DllImport("powrprof.dll")] static extern uint PowerSetActiveScheme(IntPtr root, ref Guid scheme);
        [DllImport("powrprof.dll")] static extern uint PowerEnumerate(IntPtr root, IntPtr scheme, IntPtr sub, uint access, uint index, byte[] buf, ref uint size);
        [DllImport("powrprof.dll")] static extern uint PowerReadFriendlyName(IntPtr root, ref Guid scheme, IntPtr sub, IntPtr setting, byte[] buf, ref uint size);
        [DllImport("kernel32.dll")] static extern IntPtr LocalFree(IntPtr p);
    }

    /// <summary>Programs that start with Windows, switched the same way Task Manager does it (nothing is deleted).</summary>
    static class Startup
    {
        const string RUN = @"Software\Microsoft\Windows\CurrentVersion\Run", APPROVED = @"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\";

        static RegistryKey Hive(bool machine, bool wow) => RegistryKey.OpenBaseKey(machine ? RegistryHive.LocalMachine : RegistryHive.CurrentUser, wow ? RegistryView.Registry32 : RegistryView.Registry64);

        public static object[] List()
        {
            var res = new List<object>();
            void Item(string scope, string name, string cmd)
            {
                var exe = ExeOf(cmd);
                if (exe != null && exe.Equals(Paths.ExePath, StringComparison.OrdinalIgnoreCase)) return; // V2Link has its own switch
                res.Add(new Dictionary<string, object>
                {
                    ["scope"] = scope, ["name"] = name, ["path"] = exe ?? "", ["cmd"] = cmd, ["on"] = Enabled(scope, name), ["admin"] = scope[0] == 'm',
                    ["title"] = exe != null && File.Exists(exe) ? Guard.NameOf(exe) : Path.GetFileNameWithoutExtension(name), ["missing"] = exe != null && !File.Exists(exe),
                });
            }
            foreach (var (scope, machine, wow) in new[] { ("u-run", false, false), ("m-run", true, false), ("m-run32", true, true) })
                try
                {
                    using (var h = Hive(machine, wow)) using (var k = h.OpenSubKey(RUN))
                        if (k != null) foreach (var n in k.GetValueNames()) if (n.Length > 0) Item(scope, n, Environment.ExpandEnvironmentVariables(Convert.ToString(k.GetValue(n))));
                }
                catch (Exception e) { Log.Error("Startup " + scope, e); }
            foreach (var (scope, dir) in new[] { ("u-dir", Environment.SpecialFolder.Startup), ("m-dir", Environment.SpecialFolder.CommonStartup) })
                try
                {
                    var d = Environment.GetFolderPath(dir);
                    if (Directory.Exists(d)) foreach (var f in Directory.GetFiles(d)) if (!f.EndsWith("desktop.ini", StringComparison.OrdinalIgnoreCase)) Item(scope, Path.GetFileName(f), f);
                }
                catch (Exception e) { Log.Error("Startup " + scope, e); }
            return res.ToArray();
        }

        static (bool machine, string sub) Approved(string scope) => (scope[0] == 'm', APPROVED + (scope.EndsWith("dir") ? "StartupFolder" : scope.EndsWith("32") ? "Run32" : "Run"));

        static bool Enabled(string scope, string name)
        {
            var (m, sub) = Approved(scope);
            try { using (var h = Hive(m, false)) using (var k = h.OpenSubKey(sub)) return !(k?.GetValue(name) is byte[] b && b.Length > 0 && (b[0] & 1) == 1); }
            catch { return true; }
        }

        public static object Set(string scope, string name, bool on)
        {
            var (m, sub) = Approved(scope);
            if (m && !Sys.IsAdmin) throw new Exception("This program starts for every user of the PC: changing it needs administrator rights.");
            var v = new byte[12]; v[0] = (byte)(on ? 2 : 3);
            if (!on) BitConverter.GetBytes(DateTime.Now.ToFileTime()).CopyTo(v, 4);
            using (var h = Hive(m, false)) using (var k = h.CreateSubKey(sub)) k.SetValue(name, v, RegistryValueKind.Binary);
            return List();
        }

        /// <summary>The program inside a start command ("C:\…\app.exe" --hidden) or behind a shortcut.</summary>
        static string ExeOf(string cmd)
        {
            try
            {
                cmd = (cmd ?? "").Trim();
                if (cmd.EndsWith(".lnk", StringComparison.OrdinalIgnoreCase) && File.Exists(cmd))
                {
                    dynamic sh = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
                    string t = sh.CreateShortcut(cmd).TargetPath;
                    return string.IsNullOrEmpty(t) ? cmd : t;
                }
                if (cmd.StartsWith("\"")) { var e = cmd.IndexOf('"', 1); return e > 1 ? cmd.Substring(1, e - 1) : null; }
                var i = cmd.IndexOf(".exe", StringComparison.OrdinalIgnoreCase);
                return i > 0 ? cmd.Substring(0, i + 4) : File.Exists(cmd) ? cmd : null;
            }
            catch { return null; }
        }
    }
}
