using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// V2Link's own network between friends (what Radmin VPN and Hamachi do). Everyone gets an address 10.66.x.y and a
    /// network adapter; games see the others as if they were on the same LAN.
    ///
    /// How members find each other: encrypted notes on public meeting servers (see Meeting). How they connect: every member
    /// opens a UDP port straight to the internet and a second one through their VPN server. Each side tries every address of
    /// the other one at the same time (that opens home routers) and the path with the lowest ping carries the traffic. When
    /// both routers are too strict, the VPN server's address still works, and after that another member passes it on.
    /// </summary>
    sealed class MeshEngine : IDisposable
    {
        public sealed class Options
        {
            public string Nick = "Player"; public int Port, Mtu = 1300; public string Path = "auto"; // auto | direct | vpn (hides this PC's address)
            public bool Relay = true, Upnp = true, Files, Rdp, Priority = true, Adapter = true, Presence = true;
            public List<string> Servers = new List<string>(); public HashSet<string> Blocked = new HashSet<string>();
        }

        const byte Data = 0, Ping = 1, Pong = 2, Note = 3, PassOn = 4, Passed = 5, Ack = 6;
        const int Room = 10; // free space in front of a packet for the SOCKS header
        public const string DefaultServers = "mqtts://broker.emqx.io:8883 mqtts://broker.hivemq.com:8883 mqtts://test.mosquitto.org:8886";
        static readonly string[] Stun = { "stun.cloudflare.com:3478", "stun.l.google.com:19302", "stun.sipgate.net:3478" };

        public Options Opt { get; private set; }
        public readonly string Id; public string Ip { get; private set; }
        readonly KeyPair _me; readonly Action<string> _saveIp;
        readonly ConcurrentDictionary<string, Net> _nets = new ConcurrentDictionary<string, Net>();
        readonly ConcurrentDictionary<uint, Link> _byIndex = new ConcurrentDictionary<uint, Link>();
        volatile Dictionary<uint, Link> _route = new Dictionary<uint, Link>();
        volatile Gate _v4, _v6, _vpn;
        List<Meeting> _servers = new List<Meeting>();
        Wintun _tun; public string AdapterError = "";
        Timer _tick; int _ticking; long _nextGates, _nextStun, _nextRoute; int _stunTurn;
        volatile bool _stop, _fast; int _portBase; string _upnp;
        public string Game = "";
        static readonly Stopwatch Clock = Stopwatch.StartNew();
        static long Now => Clock.ElapsedMilliseconds;

        /// <summary>V2Link's SOCKS / HTTP ports that always go through the VPN; 0 while the VPN is off.</summary>
        public Func<int> VpnSocks = () => 0, VpnHttp = () => 0;
        public event Action Changed; public event Action<Link, Dictionary<string, object>> Message;
        internal Action<Link, byte[], int> Delivered; internal Func<string, bool> TestDeny; // tests only

        public MeshEngine(KeyPair me, string ip, Options opt, Action<string> saveIp)
        {
            _me = me; Id = KeyPair.IdOf(me.Public); Opt = opt; _saveIp = saveIp; Ip = string.IsNullOrEmpty(ip) ? IpFor(0) : ip;
        }

        // ---------- networks and members ----------
        public sealed class Net
        {
            public string Key, Name, Topic; public byte[] Secret; public Aead Signal; public KeyPair Once = KeyPair.New();
            public readonly ConcurrentDictionary<string, Link> Links = new ConcurrentDictionary<string, Link>();
            internal long NextHello, LastHello = -100000; internal volatile bool Ask = true;
        }

        public sealed class Link
        {
            public Net Net; public string Id, Nick = "", Version = "", Game = ""; public uint Ip; internal byte[] Once; internal Session S;
            internal List<Candidate> Spots = new List<Candidate>(); internal readonly ConcurrentDictionary<string, Way> Ways = new ConcurrentDictionary<string, Way>();
            internal volatile Way Best; internal long Rx, Tx, LastRx = -1000000, LastNote, BurstUntil, NextInfo, OnlineSince; public bool Online;
            internal volatile Dictionary<string, int> Reach = new Dictionary<string, int>();
            internal readonly ConcurrentDictionary<uint, Letter> Out = new ConcurrentDictionary<uint, Letter>(); internal readonly Dictionary<uint, byte[][]> In = new Dictionary<uint, byte[][]>(); internal readonly Queue<uint> Done = new Queue<uint>();
        }
        internal sealed class Letter { public byte[][] Parts; public bool[] Ok; public int Tries; public long Next; }
        internal sealed class Candidate { public string Kind; public IPEndPoint At; }

        /// <summary>One possible path to a member: one of our ports + one of their addresses, or another member who passes it on.</summary>
        internal sealed class Way
        {
            public Gate Gate; public IPEndPoint At; public Link Relay; public string Kind; public double Rtt = -1, Jitter; public long LastRx = -1000000, NextPing;
            public uint Seq; readonly uint[] _seq = new uint[32]; readonly long[] _sent = new long[32]; readonly bool[] _ok = new bool[32];
            public uint Sent() { lock (_seq) { uint s = ++Seq; _seq[s % 32] = s; _sent[s % 32] = Now; _ok[s % 32] = false; return s; } }
            public void Got(uint s)
            {
                lock (_seq)
                {
                    int i = (int)(s % 32); if (_seq[i] != s || _ok[i]) return;
                    _ok[i] = true; double ms = Math.Max(0.1, Clock.Elapsed.TotalMilliseconds - _sent[i]);
                    if (Rtt < 0) { Rtt = ms; for (int k = 0; k < 32; k++) if (k != i) _seq[k] = 0; } // pings from before the path opened don't count as lost
                    else { Jitter += (Math.Abs(ms - Rtt) - Jitter) / 6; Rtt += (ms - Rtt) / (ms < Rtt ? 3 : 6); }
                }
            }
            public int Loss() { lock (_seq) { int n = 0, lost = 0; for (int i = 0; i < 32; i++) if (_seq[i] != 0 && Now - _sent[i] > 1500 && Now - _sent[i] < 90000) { n++; if (!_ok[i]) lost++; } return n < 4 ? 0 : 100 * lost / n; } }
            public bool Alive => Now - LastRx < 7000 && Rtt >= 0;
            public bool Lossy; public long NextLoss;
            public double Score => Rtt + Jitter / 2 + (Kind == "relay" ? 20 : Kind == "vpn" ? 6 : 0);
        }

        // ---------- start, change, stop ----------
        public void Start()
        {
            _portBase = Opt.Port > 0 ? Opt.Port : 0;
            NetworkChange.NetworkAddressChanged += NetChanged;
            Servers();
            _tick = new Timer(_ => { if (_stop || Interlocked.Exchange(ref _ticking, 1) == 1) return; try { Tick(); } catch (Exception e) { Log.Error("Mesh.Tick", e); } finally { Interlocked.Exchange(ref _ticking, 0); } }, null, 0, 200);
            if (Opt.Adapter) Task.Run(() => SetupAdapter());
        }
        void NetChanged(object s, EventArgs e) { _nextGates = Now + 1500; }

        public void Apply(Options o)
        {
            var old = Opt; Opt = o;
            if (string.Join(" ", old.Servers) != string.Join(" ", o.Servers)) Servers();
            if (old.Path != o.Path || old.Port != o.Port) { _portBase = o.Port; CloseGates(); _nextGates = 0; }
            if (old.Mtu != o.Mtu || old.Priority != o.Priority) Task.Run(() => TuneAdapter());
            foreach (var n in _nets.Values) foreach (var l in n.Links.Values) l.NextInfo = 0;
        }

        /// <summary>The networks to be in: key (any stable id), name, password.</summary>
        public void SetNets(IEnumerable<(string key, string name, string pass)> list)
        {
            var want = list.ToList();
            foreach (var k in _nets.Keys.Except(want.Select(w => w.key)).ToList())
                if (_nets.TryRemove(k, out var gone)) { Bye(gone); foreach (var l in gone.Links.Values) Drop(l); }
            foreach (var (key, name, pass) in want)
            {
                if (_nets.ContainsKey(key)) continue;
                var secret = Kdf.Password(name, pass);
                var net = new Net { Key = key, Name = name, Secret = Kdf.Key(secret, "traffic"), Signal = new Aead(Kdf.Key(secret, "notes")), Topic = "v2link/n1/" + Hex(Kdf.Key(secret, "room"), 16) };
                if (!_nets.TryAdd(key, net)) continue;
                foreach (var s in _servers.Where(s => s.Connected)) Fire(s.Subscribe(net.Topic));
                net.NextHello = Now + 300;
            }
            _nextRoute = 0; Changed?.Invoke();
        }
        void Drop(Link l) { if (l.S != null) { _byIndex.TryRemove(l.S.RxIndex, out _); } l.Best = null; l.Online = false; }

        void Servers()
        {
            foreach (var s in _servers) s.Dispose();
            var list = Opt.Servers.Count > 0 ? Opt.Servers : DefaultServers.Split(' ').ToList();
            var made = new List<Meeting>();
            foreach (var a in list.Take(5))
                try
                {
                    var m = new Meeting(a, VpnHttpNow, () => _nets.Values.Select(n => n.Topic)) { Received = OnRoom };
                    m.Ready = x => { foreach (var n in _nets.Values) { n.NextHello = Math.Min(n.NextHello, Now + 200); n.Ask = true; } Changed?.Invoke(); };
                    made.Add(m);
                }
                catch (Exception e) { Log.Write($"LAN: \"{a}\" is not a meeting server address ({e.Message})"); }
            _servers = made; foreach (var m in made) m.Start();
        }
        int VpnHttpNow() => Opt.Path == "direct" ? 0 : VpnHttp();

        public void Dispose()
        {
            if (_stop) return; _stop = true;
            NetworkChange.NetworkAddressChanged -= NetChanged;
            try { Task.WhenAll(_nets.Values.Select(Bye)).Wait(700); } catch { }
            _tick?.Dispose(); foreach (var s in _servers) s.Dispose();
            CloseGates(); _tun?.Dispose(); _tun = null;
            if (_upnp != null) { var p = int.Parse(_upnp); Task.Run(() => LanTools.Upnp(p, false, "UDP")); }
            if (Opt.Adapter && Sys.IsAdmin) LanTools.Run("netsh.exe", "advfirewall firewall delete rule name=\"V2Link Network\"");
        }

        // ---------- the virtual adapter ----------
        static readonly Guid AdapterId = new Guid("7b1a5f0e-52c4-4d36-9d0c-56324c696e6b");
        public const string AdapterName = "V2Link Network";
        void SetupAdapter()
        {
            try
            {
                if (!Sys.IsAdmin) { AdapterError = "admin"; Changed?.Invoke(); return; }
                var t = new Wintun(AdapterName, AdapterId) { Packet = FromAdapter };
                if (_stop) { t.Dispose(); return; }
                _tun = t; t.Start(); TuneAdapter(); SetAddress();
                LanTools.Run("netsh.exe", "advfirewall firewall delete rule name=\"V2Link Network\"");
                LanTools.Run("netsh.exe", "advfirewall firewall add rule name=\"V2Link Network\" dir=in action=allow remoteip=10.66.0.0/16 localip=10.66.0.0/16 profile=any enable=yes");
                AdapterError = ""; Log.Write($"LAN adapter ready ({Ip})");
            }
            catch (Exception e) { AdapterError = e.Message; Log.Error("Mesh.Adapter", e); }
            Changed?.Invoke();
        }
        void SetAddress() => LanTools.Run("netsh.exe", $"interface ipv4 set address name=\"{AdapterName}\" source=static address={Ip} mask=255.255.0.0");
        void TuneAdapter()
        {
            if (_tun == null) return;
            // Windows sends a game's "who is there?" broadcast out of the adapter with the lowest metric only
            int metric = Opt.Priority ? 1 : 500, mtu = Math.Max(576, Math.Min(1420, Opt.Mtu));
            if (Links.Shape(AdapterName, metric, mtu) != mtu) LanTools.Run("netsh.exe", $"interface ipv4 set interface \"{AdapterName}\" metric={metric} mtu={mtu}");
        }
        public bool HasAdapter => _tun != null;

        string IpFor(int attempt)
        {
            var h = Kdf.Hmac(Encoding.ASCII.GetBytes(Id), BitConverter.GetBytes(attempt));
            return $"10.66.{1 + h[0] % 254}.{1 + h[1] % 254}";
        }

        void FromAdapter(byte[] b, int len)
        {
            if (len < 20 || b[1] >> 4 != 4) return;
            uint to = Be(b, 17); b[0] = Data;
            if (to == 0xFFFFFFFF || to == 0x0A42FFFF || to >> 28 == 14)
            {
                if (b[10] == 2 || Chatter(b, len)) return;
                foreach (var l in _route.Values) if (!Opt.Blocked.Contains(l.Id)) Send(l, b, len + 1);
            }
            else if (_route.TryGetValue(to, out var l) && !Opt.Blocked.Contains(l.Id)) Send(l, b, len + 1);
        }

        /// <summary>Windows' own announcements (printers, media devices, computer names) are not for friends, unless files are shared.</summary>
        bool Chatter(byte[] b, int len)
        {
            if (Opt.Files || b[10] != 17) return false;
            int h = (b[1] & 15) * 4; if (len < h + 8) return true;
            int port = b[1 + h + 2] << 8 | b[1 + h + 3];
            return port == 1900 || port == 5353 || port == 5355 || port == 3702 || port == 137 || port == 138;
        }

        /// <summary>What members may reach on this PC: games and programs yes, Windows' file sharing and remote control only when allowed.</summary>
        internal bool Welcome(Link l, byte[] b, int at, int len)
        {
            if (len < 20 || b[at] >> 4 != 4 || Be(b, at + 12) != l.Ip) return false; // nobody can pretend to be somebody else
            uint to = Be(b, at + 16); if (to != Be(IPAddress.Parse(Ip).GetAddressBytes(), 0) && to != 0xFFFFFFFF && to != 0x0A42FFFF && to >> 28 != 14) return false;
            int h = (b[at] & 15) * 4, proto = b[at + 9]; bool first = (b[at + 6] & 0x1F) == 0 && b[at + 7] == 0;
            if (!first || len < h + 4 || (proto != 6 && proto != 17)) return true;
            int port = b[at + h + 2] << 8 | b[at + h + 3];
            if (proto == 6 && len >= h + 14 && (b[at + h + 13] & 0x12) != 2) return true; // part of a connection this PC allowed or opened
            switch (port)
            {
                case 135: case 5985: case 5986: return false;
                case 137: case 138: case 139: case 445: return Opt.Files;
                case 3389: return Opt.Rdp;
            }
            return port < 10808 || port > 10830; // V2Link's own ports
        }

        // ---------- ports to the internet ----------
        void Gates()
        {
            var nic = Physical(); bool direct = Opt.Path != "vpn";
            int i4 = 0, i6 = 0; string local = null, six = null;
            if (nic != null && direct)
            {
                var ip = nic.GetIPProperties();
                try { i4 = ip.GetIPv4Properties().Index; local = ip.UnicastAddresses.Where(a => a.Address.AddressFamily == AddressFamily.InterNetwork).Select(a => a.Address.ToString()).FirstOrDefault(); } catch { }
                try { i6 = ip.GetIPv6Properties().Index; six = ip.UnicastAddresses.Where(a => a.Address.AddressFamily == AddressFamily.InterNetworkV6 && (a.Address.GetAddressBytes()[0] & 0xE0) == 0x20 && a.AddressPreferredLifetime > 0).Select(a => a.Address.ToString()).FirstOrDefault(); } catch { }
            }
            bool changed = false;
            changed |= Swap(ref _v4, i4 > 0 && local != null, $"4|{i4}|{local}", () => Gate.Straight(false, i4, _portBase, local));
            changed |= Swap(ref _v6, i6 > 0 && six != null, $"6|{i6}|{six}", () => Gate.Straight(true, i6, _portBase, six));
            int socks = Opt.Path == "direct" ? 0 : VpnSocks();
            changed |= Swap(ref _vpn, socks > 0, "v|" + socks, () => Gate.Socks(socks));
            if (changed)
            {
                if (_v4 != null) { _portBase = _portBase > 0 ? _portBase : _v4.LocalPort; if (Opt.Upnp) OpenRouter(_v4); }
                _nextStun = 0; Hello(500);
            }
        }

        bool Swap(ref Gate slot, bool want, string key, Func<Gate> make)
        {
            var g = slot;
            if (g != null && (g.Dead || !want || g.Key != key)) { slot = null; g.Dispose(); Forget(g); g = null; if (!want) return true; }
            if (g != null || !want) return false;
            try { g = make(); g.Key = key; g.Received = OnPacket; g.Mapped = OnMapped; slot = g; g.Start(); return true; }
            catch (Exception e) { if (!(e is SocketException)) Log.Error("Mesh.Gate", e); return false; }
        }
        void Forget(Gate g) { foreach (var n in _nets.Values) foreach (var l in n.Links.Values) foreach (var w in l.Ways.Where(w => w.Value.Gate == g).ToList()) { l.Ways.TryRemove(w.Key, out _); if (l.Best == w.Value) l.Best = null; } }
        void CloseGates() { foreach (var g in new[] { _v4, _v6, _vpn }) if (g != null) { g.Dispose(); Forget(g); } _v4 = _v6 = _vpn = null; }

        /// <summary>The network card with the way to the internet; V2Link's and other VPNs' adapters don't count.</summary>
        internal static NetworkInterface Physical()
        {
            int main = Links.MainIndex(); var bad = new[] { "V2Link", "Wintun", "WireGuard", "TAP-", "Tailscale", "ZeroTier", "OpenVPN", "Radmin", "Hamachi" };
            return NetworkInterface.GetAllNetworkInterfaces()
                .Where(n => n.OperationalStatus == OperationalStatus.Up && n.NetworkInterfaceType != NetworkInterfaceType.Loopback && n.NetworkInterfaceType != NetworkInterfaceType.Tunnel)
                .Where(n => !bad.Any(x => n.Description.IndexOf(x, StringComparison.OrdinalIgnoreCase) >= 0 || n.Name.IndexOf(x, StringComparison.OrdinalIgnoreCase) >= 0))
                .Where(n => n.GetIPProperties().GatewayAddresses.Any(g => g.Address.AddressFamily == AddressFamily.InterNetwork && !g.Address.Equals(IPAddress.Any)))
                .OrderBy(n => { try { return n.GetIPProperties().GetIPv4Properties().Index == main ? 0 : 1; } catch { return 2; } }).FirstOrDefault();
        }

        void OpenRouter(Gate g)
        {
            var port = g.LocalPort;
            LanTools.Upnp(port, true, "UDP").ContinueWith(t => { if (t.Exception == null && !_stop && _v4 == g) { _upnp = port.ToString(); g.RouterPort = port; Hello(200); } });
        }

        void OnMapped(Gate g, bool changed) { if (changed) { Hello(300); Changed?.Invoke(); } }

        List<object> MySpots()
        {
            var res = new List<object>(); var g = _v4;
            if (g != null)
            {
                res.Add(new object[] { "l", g.Local, g.LocalPort });
                if (g.Public != null) { res.Add(new object[] { "d", g.Public.Address.ToString(), g.Public.Port }); if (g.RouterPort > 0 && g.RouterPort != g.Public.Port) res.Add(new object[] { "d", g.Public.Address.ToString(), g.RouterPort }); }
            }
            g = _v6; if (g != null) res.Add(new object[] { "6", g.Local, g.LocalPort });
            g = _vpn; if (g?.Public != null) res.Add(new object[] { "v", g.Public.Address.ToString(), g.Public.Port });
            return res;
        }

        // ---------- finding each other ----------
        void Hello(int delay) { foreach (var n in _nets.Values) n.NextHello = Math.Min(n.NextHello, Now + delay); foreach (var n in _nets.Values) foreach (var l in n.Links.Values) l.NextInfo = Math.Min(l.NextInfo, Now + delay); }

        Dictionary<string, object> About(Net n) => new Dictionary<string, object>
        {
            ["v"] = 1, ["id"] = Id, ["n"] = Opt.Nick, ["ip"] = Ip, ["c"] = MySpots(), ["ver"] = Version, ["g"] = Opt.Presence ? Game : "",
            ["r"] = n.Links.Values.Where(l => l.Best != null && l.Best.Relay == null).ToDictionary(l => l.Id, l => (object)(int)Math.Round(l.Best.Rtt)), ["rl"] = Opt.Relay,
        };
        static readonly string Version = System.Reflection.Assembly.GetExecutingAssembly().GetName().Version.ToString(3);

        void SendHello(Net n)
        {
            var j = About(n); j["s"] = Convert.ToBase64String(_me.Public); j["e"] = Convert.ToBase64String(n.Once.Public); if (n.Ask) j["q"] = 1; n.Ask = false; n.LastHello = Now;
            var note = n.Signal.Seal(Encoding.UTF8.GetBytes(Json.Stringify(j)));
            foreach (var s in _servers) if (s.Connected) Fire(s.Publish(n.Topic, note));
        }

        Task Bye(Net n)
        {
            var j = new Dictionary<string, object> { ["v"] = 1, ["id"] = Id, ["e"] = Convert.ToBase64String(n.Once.Public), ["s"] = Convert.ToBase64String(_me.Public), ["bye"] = 1 };
            foreach (var l in n.Links.Values) if (l.Best != null) Write(l, new Dictionary<string, object> { ["k"] = "bye" });
            var note = n.Signal.Seal(Encoding.UTF8.GetBytes(Json.Stringify(j)));
            return Task.WhenAll(_servers.Where(s => s.Connected).Select(s => s.Publish(n.Topic, note)));
        }

        void OnRoom(string topic, byte[] note)
        {
            var n = _nets.Values.FirstOrDefault(x => x.Topic == topic); if (n == null) return;
            var plain = n.Signal.Open(note); if (plain == null) return;
            var j = Json.Obj(Encoding.UTF8.GetString(plain)); var id = j.Str("id"); if (id == null || id == Id || j.Int("v") != 1) return;
            byte[] st, once; try { st = Convert.FromBase64String(j.Str("s")); once = Convert.FromBase64String(j.Str("e")); } catch { return; }
            if (st.Length != 64 || once.Length != 64 || KeyPair.IdOf(st) != id) return;
            if (n.Links.Count > 200 && !n.Links.ContainsKey(id)) return;
            var l = n.Links.GetOrAdd(id, _ => new Link { Net = n, Id = id });
            lock (l)
            {
                if (l.Once == null || !l.Once.SequenceEqual(once))
                {
                    if (j.Bool("bye") || j.Int("bye") == 1) return; // an old goodbye
                    var s = new Session(n.Secret, Id, id, _me, n.Once, st, once);
                    if (l.S != null) _byIndex.TryRemove(l.S.RxIndex, out _);
                    l.Once = once; l.Ways.Clear(); l.Best = null; l.Reach = new Dictionary<string, int>(); l.S = s; _byIndex[s.RxIndex] = l;
                    if (j.Int("q") != 1) n.Ask = false; n.NextHello = Math.Min(n.NextHello, Now + 100 + Rnd.Int(300)); // they may not know us yet
                }
                else if (j.Int("bye") == 1) { l.Best = null; l.Ways.Clear(); l.LastRx = -1000000; l.Spots = new List<Candidate>(); return; }
                l.LastNote = Now; Learn(l, j);
            }
            if (j.Int("q") == 1 && Now - n.LastHello > 1500) n.NextHello = Math.Min(n.NextHello, Now + 100 + Rnd.Int(400));
        }

        /// <summary>What a member says about themselves (in a note, or over an open path).</summary>
        void Learn(Link l, Dictionary<string, object> j)
        {
            l.Nick = Cut(j.Str("n", ""), 32); l.Version = Cut(j.Str("ver", ""), 16); l.Game = Cut(j.Str("g", ""), 80);
            if (IPAddress.TryParse(j.Str("ip", ""), out var ip) && ip.AddressFamily == AddressFamily.InterNetwork && Be(ip.GetAddressBytes(), 0) >> 16 == 0x0A42) l.Ip = Be(ip.GetAddressBytes(), 0);
            var reach = new Dictionary<string, int>(); if (j.Int("rl", 1) == 1 || j.Bool("rl")) foreach (var kv in j.Dict("r") ?? new Dictionary<string, object>()) try { reach[kv.Key] = Convert.ToInt32(kv.Value); } catch { }
            l.Reach = reach;
            var spots = new List<Candidate>();
            foreach (var c in j.List("c").OfType<object[]>().Take(8)) if (c.Length == 3 && IPAddress.TryParse(Convert.ToString(c[1]), out var a) && !IPAddress.IsLoopback(a) && int.TryParse(Convert.ToString(c[2]), out var p) && p > 0 && p < 65536) spots.Add(new Candidate { Kind = Convert.ToString(c[0]), At = new IPEndPoint(a, p) });
            if (string.Join(" ", spots.Select(s => s.At)) != string.Join(" ", l.Spots.Select(s => s.At))) { l.Spots = spots; l.BurstUntil = Now + 12000; }
            // two members with the same address: the one with the higher id moves
            if (l.Ip == Be(IPAddress.Parse(Ip).GetAddressBytes(), 0) && string.CompareOrdinal(Id, l.Id) > 0)
            {
                var used = new HashSet<string>(_nets.Values.SelectMany(n => n.Links.Values).Select(x => Text(x.Ip))) { Ip };
                for (int i = 1; i < 200; i++) { var t = IpFor(i); if (!used.Contains(t)) { Ip = t; break; } }
                _saveIp?.Invoke(Ip); Log.Write("LAN: address changed to " + Ip + " (another member has the old one)"); Hello(100); if (_tun != null) Task.Run(() => SetAddress());
            }
            _nextRoute = 0;
        }

        // ---------- the clockwork ----------
        void Tick()
        {
            long t = Now;
            if (t >= _nextGates) { _nextGates = t + 5000; Gates(); }
            if (t >= _nextStun)
            {
                // keeps the router's door open, and notices when the address changes
                var i = _stunTurn++; _nextStun = t + (i % 12 < 4 ? 1200 : 18000);
                foreach (var g in new[] { _v4, _vpn }) if (g != null) Fire(g.AskWhere(Stun[i % Stun.Length]));
            }
            foreach (var n in _nets.Values)
            {
                if (t >= n.NextHello && _servers.Any(s => s.Connected))
                {
                    if (t - n.LastHello < 900) n.NextHello = n.LastHello + 900;
                    else { n.NextHello = t + (n.Links.Values.Any(l => l.Online) ? 180000 : 45000); SendHello(n); }
                }
                foreach (var l in n.Links.Values) try { Care(n, l, t); } catch (Exception e) { Log.Error("Mesh.Care", e); }
            }
            if (t >= _nextRoute)
            {
                _nextRoute = t + 1000; var r = new Dictionary<uint, Link>();
                foreach (var l in _nets.Values.SelectMany(n => n.Links.Values).Where(l => l.Online && l.Ip != 0).OrderBy(l => l.Best?.Score ?? 1e9)) if (!r.ContainsKey(l.Ip) && !r.Values.Any(x => x.Id == l.Id)) r[l.Ip] = l;
                _route = r;
            }
        }

        void Care(Net n, Link l, long t)
        {
            if (l.S == null) return;
            bool burst = t < l.BurstUntil;
            // every port of ours × every address of theirs
            foreach (var c in l.Spots)
                foreach (var g in new[] { _v4, _v6, _vpn })
                {
                    if (g == null || (c.At.AddressFamily == AddressFamily.InterNetworkV6) != g.Six || (g.Vpn && (c.Kind == "l" || c.Kind == "6"))) continue;
                    if (c.Kind == "l" && !g.Vpn && !SameHome(c.At.Address, g.Local) && _v4?.Public != null && !l.Spots.Any(x => x.Kind == "d" && x.At.Address.Equals(_v4.Public.Address))) continue; // a home address of another home
                    WayOf(l, g, c.At, null);
                }
            // nobody gets through directly: a member who reaches both sides passes it on
            if (!l.Ways.Values.Any(w => w.Relay == null && w.Alive))
                foreach (var r in n.Links.Values) if (r != l && r.Best != null && r.Best.Relay == null && r.Reach.ContainsKey(l.Id) && !Opt.Blocked.Contains(r.Id)) WayOf(l, null, null, r);

            var best = l.Best;
            foreach (var kv in l.Ways)
            {
                var w = kv.Value;
                if (w.Relay != null && (w.Relay.Best == null || w.Relay.Best.Relay != null)) { if (!w.Alive) { l.Ways.TryRemove(kv.Key, out _); continue; } }
                if (t - w.LastRx > 60000 && w.Relay == null && !l.Spots.Any(s => s.At.Equals(w.At))) { l.Ways.TryRemove(kv.Key, out _); continue; }
                if (t < w.NextPing) continue;
                w.NextPing = t + (w == best ? (_fast ? 1000 : t - w.LastRx > 3000 ? 700 : 2000) : w.Alive ? 5000 : burst ? 400 : best == null ? 5000 : 30000);
                SendPing(l, w);
                if (t >= w.NextLoss) { w.NextLoss = t + 2000; int lost = w.Alive ? w.Loss() : 0; w.Lossy = lost >= (w.Lossy ? 2 : 5); }
            }

            // the best path: lowest ping, and it only changes when another one is clearly better
            Way pick = null; foreach (var w in l.Ways.Values) if (w.Alive && (pick == null || w.Score < pick.Score)) pick = w;
            if (best != null && best.Alive && pick != null && pick != best && pick.Score > best.Score * 0.85 - 3) pick = best;
            if (pick == null && best != null && t - best.LastRx < 25000 && l.Ways.Values.Contains(best)) pick = best; // it may only be stuck for a moment
            if (pick != best) { l.Best = pick; _nextRoute = 0; if (pick != null) Log.Write($"LAN: {l.Nick} connected ({pick.Kind}, {pick.Rtt:0} ms)"); l.NextInfo = 0; }
            bool on = pick != null || t - l.LastRx < 9000;
            if (on != l.Online) { l.Online = on; l.OnlineSince = t; _nextRoute = 0; Changed?.Invoke(); if (!on) { l.BurstUntil = t + 12000; n.Ask = true; n.NextHello = Math.Min(n.NextHello, t + 1000); } }

            if (l.Best != null && t >= l.NextInfo) { l.NextInfo = t + 15000; var j = About(n); j["k"] = "i"; Write(l, j); }
            foreach (var kv in l.Out)
            {
                var m = kv.Value; if (t < m.Next) continue;
                if (++m.Tries > 14) { l.Out.TryRemove(kv.Key, out _); continue; }
                m.Next = t + Math.Max(400, (long)((l.Best?.Rtt ?? 300) * 2.5)) + m.Tries * 60; Post(l, kv.Key, m);
            }
        }
        static bool SameHome(IPAddress a, string local) { var x = a.GetAddressBytes(); var y = IPAddress.Parse(local).GetAddressBytes(); return x.Length == 4 && y.Length == 4 && x[0] == y[0] && x[1] == y[1] && (x[0] != 192 || x[2] == y[2]); }

        Way WayOf(Link l, Gate g, IPEndPoint at, Link relay)
        {
            var key = relay != null ? "r|" + relay.Id : g.Key + "|" + at;
            if (l.Ways.TryGetValue(key, out var w)) return w;
            string kind = relay != null ? "relay" : g.Vpn || l.Spots.Any(s => s.Kind == "v" && s.At.Address.Equals(at.Address)) ? "vpn" : Private(at.Address) ? "lan" : "direct";
            return l.Ways.GetOrAdd(key, new Way { Gate = g, At = at, Relay = relay, Kind = kind });
        }
        static bool Private(IPAddress a) { var b = a.GetAddressBytes(); return b.Length == 4 && (b[0] == 10 || b[0] == 127 || (b[0] == 172 && b[1] >= 16 && b[1] < 32) || (b[0] == 192 && b[1] == 168) || (b[0] == 169 && b[1] == 254)); }

        // ---------- packets ----------
        void SendPing(Link l, Way w)
        {
            var b = Buf.Take(); try { b[0] = Ping; Buffer.BlockCopy(BitConverter.GetBytes(w.Sent()), 0, b, 1, 4); SendOn(l, w, b, 5); } finally { Buf.Give(b); }
        }

        bool Send(Link l, byte[] plain, int len)
        {
            var w = l.Best; if (w == null) return false;
            Interlocked.Add(ref l.Tx, len); SendOn(l, w, plain, len); return true;
        }

        void SendOn(Link l, Way w, byte[] plain, int len)
        {
            var s = l.S; if (s == null) return;
            var p = Buf.Take();
            try
            {
                int n = s.Seal(plain, len, p, Room);
                if (w.Relay == null)
                {
                    if (TestDeny != null && TestDeny(l.Id)) return;
                    w.Gate.Send(w.At, p, Room, n);
                    if (w.Lossy && plain[0] == Data && len < 700) Again(w, p, n);
                    return;
                }
                var r = w.Relay; var rb = r.Best; if (rb == null || rb.Relay != null) return;
                var o = Buf.Take(); try { o[0] = PassOn; IdBytes(l.Id, o, 1); Buffer.BlockCopy(p, Room, o, 9, n); SendOn(r, rb, o, n + 9); } finally { Buf.Give(o); }
            }
            finally { Buf.Give(p); }
        }

        // A path that loses packets (common through VPN servers): game packets are small, so a second copy follows a moment
        // later. The receiver throws away whichever comes second. 15 % loss becomes about 2 %.
        readonly ConcurrentQueue<(long at, Way w, byte[] b, int n)> _again = new ConcurrentQueue<(long, Way, byte[], int)>(); Thread _echo; readonly AutoResetEvent _echoes = new AutoResetEvent(false);
        void Again(Way w, byte[] p, int n)
        {
            if (_again.Count > 400) return;
            var c = Buf.Take(); Buffer.BlockCopy(p, Room, c, Room, n); _again.Enqueue((Now + 18, w, c, n)); _echoes.Set();
            if (_echo != null) return;
            lock (_echoes) { if (_echo != null) return; _echo = new Thread(Echo) { IsBackground = true, Name = "mesh-echo", Priority = ThreadPriority.AboveNormal }; _echo.Start(); }
        }
        void Echo()
        {
            while (!_stop)
            {
                if (!_again.TryDequeue(out var x)) { _echoes.WaitOne(500); continue; }
                long d = x.at - Now; if (d > 0) Thread.Sleep((int)d);
                x.w.Gate.Send(x.w.At, x.b, Room, x.n); Buf.Give(x.b);
            }
        }

        void OnPacket(Gate g, IPEndPoint from, byte[] b, int at, int len) => OnPacket(g, from, null, b, at, len);

        void OnPacket(Gate g, IPEndPoint from, Link via, byte[] b, int at, int len)
        {
            if (_stop || len < Session.Overhead + 1 || !_byIndex.TryGetValue(Session.IndexOf(b, at), out var l)) return;
            if (via == null && TestDeny != null && TestDeny(l.Id)) return;
            var s = l.S; var d = Buf.Take();
            try
            {
                int n = s.Open(b, at, len, d); if (n < 1) return;
                var w = WayOf(l, g, from, via); w.LastRx = l.LastRx = Now;
                switch (d[0])
                {
                    case Data:
                        Interlocked.Add(ref l.Rx, n);
                        if (Opt.Blocked.Contains(l.Id) || !Welcome(l, d, 1, n - 1)) return;
                        _tun?.Write(d, 1, n - 1); Delivered?.Invoke(l, d, n); break;
                    case Ping: d[0] = Pong; SendOn(l, w, d, 5); if (!w.Alive && w.NextPing > Now + 500) w.NextPing = 0; break;
                    case Pong: if (n >= 5) { bool fresh = w.Rtt < 0; w.Got(BitConverter.ToUInt32(d, 1)); if (fresh && l.Best == null) { l.Best = w; } } break;
                    case Note: OnPart(l, d, n); break;
                    case Ack:
                        if (n >= 6 && l.Out.TryGetValue(BitConverter.ToUInt32(d, 1), out var m) && d[5] < m.Ok.Length) { m.Ok[d[5]] = true; if (m.Ok.All(x => x)) l.Out.TryRemove(BitConverter.ToUInt32(d, 1), out _); }
                        break;
                    case PassOn: // please pass this on to …
                        if (!Opt.Relay || via != null || n < 10 || Opt.Blocked.Contains(l.Id)) return;
                        if (l.Net.Links.TryGetValue(IdText(d, 1), out var to) && to.Best != null && to.Best.Relay == null) { d[0] = Passed; IdBytes(l.Id, d, 1); SendOn(to, to.Best, d, n); }
                        break;
                    case Passed: // passed on by l; the packet inside is from …
                        if (via == null && n > 10 && l.Net.Links.TryGetValue(IdText(d, 1), out var src) && src != l) OnPacket(null, null, l, d, 9, n - 9);
                        break;
                }
            }
            finally { Buf.Give(d); }
        }

        // ---------- messages between members (each part is confirmed, or sent again) ----------
        internal void Write(Link l, Dictionary<string, object> j)
        {
            var t = Encoding.UTF8.GetBytes(Json.Stringify(j)); const int size = 1000; int parts = Math.Max(1, (t.Length + size - 1) / size); if (parts > 60) return;
            var m = new Letter { Parts = new byte[parts][], Ok = new bool[parts] }; uint id = BitConverter.ToUInt32(Rnd.Bytes(4), 0);
            for (int i = 0; i < parts; i++)
            {
                int n = Math.Min(size, t.Length - i * size); var p = new byte[7 + n]; p[0] = Note; Buffer.BlockCopy(BitConverter.GetBytes(id), 0, p, 1, 4); p[5] = (byte)i; p[6] = (byte)parts; Buffer.BlockCopy(t, i * size, p, 7, n); m.Parts[i] = p;
            }
            m.Next = Now + Math.Max(400, (long)((l.Best?.Rtt ?? 300) * 2.5)); l.Out[id] = m; Post(l, id, m);
        }
        void Post(Link l, uint id, Letter m) { var w = l.Best; if (w == null) return; for (int i = 0; i < m.Parts.Length; i++) if (!m.Ok[i]) SendOn(l, w, m.Parts[i], m.Parts[i].Length); }

        void OnPart(Link l, byte[] d, int n)
        {
            if (n < 7) return; uint id = BitConverter.ToUInt32(d, 1); int i = d[5], parts = d[6]; if (parts == 0 || i >= parts || parts > 60) return;
            var a = new byte[6]; a[0] = Ack; Buffer.BlockCopy(d, 1, a, 1, 5); var w = l.Best; if (w != null) SendOn(l, w, a, 6);
            byte[] all;
            lock (l.In)
            {
                if (l.Done.Contains(id)) return;
                if (!l.In.TryGetValue(id, out var got)) { if (l.In.Count > 20) l.In.Clear(); l.In[id] = got = new byte[parts][]; }
                if (got.Length != parts) return;
                got[i] = new byte[n - 7]; Buffer.BlockCopy(d, 7, got[i], 0, n - 7);
                if (got.Any(x => x == null)) return;
                l.In.Remove(id); l.Done.Enqueue(id); while (l.Done.Count > 100) l.Done.Dequeue();
                all = got.SelectMany(x => x).ToArray();
            }
            var j = Json.Obj(Encoding.UTF8.GetString(all)); if (j == null) return;
            switch (j.Str("k"))
            {
                case "i": lock (l) Learn(l, j); break;
                case "bye": l.Best = null; l.Ways.Clear(); l.Spots = new List<Candidate>(); l.LastRx = -1000000; break;
                default: if (!Opt.Blocked.Contains(l.Id)) Message?.Invoke(l, j); break;
            }
        }

        /// <summary>To everybody in a network, or to one member.</summary>
        public int Tell(string net, string to, Dictionary<string, object> j)
        {
            int n = 0; if (!_nets.TryGetValue(net, out var x)) return 0;
            foreach (var l in x.Links.Values) if (l.Online && (to == null || l.Id == to) && !Opt.Blocked.Contains(l.Id)) { Write(l, j); n++; }
            return n;
        }
        public Link Find(string net, string id) => _nets.TryGetValue(net, out var x) && x.Links.TryGetValue(id, out var l) ? l : null;
        public void Fast(bool on) => _fast = on;
        public void Say() => Hello(0);

        // ---------- what the page shows ----------
        public Dictionary<string, object> State()
        {
            var g = _v4; var v = _vpn;
            return new Dictionary<string, object>
            {
                ["id"] = Id, ["ip"] = Ip, ["nick"] = Opt.Nick, ["adapter"] = _tun != null, ["adapterError"] = AdapterError, ["port"] = g?.LocalPort ?? 0, ["upnp"] = _upnp != null,
                ["nat"] = g == null ? "off" : g.Kind, ["vpn"] = v?.Public != null, ["six"] = _v6 != null,
                ["servers"] = _servers.Select(s => (object)new Dictionary<string, object> { ["host"] = s.Host, ["on"] = s.Connected, ["via"] = s.Via, ["error"] = s.Error }).ToArray(),
                ["nets"] = _nets.Values.Select(n => (object)new Dictionary<string, object>
                {
                    ["id"] = n.Key, ["name"] = n.Name,
                    ["members"] = n.Links.Values.Where(l => l.Nick.Length > 0 && (l.Online || Now - Math.Max(l.LastRx, l.LastNote) < 3600000)).OrderByDescending(l => l.Online).ThenBy(l => l.Nick, StringComparer.CurrentCultureIgnoreCase).Select(l => { var w = l.Best; return (object)new Dictionary<string, object>
                    {
                        ["id"] = l.Id, ["nick"] = l.Nick, ["ip"] = Text(l.Ip), ["online"] = l.Online, ["ping"] = w == null || w.Rtt < 0 ? -1 : (int)Math.Round(w.Rtt), ["jitter"] = w == null ? 0 : (int)Math.Round(w.Jitter), ["loss"] = w?.Loss() ?? 0, ["twice"] = w?.Lossy ?? false,
                        ["path"] = w?.Kind ?? "", ["via"] = w?.Relay?.Nick, ["rx"] = Interlocked.Read(ref l.Rx), ["tx"] = Interlocked.Read(ref l.Tx), ["game"] = l.Game, ["ver"] = l.Version, ["blocked"] = Opt.Blocked.Contains(l.Id),
                        ["seconds"] = l.Online ? (Now - l.OnlineSince) / 1000 : 0, ["trying"] = !l.Online && Now - l.LastNote < 60000 && l.Spots.Count > 0,
                    }; }).ToArray(),
                }).ToArray(),
            };
        }

        // ---------- small helpers ----------
        internal static uint Be(byte[] b, int i) => (uint)(b[i] << 24 | b[i + 1] << 16 | b[i + 2] << 8 | b[i + 3]);
        internal static string Text(uint ip) => $"{ip >> 24}.{ip >> 16 & 255}.{ip >> 8 & 255}.{ip & 255}";
        static string Hex(byte[] b, int n) => BitConverter.ToString(b, 0, n).Replace("-", "").ToLowerInvariant();
        static string IdText(byte[] b, int at) => BitConverter.ToString(b, at, 8).Replace("-", "").ToLowerInvariant();
        static void IdBytes(string id, byte[] b, int at) { for (int i = 0; i < 8; i++) b[at + i] = Convert.ToByte(id.Substring(i * 2, 2), 16); }
        static string Cut(string s, int n) { s = new string((s ?? "").Where(c => !char.IsControl(c)).ToArray()).Trim(); return s.Length > n ? s.Substring(0, n) : s; }
        static void Fire(Task t) => t.ContinueWith(x => x.Exception, TaskContinuationOptions.OnlyOnFaulted);
    }

    /// <summary>Reused packet buffers.</summary>
    static class Buf
    {
        static readonly ConcurrentBag<byte[]> Free = new ConcurrentBag<byte[]>();
        public static byte[] Take() => Free.TryTake(out var b) ? b : new byte[4096];
        public static void Give(byte[] b) { if (Free.Count < 64) Free.Add(b); }
    }

    /// <summary>One UDP port to the outside: straight through the network card, or through the VPN server (SOCKS).</summary>
    sealed class Gate : IDisposable
    {
        public bool Vpn, Six, Dead; public string Key, Local; public int LocalPort, RouterPort; public IPEndPoint Public;
        public Action<Gate, IPEndPoint, byte[], int, int> Received; public Action<Gate, bool> Mapped;
        Socket _udp; TcpClient _control; IPEndPoint _relay; volatile bool _stop;
        readonly ConcurrentDictionary<string, IPEndPoint> _asked = new ConcurrentDictionary<string, IPEndPoint>(); readonly ConcurrentDictionary<string, int> _ports = new ConcurrentDictionary<string, int>();
        static readonly ConcurrentDictionary<string, IPAddress> Names = new ConcurrentDictionary<string, IPAddress>();

        /// <summary>open: the router keeps one door for everybody · strict: a new one for each address (hard to reach directly).</summary>
        public string Kind => Public == null ? "unknown" : Public.Address.ToString() == Local ? "public" : _ports.Values.Distinct().Count() > 1 ? "strict" : "open";

        public static Gate Straight(bool six, int nic, int port, string local)
        {
            var s = new Socket(six ? AddressFamily.InterNetworkV6 : AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp);
            // this network card, whatever the routing table says: V2Link's own VPN must not carry it a second time
            if (six) { s.DualMode = false; s.SetSocketOption(SocketOptionLevel.IPv6, (SocketOptionName)31, nic); } else s.SetSocketOption(SocketOptionLevel.IP, (SocketOptionName)31, IPAddress.HostToNetworkOrder(nic));
            Tune(s); var any = six ? IPAddress.IPv6Any : IPAddress.Any;
            try { s.Bind(new IPEndPoint(any, port)); } catch (SocketException) when (port > 0) { s.Bind(new IPEndPoint(any, 0)); }
            return new Gate { _udp = s, Six = six, Local = local, LocalPort = ((IPEndPoint)s.LocalEndPoint).Port };
        }

        public static Gate Socks(int port)
        {
            var c = new TcpClient { SendTimeout = 3000, ReceiveTimeout = 5000 };
            try
            {
                c.Connect(IPAddress.Loopback, port); var st = c.GetStream(); var b = new byte[300];
                st.Write(new byte[] { 5, 1, 0 }, 0, 3); if (Full(st, b, 2) < 2 || b[1] != 0) throw new SocketException(10061);
                st.Write(new byte[] { 5, 3, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10); if (Full(st, b, 10) < 10 || b[1] != 0) throw new SocketException(10061);
                var s = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp); Tune(s); s.Bind(new IPEndPoint(IPAddress.Loopback, 0));
                return new Gate { _udp = s, _control = c, Vpn = true, Local = "127.0.0.1", _relay = new IPEndPoint(IPAddress.Loopback, b[8] << 8 | b[9]) };
            }
            catch { c.Close(); throw; }
        }
        static int Full(Stream s, byte[] b, int n) { int i = 0; while (i < n) { int r = s.Read(b, i, n - i); if (r == 0) break; i += r; } return i; }
        static void Tune(Socket s) { s.ReceiveBufferSize = s.SendBufferSize = 1 << 20; try { s.IOControl(-1744830452, new byte[4], null); } catch { } } // an "unreachable" answer must not close the port

        public void Start()
        {
            new Thread(Read) { IsBackground = true, Name = Vpn ? "mesh-vpn" : Six ? "mesh-v6" : "mesh-v4", Priority = ThreadPriority.AboveNormal }.Start();
            if (_control != null) new Thread(() => { try { var b = new byte[1]; _control.ReceiveTimeout = 0; _control.GetStream().Read(b, 0, 1); } catch { } Dead = true; }) { IsBackground = true }.Start(); // Xray closed it: the VPN was turned off
        }

        void Read()
        {
            var b = new byte[4096]; EndPoint any = new IPEndPoint(Six ? IPAddress.IPv6Any : IPAddress.Any, 0);
            while (!_stop)
            {
                int n; var ep = any;
                try { n = _udp.ReceiveFrom(b, ref ep); } catch (SocketException) { if (_stop) return; continue; } catch (ObjectDisposedException) { return; }
                try
                {
                    var from = (IPEndPoint)ep; int at = 0;
                    if (Vpn)
                    {
                        if (n < 10 || b[2] != 0) continue;
                        if (b[3] == 1) { from = new IPEndPoint(new IPAddress(new[] { b[4], b[5], b[6], b[7] }), b[8] << 8 | b[9]); at = 10; }
                        else if (b[3] == 4 && n > 22) { var a = new byte[16]; Buffer.BlockCopy(b, 4, a, 0, 16); var ip = new IPAddress(a); from = new IPEndPoint(ip.IsIPv4MappedToIPv6 ? ip.MapToIPv4() : ip, b[20] << 8 | b[21]); at = 22; }
                        else continue;
                        n -= at;
                    }
                    if (n >= 20 && b[at + 4] == 0x21 && b[at + 5] == 0x12 && b[at + 6] == 0xA4 && b[at + 7] == 0x42 && _asked.TryRemove(BitConverter.ToString(b, at + 8, 12), out var who)) { Where(b, at, n, who); continue; }
                    Received?.Invoke(this, from, b, at, n);
                }
                catch (Exception e) { Log.Error("Gate.Read", e); }
            }
        }

        /// <summary>b needs 10 free bytes in front of "at".</summary>
        public void Send(IPEndPoint to, byte[] b, int at, int len)
        {
            if (_stop) return;
            try
            {
                if (!Vpn) { _udp.SendTo(b, at, len, SocketFlags.None, to); return; }
                if (to.AddressFamily != AddressFamily.InterNetwork) return;
                int h = at - 10; var a = to.Address.GetAddressBytes(); b[h] = b[h + 1] = b[h + 2] = 0; b[h + 3] = 1; b[h + 4] = a[0]; b[h + 5] = a[1]; b[h + 6] = a[2]; b[h + 7] = a[3]; b[h + 8] = (byte)(to.Port >> 8); b[h + 9] = (byte)to.Port;
                _udp.SendTo(b, h, len + 10, SocketFlags.None, _relay);
            }
            catch (SocketException) { } catch (ObjectDisposedException) { }
        }

        /// <summary>Asks a STUN server which address and port the internet sees for this port.</summary>
        public async Task AskWhere(string server)
        {
            var p = server.Split(':');
            if (!Names.TryGetValue(p[0], out var ip))
            {
                var t = Dns.GetHostAddressesAsync(p[0]); if (await Task.WhenAny(t, Task.Delay(4000)) != t) return;
                ip = (await t).FirstOrDefault(x => x.AddressFamily == AddressFamily.InterNetwork); if (ip == null) return; Names[p[0]] = ip;
            }
            var id = Rnd.Bytes(12); var b = new byte[30]; b[11] = 1; b[14] = 0x21; b[15] = 0x12; b[16] = 0xA4; b[17] = 0x42; Buffer.BlockCopy(id, 0, b, 18, 12);
            if (_asked.Count > 30) _asked.Clear();
            var ep = new IPEndPoint(ip, int.Parse(p[1])); _asked[BitConverter.ToString(id)] = ep; Send(ep, b, 10, 20);
        }

        void Where(byte[] b, int at, int n, IPEndPoint who)
        {
            for (int i = at + 20; i + 4 <= at + n;)
            {
                int type = b[i] << 8 | b[i + 1], len = b[i + 2] << 8 | b[i + 3];
                if ((type == 0x20 || type == 1) && len >= 8 && b[i + 5] == 1)
                {
                    int port = b[i + 6] << 8 | b[i + 7]; var a = new[] { b[i + 8], b[i + 9], b[i + 10], b[i + 11] };
                    if (type == 0x20) { port ^= 0x2112; a[0] ^= 0x21; a[1] ^= 0x12; a[2] ^= 0xA4; a[3] ^= 0x42; }
                    _ports[who.ToString()] = port; var ep = new IPEndPoint(new IPAddress(a), port); bool changed = Public == null || !Public.Address.Equals(ep.Address) || (Public.Port != port && Kind != "strict");
                    if (changed) Public = ep;
                    Mapped?.Invoke(this, changed); return;
                }
                i += 4 + len + (4 - len % 4) % 4;
            }
        }

        public void Dispose() { _stop = Dead = true; try { _udp.Close(); } catch { } try { _control?.Close(); } catch { } }
    }
}
