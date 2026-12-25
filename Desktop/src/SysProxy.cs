using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>
    /// Sets the Windows (WinINet) proxy used by browsers and most apps, and restores the user's
    /// previous settings afterwards. The previous settings are saved to disk first, so they are
    /// restored even after a crash (on the next start).
    /// </summary>
    static class SysProxy
    {
        const string Key = @"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
        static string BackupFile => Path.Combine(Paths.DataDir, "proxy-backup.json");
        static readonly object L = new object();

        public static bool Active => File.Exists(BackupFile);

        public static void Set(string server, string bypass)
        {
            if (Paths.Alone) return;
            lock (L)
            {
                if (!File.Exists(BackupFile))
                {
                    var cur = Read();
                    if ((string)cur["server"] == server) cur["ours"] = true;
                    Sys.WriteAtomic(BackupFile, Json.Stringify(cur));
                }
                Apply(flags: 0x1 | 0x2, server: server, bypass: string.IsNullOrWhiteSpace(bypass) ? "<local>" : bypass, pac: null);
                Log.Write("System proxy set to " + server);
            }
        }

        public static void Restore()
        {
            lock (L)
            {
                if (!File.Exists(BackupFile)) return;
                try
                {
                    var b = Json.Obj(File.ReadAllText(BackupFile));
                    var server = b.Str("server", "");
                    // never "restore" our own proxy (e.g. if the backup was taken while we were active)
                    bool ours = b.Bool("ours");
                    int flags = 0x1;
                    if (b.Bool("enabled") && !ours) flags |= 0x2;
                    if (!string.IsNullOrEmpty(b.Str("pac"))) flags |= 0x4;
                    if (b.Bool("autoDetect")) flags |= 0x8;
                    Apply(flags, server, b.Str("bypass", ""), b.Str("pac"));
                    File.Delete(BackupFile);
                    Log.Write("System proxy restored");
                }
                catch (Exception e)
                {
                    Log.Error("SysProxy.Restore", e);
                    try { Apply(0x1, "", "", null); File.Delete(BackupFile); } catch { }
                }
            }
        }

        /// <summary>Called on start: a leftover backup means V2Link did not exit cleanly.</summary>
        public static void RecoverIfNeeded()
        {
            if (Paths.Alone) return;
            if (File.Exists(BackupFile)) { Log.Write("Recovering system proxy after an unclean exit"); Restore(); }
        }

        public static Dictionary<string, object> Read()
        {
            var d = new Dictionary<string, object>();
            using (var k = Registry.CurrentUser.OpenSubKey(Key))
            {
                d["enabled"] = Convert.ToInt32(k?.GetValue("ProxyEnable") ?? 0) == 1;
                d["server"] = k?.GetValue("ProxyServer") as string ?? "";
                d["bypass"] = k?.GetValue("ProxyOverride") as string ?? "";
                d["pac"] = k?.GetValue("AutoConfigURL") as string ?? "";
            }
            bool autoDetect = false;
            try
            {
                using (var k = Registry.CurrentUser.OpenSubKey(Key + @"\Connections"))
                {
                    if (k?.GetValue("DefaultConnectionSettings") is byte[] blob && blob.Length > 8) autoDetect = (blob[8] & 0x8) != 0;
                }
            }
            catch { }
            d["autoDetect"] = autoDetect;
            return d;
        }

        // ---- InternetSetOption(INTERNET_OPTION_PER_CONNECTION_OPTION) ----
        const int INTERNET_OPTION_PER_CONNECTION_OPTION = 75;
        const int INTERNET_OPTION_SETTINGS_CHANGED = 39;
        const int INTERNET_OPTION_REFRESH = 37;
        const int INTERNET_OPTION_PROXY_SETTINGS_CHANGED = 95;

        static void Apply(int flags, string server, string bypass, string pac)
        {
            var opts = new List<(int id, object val)> { (1, flags) };
            if ((flags & 0x2) != 0) { opts.Add((2, server ?? "")); opts.Add((3, bypass ?? "")); }
            else { opts.Add((2, server ?? "")); opts.Add((3, bypass ?? "")); }
            if (!string.IsNullOrEmpty(pac)) opts.Add((4, pac));

            // INTERNET_PER_CONN_OPTION on x64: DWORD dwOption; [pad]; union (8 bytes) => 16 bytes
            int optSize = IntPtr.Size == 8 ? 16 : 12;
            int valOffset = IntPtr.Size == 8 ? 8 : 4;
            IntPtr pOpts = Marshal.AllocHGlobal(optSize * opts.Count);
            var strings = new List<IntPtr>();
            try
            {
                for (int i = 0; i < opts.Count; i++)
                {
                    IntPtr p = pOpts + i * optSize;
                    Marshal.WriteInt64(p, 0); if (optSize == 16) Marshal.WriteInt64(p + 8, 0);
                    Marshal.WriteInt32(p, opts[i].id);
                    if (opts[i].val is int iv) Marshal.WriteInt32(p + valOffset, iv);
                    else
                    {
                        var s = Marshal.StringToHGlobalUni((string)opts[i].val);
                        strings.Add(s);
                        Marshal.WriteIntPtr(p + valOffset, s);
                    }
                }
                // INTERNET_PER_CONN_OPTION_LIST: DWORD dwSize; LPWSTR pszConnection; DWORD count; DWORD error; ptr options
                int listSize = IntPtr.Size == 8 ? 40 : 20;
                IntPtr pList = Marshal.AllocHGlobal(listSize);
                try
                {
                    for (int i = 0; i < listSize; i += 4) Marshal.WriteInt32(pList + i, 0);
                    if (IntPtr.Size == 8)
                    {
                        Marshal.WriteInt32(pList, listSize);
                        Marshal.WriteIntPtr(pList + 8, IntPtr.Zero);     // LAN connection
                        Marshal.WriteInt32(pList + 16, opts.Count);
                        Marshal.WriteInt32(pList + 20, 0);
                        Marshal.WriteIntPtr(pList + 24, pOpts);
                    }
                    else
                    {
                        Marshal.WriteInt32(pList, listSize);
                        Marshal.WriteIntPtr(pList + 4, IntPtr.Zero);
                        Marshal.WriteInt32(pList + 8, opts.Count);
                        Marshal.WriteInt32(pList + 12, 0);
                        Marshal.WriteIntPtr(pList + 16, pOpts);
                    }
                    if (!InternetSetOption(IntPtr.Zero, INTERNET_OPTION_PER_CONNECTION_OPTION, pList, listSize))
                        Log.Write("InternetSetOption failed: " + Marshal.GetLastWin32Error());
                }
                finally { Marshal.FreeHGlobal(pList); }
            }
            finally
            {
                foreach (var s in strings) Marshal.FreeHGlobal(s);
                Marshal.FreeHGlobal(pOpts);
            }

            // keep the plain registry values in sync too (some apps read these directly)
            try
            {
                using (var k = Registry.CurrentUser.CreateSubKey(Key))
                {
                    k.SetValue("ProxyEnable", (flags & 0x2) != 0 ? 1 : 0, RegistryValueKind.DWord);
                    k.SetValue("ProxyServer", server ?? "", RegistryValueKind.String);
                    k.SetValue("ProxyOverride", bypass ?? "", RegistryValueKind.String);
                    if (string.IsNullOrEmpty(pac)) k.DeleteValue("AutoConfigURL", false);
                    else k.SetValue("AutoConfigURL", pac, RegistryValueKind.String);
                }
            }
            catch (Exception e) { Log.Error("SysProxy.Registry", e); }

            InternetSetOption(IntPtr.Zero, INTERNET_OPTION_PROXY_SETTINGS_CHANGED, IntPtr.Zero, 0);
            InternetSetOption(IntPtr.Zero, INTERNET_OPTION_SETTINGS_CHANGED, IntPtr.Zero, 0);
            InternetSetOption(IntPtr.Zero, INTERNET_OPTION_REFRESH, IntPtr.Zero, 0);
        }

        [DllImport("wininet.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        static extern bool InternetSetOption(IntPtr hInternet, int dwOption, IntPtr lpBuffer, int dwBufferLength);
    }
}
