using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.ServiceProcess;
using System.Text.RegularExpressions;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>
    /// Programs the way people know them. Windows runs its services behind one program (svchost.exe), so those are told apart by
    /// their service: "C:\…\svchost.exe|DoSvc". And programs that get a new folder with every update (apps from the Microsoft
    /// Store, Discord, Claude …) are found again in the folder they have now.
    /// </summary>
    static class Programs
    {
        const string Host = @"\svchost.exe";
        public static string PathOf(string key) { int i = (key ?? "").IndexOf('|'); return i < 0 ? key ?? "" : key.Substring(0, i); }
        public static string ServiceOf(string key) { int i = (key ?? "").IndexOf('|'); return i < 0 ? "" : key.Substring(i + 1); }

        /// <summary>The key of a running program: its path, and for Windows' own services also which ones they are.</summary>
        public static string Key(int pid, string path)
        {
            if (string.IsNullOrEmpty(path)) return path; var s = Services(pid); if (!path.EndsWith(Host, StringComparison.OrdinalIgnoreCase)) { Learn(path, s); return path; }
            return s.Count == 0 ? path : path + "|" + string.Join(",", s.Select(x => x.name).OrderBy(x => x, StringComparer.OrdinalIgnoreCase));
        }

        static readonly ConcurrentDictionary<string, string> Names = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        public static string Name(string key) => Names.GetOrAdd(key ?? "", k =>
        {
            var path = PathOf(k); var list = ServiceOf(k).Split(new[] { ',' }, StringSplitOptions.RemoveEmptyEntries); if (list.Length == 0) return File.Exists(path) || path == "System" ? Guard.NameOf(path) : Path.GetFileNameWithoutExtension(path);
            var all = Titles(); return string.Join(", ", list.Take(2).Select(x => all.TryGetValue(x, out var t) ? t : x)) + (list.Length > 2 ? $" and {list.Length - 2} more" : "");
        });

        /// <summary>A service whose file has a name in one word gets the title Windows shows for it: "GamingServices" is "Gaming Services".</summary>
        public static void Learn(string path, List<(string name, string title)> of)
        {
            if (of.Count != 1 || string.IsNullOrEmpty(path) || of[0].title.Length > 50) return; var n = Name(path);
            if (n != of[0].title && string.Equals(n, of[0].title.Replace(" ", ""), StringComparison.OrdinalIgnoreCase)) Names[path] = of[0].title;
        }

        // ---------- services ----------
        [StructLayout(LayoutKind.Sequential)] struct Entry { public IntPtr Name, Title; public int Type, State, Accepts, Exit, Exit2, Check, Hint, Pid, Flags; }
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr OpenSCManagerW(string machine, string db, int access);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool EnumServicesStatusExW(IntPtr scm, int info, int type, int state, IntPtr buf, int size, out int needed, out int count, ref int resume, string group);
        [DllImport("advapi32.dll")] static extern bool CloseServiceHandle(IntPtr h);
        static readonly object L = new object(); static Dictionary<int, List<(string name, string title)>> _byPid = new Dictionary<int, List<(string, string)>>(); static Dictionary<string, string> _titles = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase); static DateTime _read;

        static void Read()
        {
            var scm = OpenSCManagerW(null, null, 4 /*ENUMERATE_SERVICE*/); if (scm == IntPtr.Zero) return; int size = 1 << 18; var buf = Marshal.AllocHGlobal(size);
            try
            {
                int resume = 0; var by = new Dictionary<int, List<(string, string)>>(); var titles = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                while (true)
                {
                    bool ok = EnumServicesStatusExW(scm, 0, 0x30, 1 /*running*/, buf, size, out _, out int n, ref resume, null); if (!ok && Marshal.GetLastWin32Error() != 234) return;
                    for (int i = 0; i < n; i++)
                    {
                        var e = Marshal.PtrToStructure<Entry>(buf + i * Marshal.SizeOf<Entry>()); string name = Marshal.PtrToStringUni(e.Name), title = Marshal.PtrToStringUni(e.Title);
                        if ((e.Type & 0x40) != 0) { name = Regex.Replace(name, "_[0-9a-f]{3,}$", ""); title = Regex.Replace(title, "_[0-9a-f]{3,}$", ""); } // one per signed-in user, with a number that changes
                        titles[name] = title; if (e.Pid > 0) { if (!by.TryGetValue(e.Pid, out var l)) by[e.Pid] = l = new List<(string, string)>(); l.Add((name, title)); }
                    }
                    if (ok) break;
                }
                foreach (var t in _titles) if (!titles.ContainsKey(t.Key)) titles[t.Key] = t.Value; // stopped meanwhile, still known by name
                _byPid = by; _titles = titles;
            }
            finally { Marshal.FreeHGlobal(buf); CloseServiceHandle(scm); _read = DateTime.UtcNow; }
        }
        static void Fresh(double seconds) { lock (L) if ((DateTime.UtcNow - _read).TotalSeconds > seconds) try { Read(); } catch (Exception e) { Log.Error("Services", e); } }
        static Dictionary<string, string> Titles() { Fresh(300); return _titles; }
        static readonly List<(string name, string title)> None = new List<(string, string)>(); static readonly ConcurrentDictionary<int, DateTime> Ordinary = new ConcurrentDictionary<int, DateTime>();

        /// <summary>The Windows services inside a process (name, title); empty for an ordinary program.</summary>
        public static List<(string name, string title)> Services(int pid)
        {
            Fresh(90); if (_byPid.TryGetValue(pid, out var l)) return l; if (Ordinary.TryGetValue(pid, out var at) && (DateTime.UtcNow - at).TotalSeconds < 60) return None;
            Fresh(3); if (_byPid.TryGetValue(pid, out l)) return l; if (Ordinary.Count > 4000) Ordinary.Clear(); Ordinary[pid] = DateTime.UtcNow; return None; // it may have started a moment ago; that is looked up once
        }

        static readonly ConcurrentDictionary<string, string> Images = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        /// <summary>The program of a service, for a process whose own path Windows only shows to an administrator.</summary>
        public static string ImageOf(int pid)
        {
            var l = Services(pid); if (l.Count == 0) return ""; return Images.GetOrAdd(l[0].name, n =>
            {
                try
                {
                    using (var k = Registry.LocalMachine.OpenSubKey(@"SYSTEM\CurrentControlSet\Services\" + n))
                    {
                        var v = Environment.ExpandEnvironmentVariables(Convert.ToString(k?.GetValue("ImagePath")) ?? "").Trim(); if (v.StartsWith("\"")) v = v.Substring(1).Split('"')[0]; else { int e = v.IndexOf(".exe", StringComparison.OrdinalIgnoreCase); if (e > 0) v = v.Substring(0, e + 4); }
                        return File.Exists(v) ? v : "";
                    }
                }
                catch (Exception) { return ""; }
            });
        }

        /// <summary>Windows itself can't go online without these.</summary>
        static readonly HashSet<string> Needed = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { "Dnscache", "Dhcp", "nsi", "NlaSvc", "netprofm", "BFE", "mpssvc", "RpcSs", "RpcEptMapper", "DcomLaunch", "WinHttpAutoProxySvc", "WlanSvc", "Wcmsvc", "dot3svc", "LSM", "iphlpsvc", "CryptSvc", "SharedAccess" };
        static readonly HashSet<string> Core_ = new HashSet<string>(StringComparer.OrdinalIgnoreCase) { "System", "svchost.exe", "lsass.exe", "services.exe", "wininit.exe", "winlogon.exe", "csrss.exe", "smss.exe" };
        public static bool Essential(string key) => ServiceOf(key).Length > 0 ? ServiceOf(key).Split(',').Any(Needed.Contains) : Core_.Contains(Path.GetFileName(PathOf(key)));

        /// <summary>Stops the service a process belongs to. Returns false when it has none.</summary>
        public static bool StopService(int pid)
        {
            var l = Services(pid); if (l.Count == 0) return false; Exception last = null;
            foreach (var (name, title) in l) try { using (var s = new ServiceController(name)) { if (!s.CanStop) throw new Exception($"“{title}” can't be stopped."); s.Stop(); s.WaitForStatus(ServiceControllerStatus.Stopped, TimeSpan.FromSeconds(12)); } } catch (Exception e) { last = e; }
            if (last != null) throw new Exception(last is System.ServiceProcess.TimeoutException ? "The service is still stopping." : last.InnerException?.Message ?? last.Message); return true;
        }

        /// <summary>All processes of a program, not only the ones that are online: a browser has a dozen, and one of them does the talking.</summary>
        public static int[] Running(string key)
        {
            var path = PathOf(key); if (ServiceOf(key).Length > 0 || path.IndexOf('\\') < 0) return new int[0]; var name = Path.GetFileNameWithoutExtension(path);
            return System.Diagnostics.Process.GetProcessesByName(name).Where(p => { using (p) return string.Equals(NetStat.ImagePath(p.Id), path, StringComparison.OrdinalIgnoreCase); }).Select(p => p.Id).ToArray();
        }

        /// <summary>Every program that runs, online or not: [{ key, name, svc, pids }]. V2Link's own are left out.</summary>
        public static object[] All()
        {
            var by = new Dictionary<string, (string svc, List<int> pids)>(StringComparer.OrdinalIgnoreCase);
            foreach (var p in System.Diagnostics.Process.GetProcesses()) using (p)
                {
                    if (p.Id <= 4) continue; var path = NetStat.ImagePath(p.Id) ?? ImageOf(p.Id); if (string.IsNullOrEmpty(path) || DataUse.IsOwn(path)) continue; var key = Key(p.Id, path);
                    if (!by.TryGetValue(key, out var x)) by[key] = x = (string.Join(", ", Services(p.Id).Select(v => v.title)), new List<int>()); x.pids.Add(p.Id);
                }
            return by.Select(x => (object)new Dictionary<string, object> { ["key"] = x.Key, ["name"] = Name(x.Key), ["svc"] = x.Value.svc, ["pids"] = x.Value.pids }).ToArray();
        }

        // ---------- the files of a program ----------
        static readonly Regex Store = new Regex(@"^(?<dir>.*\\WindowsApps)\\(?<name>[^\\_]+)_(?<ver>[^\\_]+)_(?<arch>[^\\_]*)_(?<res>[^\\_]*)_(?<pub>[a-z0-9]+)(?<rest>\\.*)$", RegexOptions.IgnoreCase);
        static readonly Regex Versioned = new Regex(@"^(?<dir>.*\\)(?<pre>app-|v)?(?<ver>\d+(\.\d+){1,4}(-[a-z0-9.]+)?)(?<rest>\\.*)$", RegexOptions.IgnoreCase);
        const string Packages = @"SOFTWARE\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\PackageRepository\Packages";

        /// <summary>
        /// Everything that goes offline together with a program: the file itself, the same file in the folder of a newer or older
        /// version, and for an app from the Store all its programs (Gaming Services alone has two).
        /// </summary>
        public static List<string> Files(string path)
        {
            var r = new List<string>(); path = PathOf(path); if (string.IsNullOrWhiteSpace(path)) return r;
            try
            {
                var s = Store.Match(path);
                if (s.Success)
                {
                    foreach (var dir in StoreFolders(s.Groups["dir"].Value, s.Groups["name"].Value, s.Groups["pub"].Value))
                    {
                        var one = dir + s.Groups["rest"].Value; if (File.Exists(one)) r.Add(one);
                        try { r.AddRange(Exes(dir, 0).Take(60)); } catch (Exception) { /* no right to look into the folder: the file alone has to do */ }
                    }
                }
                else
                {
                    var v = Versioned.Match(path); string pre = v.Groups["pre"].Value, rest = v.Groups["rest"].Value;
                    if (v.Success && Directory.Exists(v.Groups["dir"].Value)) foreach (var d in Directory.GetDirectories(v.Groups["dir"].Value, pre + "*")) { if (Versioned.IsMatch(d + "\\x") && File.Exists(d + rest)) r.Add(d + rest); }
                }
            }
            catch (Exception e) { Log.Error("Programs.Files", e); }
            if (r.Count == 0 || File.Exists(path)) r.Insert(0, path); return r.Where(File.Exists).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        }
        static IEnumerable<string> Exes(string dir, int depth)
        {
            foreach (var f in Directory.GetFiles(dir, "*.exe")) yield return f; if (depth >= 3) yield break;
            foreach (var d in Directory.GetDirectories(dir)) { IEnumerable<string> l; try { l = Exes(d, depth + 1).ToList(); } catch (Exception) { continue; } foreach (var f in l) yield return f; }
        }
        static IEnumerable<string> StoreFolders(string dir, string name, string pub)
        {
            var found = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
            foreach (var root in new[] { Registry.LocalMachine, Registry.CurrentUser })
                using (var k = root.OpenSubKey(root == Registry.LocalMachine ? Packages : @"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"))
                    foreach (var p in (k?.GetSubKeyNames() ?? new string[0]).Where(x => x.StartsWith(name + "_", StringComparison.OrdinalIgnoreCase) && x.EndsWith("_" + pub, StringComparison.OrdinalIgnoreCase) && !x.Contains("_~_") && !x.Contains("_split.")))
                        using (var one = k.OpenSubKey(p)) { var f = (one?.GetValue("Path") ?? one?.GetValue("PackageRootFolder")) as string ?? Path.Combine(dir, p); if (Directory.Exists(f)) found.Add(f.TrimEnd('\\')); }
            return found;
        }
    }
}
