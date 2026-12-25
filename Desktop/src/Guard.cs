using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Management;
using System.Net;
using System.Runtime.InteropServices;
using System.Security.Cryptography.X509Certificates;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// App approval: which programs may use the internet.
    ///   off     nothing is asked (rules for single apps still count)
    ///   notify  nothing is blocked, but you hear about every program that goes online for the first time
    ///   ask     every program is blocked until you allow it, and V2Link asks
    ///   lock    the same without asking: only allowed programs work
    /// Rules per program: allow, block, vpn (only while it goes through the VPN).
    /// </summary>
    static class Guard
    {
        sealed class Rule
        {
            public string Key, Name, Action, Signer;
            public List<string> Paths = new List<string>(); // the same program in more than one folder (after updates)
            public long Until, At;
            public bool Expired => Until > 0 && Until < Now;
        }
        sealed class Wait
        {
            public string Key, Path, Kind = "ask";
            public int Count;
            public long First, Last, Muted;
            public readonly List<Dictionary<string, object>> Dests = new List<Dictionary<string, object>>();
        }

        static readonly object L = new object();
        static readonly object Applying = new object();
        static readonly Dictionary<string, Rule> Rules = new Dictionary<string, Rule>();
        static readonly Dictionary<string, Wait> Waiting = new Dictionary<string, Wait>();
        static readonly HashSet<string> Known = new HashSet<string>();
        public static void NamesArrived()
        {
            lock (L) { foreach (var r in Recent) DnsNames.Fill(r); foreach (var w in Waiting.Values) foreach (var x in w.Dests) DnsNames.Fill(x); }
            Bump();
        }

        static readonly LinkedList<Dictionary<string, object>> Recent = new LinkedList<Dictionary<string, object>>();
        static string _mode = "off";
        static bool _lan = true, _dns = true, _windows = true, _popup = true;
        static int[] _ports = { 10808, 10809 };
        static string[] _tun = { "172.19.0.1", "fdfe:dcba:9876::1" };
        static Wfp _wfp;
        static string _error;
        static int _filters;
        static long _blockedTotal;
        static Timer _timer;
        static bool _knownReady;

        static long Now => (long)(DateTime.UtcNow - new DateTime(1970, 1, 1)).TotalMilliseconds;
        static string File_ => Path.Combine(Paths.DataDir, "guard.json");

        /// <summary>Something changed that the window should show.</summary>
        public static event Action Changed;
        /// <summary>A program is waiting for an answer.</summary>
        public static event Action Asked;

        // ---------- start / settings ----------
        public static void Init()
        {
            Load();
            _timer = new Timer(_ => { try { Tick(); } catch (Exception e) { Log.Error("Guard.Tick", e); } }, null, 3000, 4000);
            if (NeedsEngine && Sys.IsAdmin) Task.Run(() => TryApply());
        }

        static bool Enforcing => _mode == "ask" || _mode == "lock";
        static bool NeedsEngine { get { lock (L) return Enforcing || Held.Count > 0 || Rules.Values.Any(r => !r.Expired && r.Action != "allow"); } }
        static readonly HashSet<string> Held = new HashSet<string>(StringComparer.OrdinalIgnoreCase); static readonly Dictionary<string, string[]> Holders = new Dictionary<string, string[]>();
        /// <summary>Keeps these programs offline until the list changes. Every part of V2Link that asks for it ("weak" internet mode, "blocked" apps) has its own list. Never written to disk.</summary>
        public static void Hold(string who, IEnumerable<string> paths)
        {
            lock (L) { Holders[who] = paths.Where(File.Exists).ToArray(); var now = new HashSet<string>(Holders.Values.SelectMany(x => x), StringComparer.OrdinalIgnoreCase); if (now.SetEquals(Held)) return; Held.Clear(); Held.UnionWith(now); }
            Apply();
        }

        static void Load()
        {
            try
            {
                if (!File.Exists(File_)) return;
                var d = Json.Obj(File.ReadAllText(File_));
                lock (L)
                {
                    _mode = d.Str("mode", "off"); _lan = d.Bool("lan", true); _dns = d.Bool("dns", true);
                    _windows = d.Bool("windows", true); _popup = d.Bool("popup", true);
                    var p = d.List("ports").Select(x => Convert.ToInt32(x)).Where(x => x > 0).ToArray(); if (p.Length > 0) _ports = p;
                    foreach (var o in d.List("rules").OfType<Dictionary<string, object>>())
                    {
                        var r = new Rule { Key = o.Str("key"), Name = o.Str("name"), Action = o.Str("action", "allow"), Signer = o.Str("signer"), Paths = o.Strings("paths"), Until = o.Long("until"), At = o.Long("at") };
                        if (!string.IsNullOrEmpty(r.Key) && r.Paths.Count > 0 && !r.Expired) Rules[r.Key] = r;
                    }
                    foreach (var k in d.Strings("known")) Known.Add(k);
                    _knownReady = Known.Count > 0;
                }
            }
            catch (Exception e) { Log.Error("Guard.Load", e); }
        }

        static void Save()
        {
            Dictionary<string, object> d;
            lock (L)
                d = new Dictionary<string, object>
                {
                    ["mode"] = _mode, ["lan"] = _lan, ["dns"] = _dns, ["windows"] = _windows, ["popup"] = _popup, ["ports"] = _ports,
                    ["rules"] = Rules.Values.Select(r => (object)new Dictionary<string, object> { ["key"] = r.Key, ["name"] = r.Name, ["action"] = r.Action, ["signer"] = r.Signer, ["paths"] = r.Paths, ["until"] = r.Until, ["at"] = r.At }).ToArray(),
                    ["known"] = Known.ToArray(),
                };
            try { Sys.WriteAtomic(File_, Json.Stringify(d)); } catch (Exception e) { Log.Error("Guard.Save", e); }
        }

        public static object Set(Dictionary<string, object> a)
        {
            bool turnedOn;
            lock (L)
            {
                var before = _mode;
                _mode = a.Str("mode", _mode); _lan = a.Bool("lan", _lan); _dns = a.Bool("dns", _dns);
                _windows = a.Bool("windows", _windows); _popup = a.Bool("popup", _popup);
                if (a.ContainsKey("ports")) { var p = a.List("ports").Select(x => Convert.ToInt32(x)).Where(x => x > 0).Distinct().ToArray(); if (p.Length > 0) _ports = p; }
                if (a.ContainsKey("tun")) { var t = a.Strings("tun").Where(x => IPAddress.TryParse(x, out _)).ToArray(); if (t.Length > 0) _tun = t; }
                turnedOn = before != _mode;
                if (turnedOn) Waiting.Clear();
                if (_mode == "notify" && before != "notify") _knownReady = false; // learn what is online now, then report only new ones
            }
            if (turnedOn) Log.Write("App approval: " + _mode);
            Save();
            Apply();
            Changed?.Invoke();
            return Get();
        }

        /// <summary>Allow / block / vpn / forget. minutes = 0: for good.</summary>
        public static object Decide(string path, string action, int minutes)
        {
            if (string.IsNullOrEmpty(path)) throw new Exception("No program chosen");
            var key = KeyOf(path);
            lock (L)
            {
                if (action == "forget") Rules.Remove(key);
                else
                {
                    if (!Rules.TryGetValue(key, out var r)) Rules[key] = r = new Rule { Key = key };
                    if (!r.Paths.Contains(path, StringComparer.OrdinalIgnoreCase)) r.Paths.Add(path);
                    if (Waiting.TryGetValue(key, out var w) && !r.Paths.Contains(w.Path, StringComparer.OrdinalIgnoreCase)) r.Paths.Add(w.Path);
                    r.Action = action; r.Name = NameOf(path); r.At = Now; r.Until = minutes > 0 ? Now + minutes * 60000L : 0;
                }
                Waiting.Remove(key);
            }
            if (action != "forget") Task.Run(() => { var s = Signature.Of(path); lock (L) if (Rules.TryGetValue(key, out var r)) r.Signer = s; Save(); });
            Save();
            Apply();
            Changed?.Invoke();
            return Get();
        }

        /// <summary>"Not now": stays blocked, and V2Link doesn't ask about it for a while.</summary>
        public static void Mute(string path, int minutes)
        {
            lock (L)
                if (Waiting.TryGetValue(KeyOf(path), out var w))
                {
                    if (w.Kind == "new") Waiting.Remove(w.Key);
                    else w.Muted = Now + Math.Max(1, minutes) * 60000L;
                }
            Changed?.Invoke();
        }

        /// <summary>Allows every program that is online right now (a comfortable start for "ask").</summary>
        public static int AllowCurrent()
        {
            int n = 0;
            foreach (var path in Online().Select(x => x.Key).Distinct(StringComparer.OrdinalIgnoreCase))
            {
                var key = KeyOf(path);
                lock (L)
                {
                    if (Rules.ContainsKey(key)) continue;
                    Rules[key] = new Rule { Key = key, Paths = new List<string> { path }, Action = "allow", Name = NameOf(path), At = Now };
                    Waiting.Remove(key); n++;
                }
            }
            Save(); Apply(); Changed?.Invoke();
            Task.Run(() =>
            {
                List<Rule> rs; lock (L) rs = Rules.Values.Where(r => r.Signer == null).ToList();
                foreach (var r in rs) r.Signer = Signature.Of(r.Paths[0]);
                Save();
            });
            return n;
        }

        public static List<string> CurrentApps() => Online().Select(x => x.Key).Distinct(StringComparer.OrdinalIgnoreCase).Where(p => { lock (L) return !Rules.ContainsKey(KeyOf(p)); }).ToList();

        // ---------- the filters ----------
        static readonly string[] Lan4 = { "10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16", "169.254.0.0/16", "224.0.0.0/4", "255.255.255.255/32" };
        static readonly string[] Lan6 = { "fe80::/10", "fc00::/7", "ff00::/8" };

        static void TryApply() { try { Apply(); } catch (Exception e) { Log.Error("Guard.Apply", e); Changed?.Invoke(); } }

        static void Apply()
        {
            lock (Applying)
            {
                try
                {
                    if (!NeedsEngine) { _wfp?.Dispose(); _wfp = null; _filters = 0; _error = null; return; }
                    if (!Sys.IsAdmin) { _error = "admin"; if (Enforcing) throw new Exception("App approval needs administrator rights. Use “Restart as Administrator”."); return; }
                    if (_wfp == null || !_wfp.Open)
                    {
                        var w = new Wfp();
                        w.Start();
                        w.Dropped += OnDrop;
                        _wfp = w;
                    }
                    _filters = _wfp.Replace(Build());
                    _error = null;
                }
                catch (Exception e) { _error = e.Message; throw; }
            }
        }

        internal static string[] TestOnly; // for tests: "every other program" then means only these, so a test never cuts the PC off
        static List<Wfp.Rule> Build()
        {
            var res = new List<Wfp.Rule>();
            void Add(byte weight, bool block, string tag, Wfp.Layer[] layers, params Wfp.Cond[] conds) =>
                res.Add(new Wfp.Rule { Weight = weight, Block = block, Tag = tag, Layers = layers ?? Wfp.All, Conds = conds.ToList() });
            // every program without a decision
            void Rest(byte weight, Wfp.Layer[] layers, params Wfp.Cond[] conds)
            {
                if (TestOnly == null) Add(weight, true, "ask", layers, conds);
                else foreach (var p in TestOnly) Add(weight, true, "ask", layers, new[] { Wfp.Cond.App(p) }.Concat(conds).ToArray());
            }
            var ports = _ports.Select(Wfp.Cond.RemotePort).ToArray();
            List<Rule> rules; bool strict = Enforcing;
            lock (L) rules = Rules.Values.Where(r => !r.Expired).ToList();

            // V2Link itself, the VPN core and the LAN engine
            foreach (var own in Own()) Add(15, false, "V2Link", null, Wfp.Cond.App(own));

            foreach (var r in rules)
                foreach (var p in r.Paths)
                {
                    var app = Wfp.Cond.App(p);
                    if (r.Action == "allow") { if (strict) Add(13, false, "allowed", null, app); }
                    else if (r.Action == "vpn")
                    {
                        Add(14, false, "through the VPN", Wfp.Out, new[] { app, Wfp.Cond.Loopback() }.Concat(ports).ToArray());
                        foreach (var t in _tun) Add(10, false, "through the VPN", null, app, Wfp.Cond.LocalIp(t));
                        Add(9, true, "vpn", null, app);
                    }
                    else
                    {
                        // a blocked program must not slip out through V2Link's own proxy ports either
                        if (!strict) Add(12, true, "block", Wfp.Out, new[] { app, Wfp.Cond.Loopback() }.Concat(ports).ToArray());
                        Add(9, true, "block", null, app);
                    }
                }
            string[] held; lock (L) held = Held.ToArray();
            foreach (var p in held) { Add(14, true, "held", Wfp.Out, new[] { Wfp.Cond.App(p), Wfp.Cond.Loopback() }.Concat(ports).ToArray()); Add(14, true, "held", null, Wfp.Cond.App(p)); }
            if (strict) Rest(12, Wfp.Out, new[] { Wfp.Cond.Loopback() }.Concat(ports).ToArray());
            Add(11, false, "this PC", null, Wfp.Cond.Loopback());
            if (!strict) return res;

            if (_windows) foreach (var w in WindowsPrograms()) Add(8, false, "Windows", null, Wfp.Cond.App(w));
            if (_dns) Add(7, false, "DNS", Wfp.Out, Wfp.Cond.RemotePort(53));
            if (_lan)
            {
                Add(6, false, "home network", null, Lan4.Select(Wfp.Cond.RemoteNet).ToArray());
                Add(6, false, "home network", null, Lan6.Select(Wfp.Cond.RemoteNet).ToArray());
            }
            Add(5, false, "DHCP", null, Wfp.Cond.Protocol(17), Wfp.Cond.RemotePort(67), Wfp.Cond.RemotePort(68), Wfp.Cond.RemotePort(547), Wfp.Cond.RemotePort(546));
            Add(5, false, "ICMP", null, Wfp.Cond.Protocol(1), Wfp.Cond.Protocol(58));
            Rest(0, null);
            return res;
        }

        static IEnumerable<string> Own() => new[] { Paths.ExePath, Paths.Xray, Paths.XrayTest }.Where(File.Exists);

        static IEnumerable<string> WindowsPrograms()
        {
            var win = Environment.GetFolderPath(Environment.SpecialFolder.Windows);
            yield return "System";
            foreach (var n in new[] { "svchost.exe", "lsass.exe", "services.exe", "smartscreen.exe" })
            {
                var p = Path.Combine(win, "System32", n);
                if (File.Exists(p)) yield return p;
            }
            string[] dirs;
            try { dirs = Directory.GetDirectories(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Microsoft\Windows Defender\Platform")); }
            catch { dirs = new string[0]; }
            foreach (var d in dirs) { var p = Path.Combine(d, "MsMpEng.exe"); if (File.Exists(p)) yield return p; }
        }

        // ---------- what was blocked ----------
        static void OnDrop(Wfp.Drop d)
        {
            var key = KeyOf(d.Path);
            bool ask = false, reapply = false;
            long now = Now;
            Interlocked.Increment(ref _blockedTotal);
            Rule moved = null;
            lock (L)
            {
                if (Rules.TryGetValue(key, out var r) && !r.Expired && !r.Paths.Contains(d.Path, StringComparer.OrdinalIgnoreCase)) moved = r;
            }
            if (moved != null)
            {
                // the same program in a new folder (it updated itself): carry the rule over, unless its publisher changed
                var signer = Signature.Of(d.Path);
                lock (L)
                    if (moved.Action != "allow" || (!string.IsNullOrEmpty(signer) && signer == moved.Signer))
                    {
                        moved.Paths.Add(d.Path);
                        moved.Paths.RemoveAll(p => !p.Equals("System", StringComparison.OrdinalIgnoreCase) && !File.Exists(p));
                        if (moved.Paths.Count == 0) moved.Paths.Add(d.Path);
                        reapply = true;
                    }
            }
            if (reapply) { Save(); TryApply(); Changed?.Invoke(); return; }

            string ip = d.Remote == null ? "" : (d.Remote.IsIPv4MappedToIPv6 ? d.Remote.MapToIPv4() : d.Remote).ToString();
            bool proxy = d.Loopback && _ports.Contains(d.RemotePort);
            var dest = new Dictionary<string, object> { ["ip"] = proxy ? "" : ip, ["port"] = d.RemotePort, ["proto"] = d.Proto, ["cc"] = d.Remote == null || proxy ? "" : GeoIp.Lookup(d.Remote), ["host"] = proxy ? "the VPN" : DnsNames.Of(ip), ["n"] = 1 };
            lock (L)
            {
                // log: repeat attempts to the same place are one line with a counter
                var last = Recent.FirstOrDefault(x => (string)x["path"] == d.Path && (string)x["ip"] == ip && (int)x["port"] == d.RemotePort && (bool)x["inbound"] == d.Inbound);
                if (last != null) { last["n"] = (int)last["n"] + 1; last["t"] = now; Recent.Remove(last); Recent.AddFirst(last); }
                else
                {
                    Recent.AddFirst(new Dictionary<string, object> { ["t"] = now, ["path"] = d.Path, ["name"] = NameOf(d.Path), ["ip"] = ip, ["port"] = d.RemotePort, ["proto"] = d.Proto, ["cc"] = dest["cc"], ["host"] = dest["host"], ["why"] = d.Tag, ["inbound"] = d.Inbound, ["n"] = 1 });
                    while (Recent.Count > 300) Recent.RemoveLast();
                }
                if (d.Tag == "ask" && !d.Inbound)
                {
                    bool isNew = !Waiting.TryGetValue(key, out var w);
                    if (isNew) Waiting[key] = w = new Wait { Key = key, Path = d.Path, First = now };
                    w.Count++; w.Last = now; w.Path = d.Path;
                    var same = w.Dests.FirstOrDefault(x => (string)x["ip"] == (string)dest["ip"] && (int)x["port"] == d.RemotePort);
                    if (same != null) { same["n"] = (int)same["n"] + 1; if ((string)same["host"] == "") same["host"] = dest["host"]; }
                    else { w.Dests.Insert(0, dest); if (w.Dests.Count > 6) w.Dests.RemoveAt(6); }
                    ask = _mode == "ask" && (isNew || (w.Muted > 0 && w.Muted < now));
                    if (ask) w.Muted = 0;
                }
            }
            Bump();
            if (ask) Asked?.Invoke();
        }

        static long _lastBump; static int _bumpQueued;
        /// <summary>Tells the window about changes, at most twice a second.</summary>
        static void Bump()
        {
            if (Interlocked.Exchange(ref _bumpQueued, 1) == 1) return;
            var wait = (int)Math.Max(0, 500 - (Now - _lastBump));
            Task.Delay(wait).ContinueWith(_ => { _lastBump = Now; Interlocked.Exchange(ref _bumpQueued, 0); Changed?.Invoke(); });
        }

        static void Tick()
        {
            bool expired;
            lock (L)
            {
                var gone = Rules.Values.Where(r => r.Expired).Select(r => r.Key).ToList();
                foreach (var k in gone) Rules.Remove(k);
                expired = gone.Count > 0;
            }
            if (expired) { Save(); TryApply(); Changed?.Invoke(); }
            if (_mode != "notify") return;
            // new programs: no blocking, just tell
            var fresh = new List<KeyValuePair<string, Dictionary<string, object>>>();
            foreach (var kv in Online())
            {
                var key = KeyOf(kv.Key);
                lock (L)
                {
                    if (!Known.Add(key) || !_knownReady || Rules.ContainsKey(key)) continue;
                    fresh.Add(kv);
                    var c = kv.Value; var ip = c.Str("ra", "");
                    var w = new Wait { Key = key, Path = kv.Key, Kind = "new", First = Now, Last = Now, Count = 1 };
                    if (ip.Length > 0) w.Dests.Add(new Dictionary<string, object> { ["ip"] = ip, ["port"] = c.Int("rp"), ["proto"] = c.Str("p"), ["cc"] = c.Str("cc"), ["host"] = DnsNames.Of(ip), ["n"] = 1 });
                    Waiting[key] = w;
                }
            }
            bool first = !_knownReady;
            _knownReady = true;
            if (first || fresh.Count > 0) Save();
            if (fresh.Count > 0) { Changed?.Invoke(); Asked?.Invoke(); }
        }

        /// <summary>Programs with a connection to the internet or the home network right now.</summary>
        static IEnumerable<KeyValuePair<string, Dictionary<string, object>>> Online()
        {
            var own = new HashSet<string>(Own(), StringComparer.OrdinalIgnoreCase);
            var win = new HashSet<string>(WindowsPrograms(), StringComparer.OrdinalIgnoreCase);
            foreach (var c in NetStat.Snapshot())
            {
                var path = c.Str("path", ""); var ra = c.Str("ra", "");
                if (path.Length == 0 || own.Contains(path) || win.Contains(path)) continue;
                bool viaProxy = ra == "127.0.0.1" && _ports.Contains(c.Int("rp"));
                if (c.Str("p") == "UDP") { if (c.Str("la", "").StartsWith("127.") || c.Str("la") == "::1") continue; }
                else if (ra.Length == 0 || c.Str("s") == "LISTEN" || ((ra.StartsWith("127.") || ra == "::1") && !viaProxy)) continue;
                yield return new KeyValuePair<string, Dictionary<string, object>>(path, c);
            }
        }

        // ---------- for the window ----------
        public static Dictionary<string, object> Get()
        {
            lock (L)
            {
                return new Dictionary<string, object>
                {
                    ["mode"] = _mode, ["lan"] = _lan, ["dns"] = _dns, ["windows"] = _windows, ["popup"] = _popup,
                    ["admin"] = Sys.IsAdmin, ["active"] = _wfp != null && _wfp.Open, ["filters"] = _filters, ["error"] = _error, ["blocked"] = _blockedTotal,
                    ["rules"] = Rules.Values.Where(r => !r.Expired).OrderByDescending(r => r.At).Select(r => (object)new Dictionary<string, object>
                    {
                        ["path"] = r.Paths.Last(), ["name"] = r.Name ?? NameOf(r.Paths.Last()), ["file"] = Path.GetFileName(r.Paths.Last()), ["action"] = r.Action, ["until"] = r.Until, ["at"] = r.At, ["signer"] = r.Signer ?? "",
                        ["missing"] = !r.Paths.Any(p => p.Equals("System", StringComparison.OrdinalIgnoreCase) || File.Exists(p)),
                    }).ToArray(),
                    ["waiting"] = WaitList(false),
                };
            }
        }

        /// <summary>Programs that wait for an answer. forPopup: leaves out the ones put off with "Not now".</summary>
        public static object[] WaitList(bool forPopup)
        {
            lock (L)
                return Waiting.Values.Where(w => !forPopup || w.Muted < Now).OrderByDescending(w => w.Last).Select(w => (object)new Dictionary<string, object>
                {
                    ["path"] = w.Path, ["name"] = NameOf(w.Path), ["file"] = Path.GetFileName(w.Path), ["kind"] = w.Kind, ["count"] = w.Count,
                    ["first"] = w.First, ["last"] = w.Last, ["muted"] = w.Muted > Now, ["dests"] = w.Dests.Select(x => (object)new Dictionary<string, object>(x)).ToArray(),
                }).ToArray();
        }

        public static object[] History() { lock (L) return Recent.Select(x => (object)new Dictionary<string, object>(x)).ToArray(); }
        public static void ClearHistory() { lock (L) { Recent.Clear(); Waiting.Clear(); } Changed?.Invoke(); }
        public static bool Popup => _popup;
        public static string Mode => _mode;

        public static void Stop()
        {
            try { _timer?.Dispose(); } catch { }
            lock (Applying) { try { _wfp?.Dispose(); } catch { } _wfp = null; }
        }

        // ---------- names ----------
        static readonly Regex Store = new Regex(@"\\windowsapps\\([^\\_]+)_[^\\]*__([a-z0-9]+)\\", RegexOptions.IgnoreCase | RegexOptions.Compiled);
        static readonly Regex Version = new Regex(@"\\(?:app-|v)?\d+(?:\.\d+){1,4}(?:-[a-z0-9]+)?(?=\\)", RegexOptions.IgnoreCase | RegexOptions.Compiled);

        /// <summary>One key per program, the same before and after an update (version folders are ignored).</summary>
        public static string KeyOf(string path)
        {
            var p = (path ?? "").Trim().ToLowerInvariant();
            p = Store.Replace(p, m => @"\windowsapps\" + m.Groups[1].Value + "_" + m.Groups[2].Value + "\\");
            return Version.Replace(p, @"\*");
        }

        static readonly ConcurrentDictionary<string, string> Names = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        public static string NameOf(string path) => Names.GetOrAdd(path ?? "", p =>
        {
            if (p.Equals("System", StringComparison.OrdinalIgnoreCase)) return "Windows (kernel)";
            var file = Path.GetFileName(p);
            if (file.Equals("svchost.exe", StringComparison.OrdinalIgnoreCase)) return "Windows services";
            var d = NetStat.Description(p);
            return d.Length > 1 && d.Length < 60 ? d : Path.GetFileNameWithoutExtension(file);
        });

        /// <summary>Extra facts for the question window: publisher, folder, icon.</summary>
        public static Dictionary<string, object> Details(string path)
        {
            var sys = path.Equals("System", StringComparison.OrdinalIgnoreCase);
            return new Dictionary<string, object>
            {
                ["path"] = path, ["name"] = NameOf(path), ["file"] = Path.GetFileName(path), ["icon"] = NetStat.Icon(path),
                ["signer"] = sys ? "Microsoft Windows" : Signature.Of(path), ["folder"] = sys ? "" : Path.GetDirectoryName(path),
            };
        }
    }

    /// <summary>Who signed a program. Only a valid signature counts; the check works offline.</summary>
    static class Signature
    {
        static readonly ConcurrentDictionary<string, string> Cache = new ConcurrentDictionary<string, string>(StringComparer.OrdinalIgnoreCase);

        public static string Of(string path)
        {
            try
            {
                if (string.IsNullOrEmpty(path) || path.Equals("System", StringComparison.OrdinalIgnoreCase)) return "Microsoft Windows";
                var fi = new FileInfo(path);
                if (!fi.Exists) return "";
                return Cache.GetOrAdd(path + "|" + fi.LastWriteTimeUtc.Ticks + "|" + fi.Length, _ => Read(path));
            }
            catch { return ""; }
        }

        static string Read(string path)
        {
            if (SfcIsFileProtected(IntPtr.Zero, path)) return "Microsoft Windows"; // a file Windows itself guards against changes
            var file = new FILEINFO { size = (uint)Marshal.SizeOf(typeof(FILEINFO)), path = path };
            var pf = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(FILEINFO)));
            try
            {
                Marshal.StructureToPtr(file, pf, false);
                var d = new TRUSTDATA { size = (uint)Marshal.SizeOf(typeof(TRUSTDATA)), ui = 2, revocation = 0, choice = 1, info = pf, state = 1, flags = 0x1000 /*no network*/ | 0x10 /*no revocation*/ };
                var g = new Guid("00AAC56B-CD44-11d0-8CC2-00C04FC295EE");
                int r = WinVerifyTrust(new IntPtr(-1), ref g, ref d);
                d.state = 2;
                WinVerifyTrust(new IntPtr(-1), ref g, ref d);
                if (r != 0) return "";
                using (var c = new X509Certificate2(X509Certificate.CreateFromSignedFile(path))) return c.GetNameInfo(X509NameType.SimpleName, false);
            }
            catch { return ""; }
            finally { Marshal.DestroyStructure(pf, typeof(FILEINFO)); Marshal.FreeHGlobal(pf); }
        }

        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        struct FILEINFO { public uint size; [MarshalAs(UnmanagedType.LPWStr)] public string path; public IntPtr handle, subject; }
        [StructLayout(LayoutKind.Sequential)]
        struct TRUSTDATA { public uint size; public IntPtr policy, sip; public uint ui, revocation, choice; public IntPtr info; public uint state; public IntPtr stateData, url; public uint flags, context; public IntPtr settings; }
        [DllImport("wintrust.dll", CharSet = CharSet.Unicode)] static extern int WinVerifyTrust(IntPtr hwnd, ref Guid action, ref TRUSTDATA data);
        [DllImport("sfc.dll", CharSet = CharSet.Unicode)] static extern bool SfcIsFileProtected(IntPtr rpc, string file);
    }

    /// <summary>Site names for addresses, taken from Windows' own DNS cache (nothing is sent anywhere).</summary>
    static class DnsNames
    {
        static volatile Dictionary<string, string> _map = new Dictionary<string, string>();
        static long _at = -100000; static volatile int _busy;

        /// <summary>The name if it is known already; otherwise "" now, and the cache is read in the background.</summary>
        public static string Of(string ip)
        {
            if (string.IsNullOrEmpty(ip)) return "";
            if (_map.TryGetValue(ip, out var n)) return n;
            if (Math.Abs(Environment.TickCount - _at) >= 3000 && _busy == 0) Task.Run(() => Refresh());
            return "";
        }

        /// <summary>The same for a question that can wait: Windows' list is read again every eight seconds at most.</summary>
        public static string Later(string ip) => _map.TryGetValue(ip, out var n) ? n : Math.Abs(Environment.TickCount - _at) < 8000 ? "" : Of(ip);
        /// <summary>Reads Windows' list again, unless that was a moment ago.</summary>
        public static void Read() { if (Math.Abs(Environment.TickCount - _at) >= 3000) Refresh(); }

        public static void Fill(IDictionary<string, object> row)
        {
            if (row.TryGetValue("host", out var h) && (string)h == "" && row.TryGetValue("ip", out var ip) && _map.TryGetValue((string)ip, out var n)) row["host"] = n;
        }

        static void Refresh()
        {
            if (Interlocked.Exchange(ref _busy, 1) == 1) return;
            try
            {
                var m = new Dictionary<string, string>(_map);
                if (m.Count > 6000) m.Clear();
                using (var s = new ManagementObjectSearcher(@"root\StandardCimv2", "SELECT Entry, Data, Type FROM MSFT_DNSClientCache") { Options = { Timeout = TimeSpan.FromSeconds(4) } })
                using (var res = s.Get())
                    foreach (ManagementObject o in res)
                        using (o)
                        {
                            var type = Convert.ToInt32(o["Type"] ?? 0);
                            var data = o["Data"] as string; var name = o["Entry"] as string;
                            if ((type == 1 || type == 28) && !string.IsNullOrEmpty(data) && !string.IsNullOrEmpty(name)) m[data] = name;
                        }
                _map = m;
            }
            catch (Exception e) { Log.Error("DnsNames", e); }
            finally { _at = Environment.TickCount; Interlocked.Exchange(ref _busy, 0); }
            Guard.NamesArrived();
        }
    }
}
