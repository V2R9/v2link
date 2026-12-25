using System;
using System.Collections;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Security.Principal;
using System.Text;
using System.Web.Script.Serialization;

namespace V2Link
{
    /// <summary>Folders used by the app.</summary>
    static class Paths
    {
        public static string AppDir;   // where V2Link.exe lives
        public static string DataDir;  // %APPDATA%\V2Link (state, logs, runtime config)
        public static string RunDir;   // %APPDATA%\V2Link\run
        public static string LogDir;   // %APPDATA%\V2Link\logs
        public static string CoreDir;  // xray.exe + geo files + wintun.dll
        public static string ExePath;
        /// <summary>A second, separate copy for testing: V2LINK_DATA names its data folder. It leaves Windows' settings (proxy, links, autostart, shortcuts, browsers) alone.</summary>
        public static readonly string Own = Environment.GetEnvironmentVariable("V2LINK_DATA");
        public static bool Alone => !string.IsNullOrEmpty(Own);
        public static string Suffix => Alone ? "." + (Own.ToLowerInvariant().GetHashCode() & 0x7fffffff).ToString("x") : "";

        public static void Init()
        {
            ExePath = System.Reflection.Assembly.GetExecutingAssembly().Location;
            AppDir = Path.GetDirectoryName(ExePath);
            DataDir = Alone ? Own : Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "V2Link");
            RunDir = Path.Combine(DataDir, "run");
            LogDir = Path.Combine(DataDir, "logs");
            Directory.CreateDirectory(RunDir);
            Directory.CreateDirectory(LogDir);
            ResolveCoreDir();
        }

        /// <summary>Where xray.exe and the geo files live.</summary>
        public static void ResolveCoreDir()
        {
            // portable layout (core folder next to the exe) wins; otherwise %LOCALAPPDATA%\V2Link\core
            var local = Path.Combine(AppDir, "core");
            if (File.Exists(Path.Combine(local, "xray.exe"))) { CoreDir = local; return; }
            CoreDir = Path.Combine(Bundle.LocalDir, "core");
        }

        public static bool IsWritable(string dir)
        {
            try
            {
                Directory.CreateDirectory(dir);
                var f = Path.Combine(dir, ".write-test-" + Guid.NewGuid().ToString("N"));
                File.WriteAllText(f, "");
                File.Delete(f);
                return true;
            }
            catch { return false; }
        }

        public static string Xray => Path.Combine(CoreDir, "xray.exe");
        // a copy of xray.exe for server tests: its own name lets TUN send its traffic straight out (not back into the tunnel)
        public static string XrayTest => Path.Combine(CoreDir, "xray-test.exe");
    }

    /// <summary>Gives memory back to Windows. .NET keeps what it once had, for a program that rests in the tray that is a waste.</summary>
    static class Memory
    {
        [System.Runtime.InteropServices.DllImport("psapi.dll")] static extern bool EmptyWorkingSet(IntPtr process);
        [System.Runtime.InteropServices.DllImport("kernel32.dll")] static extern IntPtr OpenProcess(int access, bool inherit, int pid);
        [System.Runtime.InteropServices.DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
        /// <summary>The processes of the window's browser engine. Null while the window is in use.</summary>
        public static Func<int[]> Window;
        static System.Threading.Timer _soon, _watch; static int _last = Environment.TickCount - 600000;
        static void Clean(bool rest)
        {
            try
            {
                _last = Environment.TickCount; System.Runtime.GCSettings.LargeObjectHeapCompactionMode = System.Runtime.GCLargeObjectHeapCompactionMode.CompactOnce; GC.Collect(2, GCCollectionMode.Forced, true, true);
                if (!rest) return; using (var p = System.Diagnostics.Process.GetCurrentProcess()) EmptyWorkingSet(p.Handle);
                foreach (var id in Window?.Invoke() ?? new int[0]) { var h = OpenProcess(0x500 /*SET_QUOTA, QUERY_INFORMATION*/, false, id); if (h != IntPtr.Zero) { EmptyWorkingSet(h); CloseHandle(h); } }
            }
            catch (Exception e) { Log.Error("Memory", e); }
        }
        /// <summary>After something that needed a lot for a moment, or when the window goes to rest.</summary>
        public static void Soon(bool rest = false, int ms = 4000) { _soon?.Dispose(); _soon = new System.Threading.Timer(_ => Clean(rest), null, ms, System.Threading.Timeout.Infinite); }
        /// <summary>Looks once a minute. A clean-up holds the program for some hundredths of a second, so it only happens when it is worth it.</summary>
        public static void Watch() { if (_watch == null) _watch = new System.Threading.Timer(_ => { using (var p = System.Diagnostics.Process.GetCurrentProcess()) if (p.PrivateMemorySize64 > 170L << 20 && Environment.TickCount - _last > 240000) Clean(false); }, null, 60000, 60000); }
    }

    static class Json
    {
        static readonly JavaScriptSerializer S = new JavaScriptSerializer { MaxJsonLength = int.MaxValue, RecursionLimit = 256 };
        public static string Stringify(object o) => S.Serialize(o);
        public static object Parse(string s) => S.DeserializeObject(s);
        public static Dictionary<string, object> Obj(string s) => S.DeserializeObject(s) as Dictionary<string, object>;
    }

    /// <summary>Typed getters for the loosely-typed objects that come from JavaScriptSerializer.</summary>
    static class Args
    {
        public static string Str(this Dictionary<string, object> d, string k, string def = null)
            => d != null && d.TryGetValue(k, out var v) && v != null ? Convert.ToString(v, System.Globalization.CultureInfo.InvariantCulture) : def;
        public static int Int(this Dictionary<string, object> d, string k, int def = 0)
        {
            if (d == null || !d.TryGetValue(k, out var v) || v == null) return def;
            try { return Convert.ToInt32(v, System.Globalization.CultureInfo.InvariantCulture); } catch { return def; }
        }
        public static long Long(this Dictionary<string, object> d, string k, long def = 0)
        {
            if (d == null || !d.TryGetValue(k, out var v) || v == null) return def;
            try { return Convert.ToInt64(v, System.Globalization.CultureInfo.InvariantCulture); } catch { return def; }
        }
        public static double Num(this Dictionary<string, object> d, string k, double def = 0)
        {
            if (d == null || !d.TryGetValue(k, out var v) || v == null) return def;
            try { return Convert.ToDouble(v, System.Globalization.CultureInfo.InvariantCulture); } catch { return def; }
        }
        public static bool Bool(this Dictionary<string, object> d, string k, bool def = false)
        {
            if (d == null || !d.TryGetValue(k, out var v) || v == null) return def;
            if (v is bool b) return b;
            return string.Equals(Convert.ToString(v), "true", StringComparison.OrdinalIgnoreCase);
        }
        public static Dictionary<string, object> Dict(this Dictionary<string, object> d, string k)
            => d != null && d.TryGetValue(k, out var v) ? v as Dictionary<string, object> : null;
        public static List<object> List(this Dictionary<string, object> d, string k)
        {
            if (d == null || !d.TryGetValue(k, out var v) || v == null) return new List<object>();
            if (v is object[] arr) return arr.ToList();
            if (v is ArrayList al) return al.Cast<object>().ToList();
            if (v is IEnumerable<object> e) return e.ToList();
            return new List<object>();
        }
        public static List<string> Strings(this Dictionary<string, object> d, string k)
            => d.List(k).Where(x => x != null).Select(x => Convert.ToString(x)).Where(x => x.Length > 0).ToList();
    }

    static class Log
    {
        static readonly object L = new object();
        public static string File => Path.Combine(Paths.LogDir, "app.log");

        public static void Write(string msg)
        {
            try
            {
                lock (L)
                {
                    var fi = new FileInfo(File);
                    if (fi.Exists && fi.Length > 1_000_000) { System.IO.File.Delete(File + ".old"); fi.MoveTo(File + ".old"); }
                    System.IO.File.AppendAllText(File, DateTime.Now.ToString("yyyy-MM-dd HH:mm:ss") + "  " + msg + Environment.NewLine, Encoding.UTF8);
                }
            }
            catch { /* logging must never throw */ }
        }

        public static void Error(string where, Exception e) => Write($"[{where}] {e.GetType().Name}: {e.Message}");

        /// <summary>Last N lines of a text file, read without locking the writer.</summary>
        public static string Tail(string path, int lines = 400)
        {
            try
            {
                if (!System.IO.File.Exists(path)) return "";
                using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                {
                    long take = Math.Min(fs.Length, 256 * 1024);
                    fs.Seek(-take, SeekOrigin.End);
                    var buf = new byte[take];
                    int n = fs.Read(buf, 0, buf.Length);
                    var text = Encoding.UTF8.GetString(buf, 0, n);
                    var arr = text.Split('\n');
                    return string.Join("\n", arr.Skip(Math.Max(0, arr.Length - lines)));
                }
            }
            catch (Exception e) { return "Could not read log: " + e.Message; }
        }
    }

    static class Sys
    {
        public static bool IsAdmin
        {
            get
            {
                try { return new WindowsPrincipal(WindowsIdentity.GetCurrent()).IsInRole(WindowsBuiltInRole.Administrator); }
                catch { return false; }
            }
        }

        /// <summary>Writes a file atomically (temp file + replace) so a crash never leaves half a file.</summary>
        public static void WriteAtomic(string path, string text)
        {
            var tmp = path + ".tmp";
            System.IO.File.WriteAllText(tmp, text, new UTF8Encoding(false));
            if (System.IO.File.Exists(path))
            {
                try { System.IO.File.Replace(tmp, path, path + ".bak", true); return; }
                catch { System.IO.File.Delete(path); }
            }
            System.IO.File.Move(tmp, path);
        }
    }
}
