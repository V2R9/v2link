using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace V2Link
{
    /// <summary>
    /// What every program really sends to the internet and receives from it. Windows reports each piece of data together with the
    /// program it belongs to (Event Tracing, provider Microsoft-Windows-Kernel-Network); that needs administrator rights.
    /// Traffic inside this PC and in the home network doesn't count, except what a program hands to V2Link's own ports: that is
    /// on its way to the internet. V2Link and its engine are left out, they only carry what the others use.
    /// </summary>
    static unsafe class Traffic
    {
        static readonly string Session = "V2Link traffic" + Paths.Suffix; // the test copy counts for itself
        static Guid _provider = new Guid("7dd42a49-5329-4832-8dfd-43d979153a88");

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] static extern int StartTraceW(out ulong session, string name, IntPtr properties);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode)] static extern int ControlTraceW(ulong session, string name, IntPtr properties, int code);
        [DllImport("advapi32.dll")] static extern int EnableTraceEx2(ulong session, ref Guid provider, int code, byte level, ulong any, ulong all, int timeout, IntPtr parameters);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern ulong OpenTraceW(IntPtr logfile);
        [DllImport("advapi32.dll")] static extern int ProcessTrace(ulong[] traces, int count, IntPtr from, IntPtr to);
        [DllImport("advapi32.dll")] static extern int CloseTrace(ulong trace);
        [DllImport("kernel32.dll")] static extern IntPtr OpenProcess(int access, bool inherit, int pid);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern bool QueryFullProcessImageNameW(IntPtr h, int flags, StringBuilder name, ref int size);

        [UnmanagedFunctionPointer(CallingConvention.StdCall)] delegate void Record(byte* record);
        static Record _callback; // Windows calls it for as long as the session runs: it must not be collected

        sealed class Sum { public long Down, Up, DownNow, UpNow; }
        static readonly object L = new object();
        static readonly Dictionary<int, (string path, long at)> Paths_ = new Dictionary<int, (string, long)>();
        static readonly Dictionary<string, Sum> Sums = new Dictionary<string, Sum>(StringComparer.OrdinalIgnoreCase);
        static readonly Stopwatch Clock = Stopwatch.StartNew();
        static ulong _session, _trace; static long _rateAt; static Dictionary<string, (double down, double up)> _rates = new Dictionary<string, (double, double)>(StringComparer.OrdinalIgnoreCase);
        static volatile bool _running; static HashSet<int> _ownPorts = new HashSet<int>();
        static readonly int[] _tcp = new int[65536], _udp = new int[65536]; // which program used a local port last: a connection is often over before anybody can look it up

        public static bool Running => _running;
        /// <summary>The process that used a local port last, 0 when nobody did.</summary>
        public static int PidOf(bool udp, int port) => port < 0 || port > 65535 ? 0 : (udp ? _udp : _tcp)[port];
        /// <summary>The local ports through which programs hand their traffic to V2Link.</summary>
        public static void OwnPorts(IEnumerable<int> ports) => _ownPorts = new HashSet<int>(ports.Where(p => p > 0));
        public static bool IsOwnPort(int port) => _ownPorts.Contains(port);

        /// <summary>EVENT_TRACE_PROPERTIES for a session that hands its events over at once, with room for the name behind it.</summary>
        static IntPtr Properties()
        {
            int size = 120 + 2 * (Session.Length + 1); var p = Marshal.AllocHGlobal(size); for (int i = 0; i < size; i++) Marshal.WriteByte(p, i, 0);
            Marshal.WriteInt32(p, 0, size); Marshal.WriteInt32(p, 40, 1); Marshal.WriteInt32(p, 44, 0x20000);              // size, clock, WNODE_FLAG_TRACED_GUID
            Marshal.WriteInt32(p, 48, 64); Marshal.WriteInt32(p, 52, 8); Marshal.WriteInt32(p, 56, 64);                    // buffers: 64 KB, 8 to 64 of them
            Marshal.WriteInt32(p, 64, 0x100); Marshal.WriteInt32(p, 68, 1); Marshal.WriteInt32(p, 116, 120); return p;      // real time, handed over every second, place of the name
        }

        public static void Start()
        {
            if (_running || IntPtr.Size != 8) return;
            var p = Properties();
            try
            {
                ControlTraceW(0, Session, p, 1); Marshal.FreeHGlobal(p); p = Properties(); // one that a crash left behind
                int e = StartTraceW(out _session, Session, p); if (e != 0) { if (e != 5) Log.Write($"Data counter: Windows said {e}"); return; } // 5: not allowed without administrator rights
                e = EnableTraceEx2(_session, ref _provider, 1, 4, 0x30, 0, 0, IntPtr.Zero); if (e != 0) { Log.Write($"Data counter: Windows said {e} for its network events"); Stop(); return; }
                _running = true; new Thread(Listen) { IsBackground = true, Name = "traffic", Priority = ThreadPriority.AboveNormal }.Start();
            }
            catch (Exception x) { Log.Error("Traffic", x); Stop(); }
            finally { Marshal.FreeHGlobal(p); }
        }

        static void Listen()
        {
            var name = Marshal.StringToHGlobalUni(Session); var f = Marshal.AllocHGlobal(448); // EVENT_TRACE_LOGFILEW
            try
            {
                for (int i = 0; i < 448; i += 8) Marshal.WriteInt64(f, i, 0);
                _callback = OnRecord; Marshal.WriteIntPtr(f, 8, name); Marshal.WriteInt32(f, 28, 0x10000100); Marshal.WriteIntPtr(f, 424, Marshal.GetFunctionPointerForDelegate(_callback)); // real time, new record format
                _trace = OpenTraceW(f); if (_trace == ulong.MaxValue) { Log.Write($"Data counter: could not listen ({Marshal.GetLastWin32Error()})"); return; }
                ProcessTrace(new[] { _trace }, 1, IntPtr.Zero, IntPtr.Zero); // comes back when the session ends
            }
            catch (Exception e) { Log.Error("Traffic.Listen", e); }
            finally { _running = false; Marshal.FreeHGlobal(f); Marshal.FreeHGlobal(name); }
        }

        public static void Stop()
        {
            _running = false; var p = Properties();
            try { ControlTraceW(0, Session, p, 1); if (_trace != 0 && _trace != ulong.MaxValue) CloseTrace(_trace); _trace = 0; _session = 0; }
            catch (Exception e) { Log.Error("Traffic.Stop", e); }
            finally { Marshal.FreeHGlobal(p); }
        }

        /// <summary>One piece of data. 10, 11, 42, 43: sent and received over IPv4 (TCP, UDP); 26, 27, 58, 59: over IPv6.</summary>
        static void OnRecord(byte* r)
        {
            try
            {
                int id = *(ushort*)(r + 40); bool v4 = id == 10 || id == 11 || id == 42 || id == 43, v6 = id == 26 || id == 27 || id == 58 || id == 59; if (!v4 && !v6) return;
                int len = *(ushort*)(r + 86); byte* d = *(byte**)(r + 96); if (len < (v4 ? 20 : 44)) return;
                int pid = *(int*)d; uint size = *(uint*)(d + 4); if (size == 0 || size > 0x4000000) return;
                byte* a = d + 8, b = a + (v4 ? 4 : 16), ports = b + (v4 ? 4 : 16);
                if (!(v4 ? Far4(a) || Far4(b) : Far6(a) || Far6(b)))
                {
                    // nobody on the internet: only the way into V2Link's own ports counts
                    if (!(v4 ? a[0] == 127 : Loop6(a))) return; int p1 = ports[0] << 8 | ports[1], p2 = ports[2] << 8 | ports[3]; if (!_ownPorts.Contains(p1) && !_ownPorts.Contains(p2)) return;
                }
                bool sent = id == 10 || id == 42 || id == 26 || id == 58;
                lock (L)
                {
                    var path = PathOf(pid); if (path == null) return;
                    if (sent) (id == 42 || id == 58 ? _udp : _tcp)[ports[2] << 8 | ports[3]] = pid; // what is sent has the local port second
                    if (!Sums.TryGetValue(path, out var s)) Sums[path] = s = new Sum(); if (sent) { s.Up += size; s.UpNow += size; } else { s.Down += size; s.DownNow += size; }
                }
            }
            catch (Exception) { /* never into Windows' thread */ }
        }

        /// <summary>An address on the internet: not this PC, not the home network, not everybody at once.</summary>
        static bool Far4(byte* a) => !(a[0] == 0 || a[0] == 10 || a[0] == 127 || a[0] >= 224 || (a[0] == 192 && a[1] == 168) || (a[0] == 172 && a[1] >= 16 && a[1] < 32) || (a[0] == 169 && a[1] == 254) || (a[0] == 100 && a[1] >= 64 && a[1] < 128));
        static bool Far6(byte* a) => (a[0] & 0xE0) == 0x20; // 2000::/3, the part of IPv6 that is in use
        static bool Loop6(byte* a) { for (int i = 0; i < 15; i++) if (a[i] != 0) return false; return a[15] == 1; }

        /// <summary>The program of a process number; null for V2Link's own. Numbers are used again by other programs, so an answer holds for a while only.</summary>
        static string PathOf(int pid)
        {
            long now = Clock.ElapsedMilliseconds; if (Paths_.TryGetValue(pid, out var k) && now - k.at < 20000) return k.path;
            string path = pid == 4 ? "System" : null;
            if (pid > 4)
            {
                var h = OpenProcess(0x1000, false, pid);
                if (h != IntPtr.Zero) { var s = new StringBuilder(1024); int n = s.Capacity; if (QueryFullProcessImageNameW(h, 0, s, ref n)) path = s.ToString(); CloseHandle(h); }
                else if (k.path != null) path = k.path; // it has just ended; these are its last words
            }
            if (path != null) path = DataUse.IsOwn(path) ? null : Programs.Key(pid, path);
            Paths_[pid] = (path, now); if (Paths_.Count > 3000) foreach (var old in Paths_.Where(x => now - x.Value.at > 60000).Select(x => x.Key).ToList()) Paths_.Remove(old);
            return path;
        }

        /// <summary>Bytes of every program since the last call.</summary>
        public static Dictionary<string, (long down, long up)> Take()
        {
            lock (L) { var r = Sums.Where(x => x.Value.Down + x.Value.Up > 0).ToDictionary(x => x.Key, x => (x.Value.Down, x.Value.Up), StringComparer.OrdinalIgnoreCase); foreach (var s in Sums.Values) s.Down = s.Up = 0; return r; }
        }

        /// <summary>Bytes per second of every program that moves something, as of the last second or two.</summary>
        public static Dictionary<string, (double down, double up)> Rates()
        {
            lock (L)
            {
                long now = Clock.ElapsedMilliseconds; double t = (now - _rateAt) / 1000.0; if (t < 1) return _rates; _rateAt = now;
                _rates = t > 30 ? new Dictionary<string, (double, double)>(StringComparer.OrdinalIgnoreCase) : Sums.Where(x => x.Value.DownNow + x.Value.UpNow > 0).ToDictionary(x => x.Key, x => (x.Value.DownNow / t, x.Value.UpNow / t), StringComparer.OrdinalIgnoreCase);
                foreach (var s in Sums.Values) s.DownNow = s.UpNow = 0; return _rates;
            }
        }
    }
}
