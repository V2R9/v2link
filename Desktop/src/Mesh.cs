using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>The LAN page's side of the engine: who this PC is, settings, chat, files and what friends are playing.</summary>
    static class Mesh
    {
        static MeshEngine _e; static readonly object L = new object();
        static string IdFile => Path.Combine(Paths.DataDir, "lan-id.json");
        static string ChatFile => Path.Combine(Paths.DataDir, "lan-chat.json");
        static Dictionary<string, List<Dictionary<string, object>>> _chat;
        static string _game = ""; static int _socks, _http; static System.Threading.Timer _soon;
        public static bool Running => _e != null;
        internal static bool LocalTest; // tests: files over loopback, no adapter

        /// <summary>mesh (something changed) · meshChat · meshFile</summary>
        public static event Action<string, object> Event;

        // ---------- on, off, settings ----------
        public static Dictionary<string, object> Set(Dictionary<string, object> c)
        {
            lock (L)
            {
                _socks = c.Int("vpnSocks"); _http = c.Int("vpnHttp");
                var nets = c.List("nets").OfType<Dictionary<string, object>>().Where(n => n.Bool("on", true) && !string.IsNullOrWhiteSpace(n.Str("name"))).Select(n => (n.Str("id"), n.Str("name"), n.Str("pass", ""))).ToList();
                if (!c.Bool("on") || nets.Count == 0) { Stop(); return State(); }
                var o = new MeshEngine.Options
                {
                    Nick = Name(c.Str("nick")), Port = c.Int("port"), Mtu = c.Int("mtu", 1300), Path = c.Str("path", "auto"), Relay = c.Bool("relay", true), Upnp = c.Bool("upnp", true), Files = c.Bool("files"), Rdp = c.Bool("rdp"),
                    Priority = c.Bool("priority", true), Presence = c.Bool("presence", true), Servers = c.Strings("servers"), Blocked = new HashSet<string>(c.Strings("blocked")), Adapter = !LocalTest,
                };
                if (_e == null)
                {
                    var (key, ip) = Identity();
                    var e = new MeshEngine(key, ip, o, x => SaveIdentity(key, x)) { Game = _game, VpnSocks = () => Core.I.Running ? _socks : 0, VpnHttp = () => Core.I.Running ? _http : 0 };
                    e.Changed += Soon; e.Message += OnMessage; _e = e; e.SetNets(nets); e.Start(); Log.Write($"LAN on ({nets.Count} networks)");
                }
                else { _e.Apply(o); _e.SetNets(nets); }
                return State();
            }
        }
        public static void Stop() { lock (L) { if (_e == null) return; _e.Dispose(); _e = null; foreach (var f in Files.Values.ToList()) f.Close(); Log.Write("LAN off"); } }
        public static Dictionary<string, object> State() { var s = _e?.State() ?? new Dictionary<string, object> { ["nets"] = new object[0] }; s["on"] = _e != null; s["admin"] = Sys.IsAdmin; return s; }
        public static void View(bool on) => _e?.Fast(on);
        static void Soon() { if (_soon == null) _soon = new System.Threading.Timer(_ => Event?.Invoke("mesh", null)); _soon.Change(250, -1); }
        static string Name(string n) { n = (n ?? "").Trim(); return n.Length == 0 ? Environment.UserName : n.Length > 24 ? n.Substring(0, 24) : n; }

        /// <summary>The permanent key stays on this PC, locked to this Windows account.</summary>
        static (KeyPair, string) Identity()
        {
            try
            {
                if (File.Exists(IdFile)) { var j = Json.Obj(File.ReadAllText(IdFile)); return (KeyPair.Import(ProtectedData.Unprotect(Convert.FromBase64String(j.Str("key")), null, DataProtectionScope.CurrentUser)), j.Str("ip")); }
            }
            catch (Exception e) { Log.Error("Mesh.Identity", e); }
            var k = KeyPair.New(); SaveIdentity(k, null); return (k, null);
        }
        static void SaveIdentity(KeyPair k, string ip) => Sys.WriteAtomic(IdFile, Json.Stringify(new Dictionary<string, object> { ["key"] = Convert.ToBase64String(ProtectedData.Protect(k.Export(), null, DataProtectionScope.CurrentUser)), ["ip"] = ip }));

        /// <summary>Friends see what you are playing (can be turned off).</summary>
        public static void Playing(string name) { _game = name ?? ""; var e = _e; if (e != null) { e.Game = _game; e.Say(); } }

        // ---------- chat ----------
        static Dictionary<string, List<Dictionary<string, object>>> Chats()
        {
            if (_chat != null) return _chat;
            _chat = new Dictionary<string, List<Dictionary<string, object>>>();
            try { if (File.Exists(ChatFile)) foreach (var kv in Json.Obj(File.ReadAllText(ChatFile))) _chat[kv.Key] = (kv.Value as object[] ?? new object[0]).OfType<Dictionary<string, object>>().ToList(); } catch { }
            return _chat;
        }
        static void Keep(string net, Dictionary<string, object> m)
        {
            lock (IdLock) { var c = Chats(); if (!c.TryGetValue(net, out var l)) c[net] = l = new List<Dictionary<string, object>>(); l.Add(m); if (l.Count > 300) l.RemoveRange(0, l.Count - 300); try { Sys.WriteAtomic(ChatFile, Json.Stringify(c)); } catch { } }
            Event?.Invoke("meshChat", m);
        }
        static readonly object IdLock = new object();
        public static object ChatLog(string net) { lock (IdLock) return Chats().TryGetValue(net, out var l) ? l.ToArray() : new object[0]; }
        public static void ChatClear(string net) { lock (IdLock) { Chats().Remove(net); try { Sys.WriteAtomic(ChatFile, Json.Stringify(Chats())); } catch { } } }

        public static int Chat(string net, string to, string text)
        {
            text = (text ?? "").Trim(); if (text.Length == 0 || _e == null) return 0; if (text.Length > 4000) text = text.Substring(0, 4000);
            int n = _e.Tell(net, to, new Dictionary<string, object> { ["k"] = "chat", ["t"] = text, ["p"] = to != null });
            Keep(net, new Dictionary<string, object> { ["net"] = net, ["me"] = true, ["nick"] = _e.Opt.Nick, ["text"] = text, ["at"] = Unix(), ["to"] = to, ["toNick"] = to == null ? null : _e.Find(net, to)?.Nick, ["n"] = n });
            return n;
        }
        static long Unix() => DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();

        static void OnMessage(MeshEngine.Link l, Dictionary<string, object> j)
        {
            switch (j.Str("k"))
            {
                case "chat":
                    var t = j.Str("t", ""); if (t.Length == 0 || t.Length > 4000) return;
                    Keep(l.Net.Key, new Dictionary<string, object> { ["net"] = l.Net.Key, ["me"] = false, ["from"] = l.Id, ["nick"] = l.Nick, ["text"] = t, ["at"] = Unix(), ["to"] = j.Bool("p") ? "me" : null });
                    break;
                case "file":
                    if (Files.Count > 40) return;
                    var f = new Transfer { Id = Clean(j.Str("id")), Net = l.Net.Key, Peer = l.Id, Nick = l.Nick, Name = SafeName(j.Str("name")), Size = j.Long("size"), Port = j.Int("port"), Token = j.Str("token", ""), In = true, State = "offer", Ip = MeshEngine.Text(l.Ip) };
                    if (f.Id.Length == 0 || f.Size < 0 || f.Port < 1 || f.Port > 65535 || !Files.TryAdd(f.Id, f)) return;
                    f.Tell(); break;
                case "fileNo": if (Files.TryGetValue(Clean(j.Str("id")), out var no) && no.Peer == l.Id) { no.State = no.In ? "cancelled" : "declined"; no.Close(); no.Tell(); } break;
            }
        }
        static string Clean(string s) => new string((s ?? "").Where(char.IsLetterOrDigit).Take(40).ToArray());
        static string SafeName(string n)
        {
            n = Path.GetFileName((n ?? "").Replace('/', '\\')); foreach (var c in Path.GetInvalidFileNameChars()) n = n.Replace(c, '_');
            n = n.Trim().TrimEnd('.'); return n.Length == 0 ? "file" : n.Length > 150 ? n.Substring(0, 100) + Path.GetExtension(n) : n;
        }

        // ---------- files: straight from PC to PC over the private network ----------
        static readonly ConcurrentDictionary<string, Transfer> Files = new ConcurrentDictionary<string, Transfer>();
        public static object[] Transfers() => Files.Values.OrderByDescending(f => f.At).Select(f => (object)f.Json()).ToArray();

        sealed class Transfer
        {
            public string Id, Net, Peer, Nick, Name, Token, State, Ip, Path, Error; public long Size, Done, At = Unix(); public double Speed; public int Port; public bool In;
            public TcpListener Listener; public TcpClient Client; DateTime _told;
            public Dictionary<string, object> Json() => new Dictionary<string, object> { ["id"] = Id, ["net"] = Net, ["peer"] = Peer, ["nick"] = Nick, ["name"] = Name, ["size"] = Size, ["done"] = Done, ["speed"] = (long)Speed, ["state"] = State, ["in"] = In, ["path"] = Path, ["error"] = Error, ["at"] = At };
            public void Tell() => Event?.Invoke("meshFile", Json());
            public void Progress() { if ((DateTime.UtcNow - _told).TotalMilliseconds < 200) return; _told = DateTime.UtcNow; Tell(); }
            public void Close() { try { Listener?.Stop(); } catch { } try { Client?.Close(); } catch { } if (State == "offer" || State == "waiting" || State == "moving") State = "cancelled"; }
        }

        public static object Offer(string net, string to, string path)
        {
            var e = _e ?? throw new Exception("Turn the network on first."); var l = e.Find(net, to); if (l == null || !l.Online) throw new Exception("This friend is offline.");
            if (!e.HasAdapter && !LocalTest) throw new Exception("Sending files needs the network adapter: restart V2Link as administrator.");
            var fi = new FileInfo(path); if (!fi.Exists) throw new Exception("The file does not exist.");
            var t = new Transfer { Id = Guid.NewGuid().ToString("N"), Net = net, Peer = to, Nick = l.Nick, Name = fi.Name, Size = fi.Length, Path = path, Token = Convert.ToBase64String(Rnd.Bytes(24)), State = "waiting" };
            t.Listener = new TcpListener(LocalTest ? IPAddress.Loopback : IPAddress.Parse(e.Ip), 0); t.Listener.Start(1); t.Port = ((IPEndPoint)t.Listener.LocalEndpoint).Port;
            Files[t.Id] = t; e.Write(l, new Dictionary<string, object> { ["k"] = "file", ["id"] = t.Id, ["name"] = t.Name, ["size"] = t.Size, ["port"] = t.Port, ["token"] = t.Token });
            Task.Run(() => Serve(t)); t.Tell(); return t.Json();
        }

        static async Task Serve(Transfer t)
        {
            try
            {
                var accept = t.Listener.AcceptTcpClientAsync();
                if (await Task.WhenAny(accept, Task.Delay(TimeSpan.FromMinutes(15))) != accept) { t.State = "expired"; return; }
                using (var c = await accept) using (var s = c.GetStream())
                {
                    t.Client = c; c.NoDelay = true; var tok = new byte[32]; int got = 0; while (got < 32) { int r = await s.ReadAsync(tok, got, 32 - got); if (r == 0) break; got += r; }
                    if (got < 32 || Encoding.ASCII.GetString(tok) != t.Token) throw new Exception("Someone else tried to take the file.");
                    t.State = "moving"; using (var f = new FileStream(t.Path, FileMode.Open, FileAccess.Read, FileShare.Read, 1 << 16, true)) await Pump(f, s, t);
                    c.Client.Shutdown(SocketShutdown.Send); await s.ReadAsync(tok, 0, 1); // wait for "got everything"
                    t.State = "done";
                }
            }
            catch (Exception e) { if (t.State != "declined" && t.State != "cancelled") { t.State = "failed"; t.Error = e.Message; } }
            finally { t.Close(); t.Tell(); }
        }

        public static void Answer(string id, bool yes)
        {
            if (!Files.TryGetValue(id ?? "", out var t)) return;
            if (!yes || !t.In || t.State != "offer") { var l = _e?.Find(t.Net, t.Peer); if (l != null) _e.Write(l, new Dictionary<string, object> { ["k"] = "fileNo", ["id"] = id }); t.State = "cancelled"; t.Close(); t.Tell(); return; }
            t.State = "moving"; Task.Run(() => Fetch(t));
        }

        static async Task Fetch(Transfer t)
        {
            string tmp = null;
            try
            {
                var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), "Downloads", "V2Link"); if (LocalTest) dir = Path.Combine(Paths.DataDir, "received"); Directory.CreateDirectory(dir);
                if (t.Size > new DriveInfo(Path.GetPathRoot(dir)).AvailableFreeSpace - 50_000_000) throw new Exception("There is not enough free space on the disk.");
                string stem = Path.GetFileNameWithoutExtension(t.Name), ext = Path.GetExtension(t.Name), file = Path.Combine(dir, t.Name); for (int i = 2; File.Exists(file) || File.Exists(file + ".part"); i++) file = Path.Combine(dir, $"{stem} ({i}){ext}");
                tmp = file + ".part";
                using (var c = new TcpClient { NoDelay = true })
                {
                    t.Client = c; var con = c.ConnectAsync(LocalTest ? "127.0.0.1" : t.Ip, t.Port); if (await Task.WhenAny(con, Task.Delay(12000)) != con) throw new Exception("The other PC did not answer."); await con;
                    var s = c.GetStream(); await s.WriteAsync(Encoding.ASCII.GetBytes(t.Token), 0, 32);
                    using (var f = new FileStream(tmp, FileMode.CreateNew, FileAccess.Write, FileShare.None, 1 << 16, true)) await Pump(s, f, t);
                    if (t.Done != t.Size) throw new Exception("The connection was lost before the end of the file."); await s.WriteAsync(new byte[] { 1 }, 0, 1);
                }
                File.Move(tmp, file); t.Path = file; t.State = "done";
            }
            catch (Exception e) { if (tmp != null) try { File.Delete(tmp); } catch { } if (t.State != "cancelled") { t.State = "failed"; t.Error = e.Message; } }
            t.Tell();
        }

        static async Task Pump(Stream from, Stream to, Transfer t)
        {
            var b = new byte[1 << 16]; var sw = System.Diagnostics.Stopwatch.StartNew(); long mark = 0; double at = 0;
            while (t.Done < t.Size)
            {
                int n = await from.ReadAsync(b, 0, (int)Math.Min(b.Length, t.Size - t.Done)); if (n == 0) break;
                await to.WriteAsync(b, 0, n); t.Done += n; double now = sw.Elapsed.TotalSeconds;
                if (now - at > 0.5) { double v = (t.Done - mark) / (now - at); t.Speed = t.Speed == 0 ? v : t.Speed * 0.6 + v * 0.4; mark = t.Done; at = now; }
                t.Progress();
            }
        }
    }
}
