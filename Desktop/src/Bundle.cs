using System;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;

namespace V2Link
{
    /// <summary>
    /// Makes V2Link.exe self-contained: the WebView2 libraries and the Xray core are embedded
    /// in the exe and unpacked to %LOCALAPPDATA%\V2Link the first time they are needed.
    /// </summary>
    static class Bundle
    {
        static readonly Assembly Me = Assembly.GetExecutingAssembly();

        public static string LocalDir => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "V2Link Desktop");

        /// <summary>Must run before any WebView2 type is touched.</summary>
        public static void HookAssemblies()
        {
            AppDomain.CurrentDomain.AssemblyResolve += (s, e) =>
            {
                var name = new AssemblyName(e.Name).Name;
                using (var st = Me.GetManifestResourceStream("lib/" + name + ".dll"))
                {
                    if (st == null) return null;
                    var buf = new byte[st.Length];
                    st.Read(buf, 0, buf.Length);
                    return Assembly.Load(buf);
                }
            };
        }

        /// <summary>Loads WebView2Loader.dll: next to the exe if present, otherwise unpacked from the exe.</summary>
        public static void LoadNativeLoader()
        {
            var beside = Path.Combine(Paths.AppDir, "WebView2Loader.dll");
            if (File.Exists(beside)) return;
            try
            {
                var ver = Me.GetName().Version.ToString();
                var dir = Path.Combine(LocalDir, "bin", ver);
                var dll = Path.Combine(dir, "WebView2Loader.dll");
                if (!File.Exists(dll))
                {
                    Directory.CreateDirectory(dir);
                    using (var st = Me.GetManifestResourceStream("lib/WebView2Loader.dll"))
                    using (var fs = File.Create(dll + ".tmp")) st.CopyTo(fs);
                    File.Move(dll + ".tmp", dll);
                }
                if (LoadLibrary(dll) == IntPtr.Zero) Log.Write("Could not load " + dll);
            }
            catch (Exception e) { Log.Error("Bundle.Loader", e); }
        }

        /// <summary>Unpacks bundled core files that are missing (never overwrites a newer, user-updated core).</summary>
        public static void ExtractCore()
        {
            try
            {
                using (var st = Me.GetManifestResourceStream("core.zip"))
                {
                    if (st == null) return;
                    using (var za = new ZipArchive(st))
                    {
                        Directory.CreateDirectory(Paths.CoreDir);
                        foreach (var e in za.Entries)
                        {
                            if (e.Name.Length == 0) continue;
                            var dest = Path.Combine(Paths.CoreDir, e.Name);
                            if (File.Exists(dest)) continue;
                            e.ExtractToFile(dest + ".tmp", true);
                            File.Move(dest + ".tmp", dest);
                            Log.Write("Unpacked " + e.Name);
                        }
                    }
                }
            }
            catch (Exception e) { Log.Error("Bundle.Core", e); }
        }

        // ---------- shortcuts ----------
        static string StartMenuLink => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "V2Link.lnk");
        static string DesktopLink => Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "V2Link.lnk");

        /// <summary>Keeps the Start menu shortcut pointing at this exe (also after the exe is moved).</summary>
        public static void EnsureStartMenu()
        {
            if (Paths.Alone) return;
            try
            {
                if (LinkTarget(StartMenuLink) != Paths.ExePath) MakeLink(StartMenuLink);
                if (File.Exists(DesktopLink) && LinkTarget(DesktopLink) != Paths.ExePath) MakeLink(DesktopLink);
            }
            catch (Exception e) { Log.Error("Shortcut", e); }
        }

        public static bool HasDesktopLink => File.Exists(DesktopLink);

        public static void SetDesktopLink(bool on)
        {
            if (Paths.Alone) return;
            if (on) MakeLink(DesktopLink);
            else if (File.Exists(DesktopLink)) File.Delete(DesktopLink);
        }

        static string LinkTarget(string lnk)
        {
            if (!File.Exists(lnk)) return null;
            dynamic sh = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            dynamic l = sh.CreateShortcut(lnk);
            return (string)l.TargetPath;
        }

        static void MakeLink(string lnk)
        {
            dynamic sh = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
            dynamic l = sh.CreateShortcut(lnk);
            l.TargetPath = Paths.ExePath;
            l.WorkingDirectory = Paths.AppDir;
            l.IconLocation = Paths.ExePath + ",0";
            l.Description = "V2Link — use your own V2Ray / Xray / Outline servers";
            l.Save();
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern IntPtr LoadLibrary(string path);
    }
}
