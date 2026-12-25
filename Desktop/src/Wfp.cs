using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Net;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace V2Link
{
    /// <summary>
    /// A small wrapper over the Windows Filtering Platform (the engine below Windows Firewall).
    /// Everything is added in a *dynamic* session: if V2Link closes or crashes, Windows removes the filters by itself,
    /// so the PC can never be left without internet. Needs administrator rights.
    /// </summary>
    sealed class Wfp : IDisposable
    {
        public enum Layer { ConnectV4, ConnectV6, AcceptV4, AcceptV6 }

        /// <summary>One blocked connection, as reported by Windows.</summary>
        public sealed class Drop
        {
            public string Path;       // C:\…\app.exe, or "System"
            public string Proto;      // TCP / UDP / ICMP / number
            public IPAddress Remote;
            public int RemotePort, LocalPort;
            public bool Inbound, Loopback;
            public string Tag;        // tag of the filter that blocked it
        }

        /// <summary>What a filter matches. Conditions on the same field are "any of", different fields are "all of".</summary>
        public sealed class Cond
        {
            internal Guid Field; internal int Match; internal int Type; internal object Val;
            internal bool V4Only, V6Only;

            public static Cond App(string path) => new Cond { Field = F_APP, Type = T_BLOB, Val = path };
            public static Cond RemotePort(int p) => new Cond { Field = F_RPORT, Type = T_U16, Val = (ushort)p };
            public static Cond LocalPort(int p) => new Cond { Field = F_LPORT, Type = T_U16, Val = (ushort)p };
            public static Cond Protocol(int p) => new Cond { Field = F_PROTO, Type = T_U8, Val = (byte)p };
            public static Cond Loopback() => new Cond { Field = F_FLAGS, Match = 6 /*ALL_SET*/, Type = T_U32, Val = 1u };
            public static Cond RemoteNet(string cidr) => Net(F_RADDR, cidr);
            public static Cond LocalIp(string ip) => Net(F_LADDR, ip);

            static Cond Net(Guid field, string cidr)
            {
                var parts = cidr.Split('/');
                var a = IPAddress.Parse(parts[0]);
                bool v6 = a.AddressFamily == System.Net.Sockets.AddressFamily.InterNetworkV6;
                int bits = parts.Length > 1 ? int.Parse(parts[1]) : v6 ? 128 : 32;
                return new Cond { Field = field, Type = v6 ? T_V6MASK : T_V4MASK, Val = new KeyValuePair<byte[], int>(a.GetAddressBytes(), bits), V4Only = !v6, V6Only = v6 };
            }
        }

        public sealed class Rule
        {
            public Layer[] Layers = All;
            public byte Weight;       // 0 (last) … 15 (first)
            public bool Block;
            public string Tag = "";
            public List<Cond> Conds = new List<Cond>();
        }

        public static readonly Layer[] All = { Layer.ConnectV4, Layer.ConnectV6, Layer.AcceptV4, Layer.AcceptV6 };
        public static readonly Layer[] Out = { Layer.ConnectV4, Layer.ConnectV6 };

        /// <summary>Raised on a worker thread for every connection one of our own filters blocked.</summary>
        public event Action<Drop> Dropped;

        IntPtr _engine, _sub;
        EventCallback _cb;   // keep the delegate alive while Windows may call it
        readonly Guid _subLayer = Guid.NewGuid();
        List<ulong> _ids = new List<ulong>();
        volatile Dictionary<ulong, KeyValuePair<string, bool>> _tags = new Dictionary<ulong, KeyValuePair<string, bool>>(); // id → (tag, inbound)
        readonly BlockingCollection<Drop> _queue = new BlockingCollection<Drop>(4096);
        readonly object _lock = new object();
        bool _closed;

        public bool Open { get { lock (_lock) return _engine != IntPtr.Zero; } }

        public void Start()
        {
            lock (_lock)
            {
                if (_engine != IntPtr.Zero) return;
                var mem = new Arena();
                try
                {
                    var ses = new SESSION { dd = mem.Display("V2Link App Approval", "Removed automatically when V2Link closes"), flags = 1 /*DYNAMIC*/, txnWait = 10000 };
                    Check(FwpmEngineOpen0(null, 10 /*WINNT*/, IntPtr.Zero, ref ses, out _engine), "open the Windows filter engine");
                    var sl = new SUBLAYER { key = _subLayer, dd = mem.Display("V2Link", "V2Link app approval"), weight = 0xFFFF };
                    Check(FwpmSubLayerAdd0(_engine, ref sl, IntPtr.Zero), "add the V2Link filter layer");

                    // Windows reports what it blocks when this option is on (it is on by default)
                    var on = new VALUE { type = T_U32, val = 1 };
                    FwpmEngineSetOption0(_engine, 0 /*COLLECT_NET_EVENTS*/, ref on);
                    _cb = OnEvent;
                    var tpl = mem.Alloc(32);
                    var sub = new SUBSCRIPTION { template = tpl };
                    var r = FwpmNetEventSubscribe1(_engine, ref sub, _cb, IntPtr.Zero, out _sub);
                    if (r != 0) Log.Write($"WFP events are not available: 0x{r:X8}");
                }
                catch { CloseEngine(); throw; }
                finally { mem.Dispose(); }
                new Thread(Pump) { IsBackground = true, Name = "wfp-events" }.Start();
            }
        }

        void Pump()
        {
            try
            {
                foreach (var d in _queue.GetConsumingEnumerable())
                    try { Dropped?.Invoke(d); } catch (Exception e) { Log.Error("Wfp.Dropped", e); }
            }
            catch (ObjectDisposedException) { }
        }

        readonly Queue<Dictionary<ulong, KeyValuePair<string, bool>>> _past = new Queue<Dictionary<ulong, KeyValuePair<string, bool>>>();
        /// <summary>Puts these rules in place of the previous ones, in one step (there is no moment without rules).</summary>
        public int Replace(IEnumerable<Rule> rules)
        {
            lock (_lock)
            {
                if (_engine == IntPtr.Zero) throw new Exception("App approval is not running.");
                var ids = new List<ulong>();
                var tags = new Dictionary<ulong, KeyValuePair<string, bool>>();
                var mem = new Arena();
                Check(FwpmTransactionBegin0(_engine, 0), "change the filters");
                try
                {
                    foreach (var id in _ids) FwpmFilterDeleteById0(_engine, id);
                    foreach (var r in rules)
                        foreach (var layer in r.Layers)
                        {
                            bool v6 = layer == Layer.ConnectV6 || layer == Layer.AcceptV6;
                            if (!Build(r, v6, mem, out var conds, out int n)) continue;
                            var f = new FILTER
                            {
                                dd = mem.Display("V2Link · " + (r.Tag.Length > 0 ? r.Tag : r.Block ? "block" : "allow"), ""),
                                flags = r.Block ? 8u : 0u, // CLEAR_ACTION_RIGHT: nobody else may turn our block into an allow
                                layer = LayerKey(layer), sub = _subLayer,
                                weight = new VALUE { type = T_U8, val = r.Weight },
                                n = (uint)n, conds = conds,
                                action = r.Block ? 0x1001u : 0x1002u,
                            };
                            Check(FwpmFilterAdd0(_engine, ref f, IntPtr.Zero, out ulong id), "add a filter (" + r.Tag + ")");
                            ids.Add(id);
                            if (r.Block) tags[id] = new KeyValuePair<string, bool>(r.Tag, layer == Layer.AcceptV4 || layer == Layer.AcceptV6);
                        }
                    Check(FwpmTransactionCommit0(_engine), "save the filters");
                }
                catch { FwpmTransactionAbort0(_engine); throw; }
                finally { mem.Dispose(); }
                // Windows reports a blocked attempt a moment later; by then the rules may have changed, so the last few sets are remembered
                _past.Enqueue(_tags); while (_past.Count > 6) _past.Dequeue(); foreach (var old in _past) foreach (var t in old) if (!tags.ContainsKey(t.Key)) tags[t.Key] = t.Value;
                _ids = ids; _tags = tags;
                return ids.Count;
            }
        }

        /// <summary>Fills the native conditions of one rule for IPv4 or IPv6. False: the rule can't match there, leave it out.</summary>
        static bool Build(Rule r, bool v6, Arena mem, out IntPtr conds, out int n)
        {
            conds = IntPtr.Zero; n = 0;
            var list = new List<COND>();
            var need = new HashSet<Guid>(); var have = new HashSet<Guid>();
            foreach (var c in r.Conds)
            {
                need.Add(c.Field);
                if (v6 ? c.V4Only : c.V6Only) continue;
                var nc = new COND { field = c.Field, match = c.Match, value = new VALUE { type = c.Type } };
                switch (c.Type)
                {
                    case T_U8: nc.value.val = (byte)c.Val; break;
                    case T_U16: nc.value.val = (ushort)c.Val; break;
                    case T_U32: nc.value.val = (uint)c.Val; break;
                    case T_BLOB:
                        {
                            var id = AppId((string)c.Val);
                            if (id == null) continue;
                            var data = mem.Alloc(id.Length); Marshal.Copy(id, 0, data, id.Length);
                            var blob = mem.Alloc(16);
                            Marshal.WriteInt32(blob, id.Length); Marshal.WriteIntPtr(blob, 8, data);
                            nc.value.val = (ulong)blob.ToInt64();
                            break;
                        }
                    case T_V4MASK:
                        {
                            var kv = (KeyValuePair<byte[], int>)c.Val;
                            var p = mem.Alloc(8);
                            uint mask = kv.Value == 0 ? 0 : uint.MaxValue << (32 - kv.Value);
                            uint addr = (uint)(kv.Key[0] << 24 | kv.Key[1] << 16 | kv.Key[2] << 8 | kv.Key[3]) & mask;
                            Marshal.WriteInt32(p, unchecked((int)addr)); Marshal.WriteInt32(p, 4, unchecked((int)mask));
                            nc.value.val = (ulong)p.ToInt64();
                            break;
                        }
                    case T_V6MASK:
                        {
                            var kv = (KeyValuePair<byte[], int>)c.Val;
                            var p = mem.Alloc(24);
                            Marshal.Copy(kv.Key, 0, p, 16); Marshal.WriteByte(p, 16, (byte)kv.Value);
                            nc.value.val = (ulong)p.ToInt64();
                            break;
                        }
                }
                have.Add(c.Field);
                list.Add(nc);
            }
            if (!need.SetEquals(have)) return false; // e.g. an IPv4 range on an IPv6 layer: it must not become "match everything"
            list.Sort((a, b) => a.field.CompareTo(b.field));   // same fields next to each other
            n = list.Count;
            if (n == 0) return true;
            int sz = Marshal.SizeOf(typeof(COND));
            conds = mem.Alloc(sz * n);
            for (int i = 0; i < n; i++) Marshal.StructureToPtr(list[i], conds + i * sz, false);
            return true;
        }

        // ---------- blocked-connection events ----------
        void OnEvent(IntPtr ctx, IntPtr ev)
        {
            try
            {
                // FWPM_NET_EVENT2 (x64): header 0…103, type at 104, pointer to the details at 112
                if (ev == IntPtr.Zero || Marshal.ReadInt32(ev, 104) != 3 /*CLASSIFY_DROP*/) return;
                var det = Marshal.ReadIntPtr(ev, 112);
                if (det == IntPtr.Zero) return;
                var fid = (ulong)Marshal.ReadInt64(det);
                if (!_tags.TryGetValue(fid, out var tag)) return; // blocked by someone else
                int flags = Marshal.ReadInt32(ev, 8);
                bool v6 = Marshal.ReadInt32(ev, 12) == 1;
                var d = new Drop { Tag = tag.Key, Inbound = tag.Value, Loopback = Marshal.ReadInt32(det, 28) != 0 };
                int proto = (flags & 1) != 0 ? Marshal.ReadByte(ev, 16) : 0;
                d.Proto = proto == 6 ? "TCP" : proto == 17 ? "UDP" : proto == 1 || proto == 58 ? "ICMP" : proto.ToString();
                if ((flags & 4) != 0)
                {
                    if (v6) { var b = new byte[16]; Marshal.Copy(ev + 36, b, 0, 16); d.Remote = new IPAddress(b); }
                    else { uint a = unchecked((uint)Marshal.ReadInt32(ev, 36)); d.Remote = new IPAddress(new[] { (byte)(a >> 24), (byte)(a >> 16), (byte)(a >> 8), (byte)a }); }
                }
                if ((flags & 8) != 0) d.LocalPort = (ushort)Marshal.ReadInt16(ev, 52);
                if ((flags & 16) != 0) d.RemotePort = (ushort)Marshal.ReadInt16(ev, 54);
                if ((flags & 32) != 0)
                {
                    int size = Marshal.ReadInt32(ev, 64); var data = Marshal.ReadIntPtr(ev, 72);
                    if (size > 2 && size < 65536 && data != IntPtr.Zero) d.Path = NtPath.ToDos(Marshal.PtrToStringUni(data, size / 2).TrimEnd('\0'));
                }
                if (string.IsNullOrEmpty(d.Path)) d.Path = "System";
                if (!_closed) _queue.TryAdd(d);
            }
            catch { /* never throw into Windows */ }
        }

        // ---------- app ids ----------
        static readonly ConcurrentDictionary<string, byte[]> Ids = new ConcurrentDictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);

        /// <summary>Windows' identifier of a program: its device path in lower case, UTF-16, zero ended.</summary>
        static byte[] AppId(string path)
        {
            if (string.IsNullOrEmpty(path)) return null;
            return Ids.GetOrAdd(path, p =>
            {
                if (!p.Equals("System", StringComparison.OrdinalIgnoreCase) && FwpmGetAppIdFromFileName0(p, out var blob) == 0 && blob != IntPtr.Zero)
                {
                    try
                    {
                        var b = new byte[Marshal.ReadInt32(blob)];
                        Marshal.Copy(Marshal.ReadIntPtr(blob, 8), b, 0, b.Length);
                        return b;
                    }
                    finally { FwpmFreeMemory0(ref blob); }
                }
                var nt = p.Equals("System", StringComparison.OrdinalIgnoreCase) ? "System" : NtPath.FromDos(p);
                return nt == null ? null : Encoding.Unicode.GetBytes(nt + "\0");
            });
        }

        public void Dispose()
        {
            _closed = true;
            lock (_lock) CloseEngine();
            _queue.CompleteAdding();
        }

        void CloseEngine()
        {
            if (_engine == IntPtr.Zero) return;
            if (_sub != IntPtr.Zero) { FwpmNetEventUnsubscribe0(_engine, _sub); _sub = IntPtr.Zero; }
            FwpmEngineClose0(_engine); // the dynamic session ends here: every filter goes with it
            _engine = IntPtr.Zero;
            _ids = new List<ulong>(); _tags = new Dictionary<ulong, KeyValuePair<string, bool>>();
        }

        static void Check(uint r, string what)
        {
            if (r == 0) return;
            if (r == 5) throw new Exception("App approval needs administrator rights. Use “Restart as Administrator”.");
            if (r == 0x6D9 || r == 1062) throw new Exception("The Windows service “Base Filtering Engine” is not running. Start it, then try again.");
            throw new Exception($"Windows could not {what} (0x{r:X8}).");
        }

        static Guid LayerKey(Layer l) => l == Layer.ConnectV4 ? L_CONN4 : l == Layer.ConnectV6 ? L_CONN6 : l == Layer.AcceptV4 ? L_ACC4 : L_ACC6;

        // ---------- native ----------
        static readonly Guid L_CONN4 = new Guid("c38d57d1-05a7-4c33-904f-7fbceee60e82");
        static readonly Guid L_CONN6 = new Guid("4a72393b-319f-44bc-84c3-ba54dcb3b6b4");
        static readonly Guid L_ACC4 = new Guid("e1cd9fe7-f4b5-4273-96c0-592e487b8650");
        static readonly Guid L_ACC6 = new Guid("a3b42c97-9f04-4672-b87e-cee9c483257f");
        static readonly Guid F_APP = new Guid("d78e1e87-8644-4ea5-9437-d809ecefc971");
        static readonly Guid F_PROTO = new Guid("3971ef2b-623e-4f9a-8cb1-6e79b806b9a7");
        static readonly Guid F_RADDR = new Guid("b235ae9a-1d64-49b8-a44c-5ff3d9095045");
        static readonly Guid F_LADDR = new Guid("d9ee00de-c1ef-4617-bfe3-ffd8f5a08957");
        static readonly Guid F_RPORT = new Guid("c35a604d-d22b-4e1a-91b4-68f674ee674b");
        static readonly Guid F_LPORT = new Guid("0c1ba1af-5765-453f-af22-a8f791ac775b");
        static readonly Guid F_FLAGS = new Guid("632ce23b-5167-435c-86d7-e903684aa80c");
        const int T_U8 = 1, T_U16 = 2, T_U32 = 3, T_BLOB = 12, T_V4MASK = 256, T_V6MASK = 257;

        // x64 layouts (V2Link is built for x64 only)
        [StructLayout(LayoutKind.Sequential)] struct DISPLAY { public IntPtr name, desc; }
        [StructLayout(LayoutKind.Sequential)] struct VALUE { public int type; public ulong val; }
        [StructLayout(LayoutKind.Sequential)] struct COND { public Guid field; public int match; public VALUE value; }
        [StructLayout(LayoutKind.Sequential)] struct BLOB { public uint size; public IntPtr data; }
        [StructLayout(LayoutKind.Sequential)]
        struct SESSION { public Guid key; public DISPLAY dd; public uint flags, txnWait, pid; public IntPtr sid, user; public int kernel; }
        [StructLayout(LayoutKind.Sequential)]
        struct SUBLAYER { public Guid key; public DISPLAY dd; public uint flags; public IntPtr provider; public BLOB data; public ushort weight; }
        [StructLayout(LayoutKind.Sequential)]
        struct FILTER
        {
            public Guid key; public DISPLAY dd; public uint flags; public IntPtr provider; public BLOB data;
            public Guid layer, sub; public VALUE weight; public uint n; public IntPtr conds;
            public uint action; public Guid callout; public ulong ctx1, ctx2; public IntPtr reserved; public ulong id; public VALUE effective;
        }
        [StructLayout(LayoutKind.Sequential)] struct SUBSCRIPTION { public IntPtr template; public uint flags; public Guid session; }

        /// <summary>Native struct sizes, checked by the tests against the Windows headers.</summary>
        internal static int[] Sizes() => new[]
        {
            Marshal.SizeOf(typeof(VALUE)), Marshal.SizeOf(typeof(COND)), Marshal.SizeOf(typeof(SESSION)),
            Marshal.SizeOf(typeof(SUBLAYER)), Marshal.SizeOf(typeof(FILTER)), Marshal.SizeOf(typeof(SUBSCRIPTION)),
        };

        delegate void EventCallback(IntPtr context, IntPtr ev);

        [DllImport("fwpuclnt.dll", CharSet = CharSet.Unicode)] static extern uint FwpmEngineOpen0(string server, uint auth, IntPtr identity, ref SESSION session, out IntPtr engine);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmEngineClose0(IntPtr engine);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmEngineSetOption0(IntPtr engine, int option, ref VALUE value);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmSubLayerAdd0(IntPtr engine, ref SUBLAYER sub, IntPtr sd);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmFilterAdd0(IntPtr engine, ref FILTER filter, IntPtr sd, out ulong id);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmFilterDeleteById0(IntPtr engine, ulong id);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmTransactionBegin0(IntPtr engine, uint flags);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmTransactionCommit0(IntPtr engine);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmTransactionAbort0(IntPtr engine);
        [DllImport("fwpuclnt.dll", CharSet = CharSet.Unicode)] static extern uint FwpmGetAppIdFromFileName0(string file, out IntPtr blob);
        [DllImport("fwpuclnt.dll")] static extern void FwpmFreeMemory0(ref IntPtr p);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmNetEventSubscribe1(IntPtr engine, ref SUBSCRIPTION sub, EventCallback cb, IntPtr ctx, out IntPtr handle);
        [DllImport("fwpuclnt.dll")] static extern uint FwpmNetEventUnsubscribe0(IntPtr engine, IntPtr handle);

        /// <summary>Native memory that lives as long as one call.</summary>
        sealed class Arena : IDisposable
        {
            readonly List<IntPtr> _p = new List<IntPtr>();
            public IntPtr Alloc(int n)
            {
                var p = Marshal.AllocHGlobal(n);
                for (int i = 0; i < n; i++) Marshal.WriteByte(p, i, 0);
                _p.Add(p); return p;
            }
            IntPtr Str(string s) { var p = Marshal.StringToHGlobalUni(s ?? ""); _p.Add(p); return p; }
            public DISPLAY Display(string name, string desc) => new DISPLAY { name = Str(name), desc = Str(desc) };
            public void Dispose() { foreach (var p in _p) Marshal.FreeHGlobal(p); _p.Clear(); }
        }
    }

    /// <summary>\device\harddiskvolume3\… ↔ C:\…</summary>
    static class NtPath
    {
        static Dictionary<string, string> _map; static DateTime _at;
        static readonly object L = new object();

        static Dictionary<string, string> Map(bool fresh = false)
        {
            lock (L)
            {
                if (_map != null && !fresh && (DateTime.UtcNow - _at).TotalSeconds < 60) return _map;
                var m = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase);
                for (char c = 'A'; c <= 'Z'; c++)
                {
                    var sb = new StringBuilder(512);
                    if (QueryDosDevice(c + ":", sb, sb.Capacity) == 0) continue;
                    var dev = sb.ToString();
                    if (dev.StartsWith(@"\??\")) continue; // subst drives
                    if (!m.ContainsKey(dev)) m[dev] = c + ":";
                }
                _map = m; _at = DateTime.UtcNow;
                return m;
            }
        }

        public static string ToDos(string nt)
        {
            if (string.IsNullOrEmpty(nt) || !nt.StartsWith(@"\device\", StringComparison.OrdinalIgnoreCase)) return nt;
            for (int pass = 0; pass < 2; pass++)
                foreach (var kv in Map(pass == 1))
                    if (nt.Length > kv.Key.Length && nt[kv.Key.Length] == '\\' && nt.StartsWith(kv.Key, StringComparison.OrdinalIgnoreCase))
                        return RealCase(kv.Value + nt.Substring(kv.Key.Length));
            return nt;
        }

        public static string FromDos(string path)
        {
            if (path == null || path.Length < 3 || path[1] != ':') return null;
            foreach (var kv in Map()) if (string.Equals(kv.Value, path.Substring(0, 2), StringComparison.OrdinalIgnoreCase)) return (kv.Key + path.Substring(2)).ToLowerInvariant();
            return null;
        }

        static readonly ConcurrentDictionary<string, string> Cases = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        /// <summary>Windows reports app paths in lower case; this gives back the real spelling (Discord.exe, not discord.exe).</summary>
        static string RealCase(string path) => Cases.GetOrAdd(path, p =>
        {
            try
            {
                var fi = new System.IO.FileInfo(p);
                if (!fi.Exists) return p;
                var parts = new List<string>();
                System.IO.FileSystemInfo cur = fi;
                var dir = fi.Directory;
                while (dir != null)
                {
                    var hit = dir.GetFileSystemInfos(cur.Name);
                    parts.Insert(0, hit.Length > 0 ? hit[0].Name : cur.Name);
                    cur = dir; dir = dir.Parent;
                }
                return char.ToUpperInvariant(p[0]) + ":\\" + string.Join("\\", parts);
            }
            catch { return p; }
        });

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern uint QueryDosDevice(string dev, StringBuilder target, int max);
    }
}
