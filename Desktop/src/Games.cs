using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using Microsoft.Win32;

namespace V2Link
{
    /// <summary>Finds installed games (Steam, Epic, Riot, Ubisoft, GOG, EA, Battle.net, Xbox) and notices when one is running.</summary>
    static class Games
    {
        public sealed class Game
        {
            public string Id, Name, Dir, Exe, Store, Launch, Cover;
            public Dictionary<string, object> Json() => new Dictionary<string, object> { ["id"] = Id, ["name"] = Name, ["dir"] = Dir, ["exe"] = Exe, ["store"] = Store, ["launch"] = Launch, ["cover"] = Cover != null };
        }

        static List<Game> _games = new List<Game>();
        static readonly object L = new object();
        static Timer _timer; static int _busy;
        static readonly Dictionary<string, int> Running = new Dictionary<string, int>(); // game id → pid
        static Dictionary<int, string> _pids = new Dictionary<int, string>();

        /// <summary>(game id, name, started?)</summary>
        public static event Action<string, string, bool> Changed;

        // helpers, launchers and anti-cheat services live in game folders too, but they are not "playing"
        static readonly Regex NotGame = new Regex(@"crash|launcher|service|helper|anti-?cheat|battleye|beservice|^vgc|^vgtray|unins|setup|redist|overlay|webhelper|updater|update|report|installer|bootstrap|prereq|touchup|cleanup|dxwebsetup|ue4prereq|vcredist|dotnet|cefprocess|cefsub|riotclient|steamerrorreporter|activationui|console|benchmark|editor|server", RegexOptions.IgnoreCase | RegexOptions.Compiled);

        // ---------- the list ----------
        public static object[] Scan(List<Dictionary<string, object>> extra)
        {
            var res = new List<Game>();
            foreach (var f in new Action<List<Game>>[] { Steam, Epic, Riot, Ubisoft, Gog, Xbox, Installed })
                try { f(res); } catch (Exception e) { Log.Error("Games." + f.Method.Name, e); }
            foreach (var x in extra ?? new List<Dictionary<string, object>>())
            {
                var exe = x.Str("exe"); if (string.IsNullOrEmpty(exe) || !File.Exists(exe)) continue;
                res.Add(new Game { Id = "own:" + exe.ToLowerInvariant(), Name = x.Str("name") ?? Guard.NameOf(exe), Exe = exe, Dir = Path.GetDirectoryName(exe), Store = "own", Launch = exe });
            }
            res = res.Where(g => !string.IsNullOrEmpty(g.Dir) && Directory.Exists(g.Dir))
                .GroupBy(g => g.Dir.TrimEnd('\\').ToLowerInvariant()).Select(g => g.First()).OrderBy(g => g.Name, StringComparer.CurrentCultureIgnoreCase).ToList();
            FindExes(res);
            lock (L) _games = res;
            Watch();
            return res.Select(g => (object)g.Json()).ToArray();
        }

        /// <summary>Searching big game folders takes seconds, so the answers are kept in games.json.</summary>
        static void FindExes(List<Game> gs)
        {
            var file = Path.Combine(Paths.DataDir, "games.json");
            Dictionary<string, object> known = null;
            try { if (File.Exists(file)) known = V2Link.Json.Obj(File.ReadAllText(file)); } catch { }
            var found = new ConcurrentDictionary<string, object>(known ?? new Dictionary<string, object>());
            bool changed = false;
            Parallel.ForEach(gs, new ParallelOptions { MaxDegreeOfParallelism = 4 }, g =>
            {
                g.Name = Regex.Replace(g.Name ?? "", "[\u00AE\u2122\u00A9]", "").Trim();
                if (!string.IsNullOrEmpty(g.Exe) && File.Exists(g.Exe)) return;
                var key = g.Dir.ToLowerInvariant();
                if (found.TryGetValue(key, out var e) && e is string s && File.Exists(s)) { g.Exe = s; return; }
                g.Exe = MainExe(g.Dir);
                if (g.Exe != null) { found[key] = g.Exe; changed = true; }
            });
            if (changed) try { Sys.WriteAtomic(file, V2Link.Json.Stringify(new Dictionary<string, object>(found))); } catch { }
        }

        static string Vdf(string text, string key) { var m = Regex.Match(text, "\"" + key + "\"\\s+\"([^\"]*)\"", RegexOptions.IgnoreCase); return m.Success ? m.Groups[1].Value.Replace(@"\\", @"\") : null; }

        static void Steam(List<Game> res)
        {
            string root;
            using (var k = Registry.CurrentUser.OpenSubKey(@"Software\Valve\Steam")) root = (k?.GetValue("SteamPath") as string)?.Replace('/', '\\');
            if (string.IsNullOrEmpty(root)) return;
            var libs = new List<string> { root };
            var vdf = Path.Combine(root, @"steamapps\libraryfolders.vdf");
            if (File.Exists(vdf)) foreach (Match m in Regex.Matches(File.ReadAllText(vdf), "\"path\"\\s+\"([^\"]+)\"")) libs.Add(m.Groups[1].Value.Replace(@"\\", @"\"));
            var cache = Path.Combine(root, @"appcache\librarycache");
            foreach (var lib in libs.Distinct(StringComparer.OrdinalIgnoreCase))
            {
                var apps = Path.Combine(lib, "steamapps");
                if (!Directory.Exists(apps)) continue;
                foreach (var f in Directory.GetFiles(apps, "appmanifest_*.acf"))
                {
                    var t = File.ReadAllText(f); var id = Vdf(t, "appid"); var dir = Vdf(t, "installdir");
                    if (id == null || dir == null || id == "228980") continue; // Steamworks redistributables
                    res.Add(new Game { Id = "steam:" + id, Name = Vdf(t, "name") ?? dir, Dir = Path.Combine(apps, "common", dir), Store = "Steam", Launch = "steam://rungameid/" + id, Cover = SteamCover(cache, id) });
                }
            }
        }

        /// <summary>Steam keeps the box art on disk; nothing is downloaded for it.</summary>
        static string SteamCover(string cache, string id)
        {
            foreach (var p in new[] { Path.Combine(cache, id + "_library_600x900.jpg"), Path.Combine(cache, id, "library_600x900.jpg") }) if (File.Exists(p)) return p;
            var d = Path.Combine(cache, id);
            if (!Directory.Exists(d)) return null;
            return Directory.GetFiles(d, "library_600x900*.jpg", SearchOption.AllDirectories).FirstOrDefault() ?? Directory.GetFiles(d, "library_capsule*.jpg", SearchOption.AllDirectories).FirstOrDefault();
        }

        static void Epic(List<Game> res)
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Epic\EpicGamesLauncher\Data\Manifests");
            if (!Directory.Exists(dir)) return;
            foreach (var f in Directory.GetFiles(dir, "*.item"))
                try
                {
                    var j = Json.Obj(File.ReadAllText(f)); var loc = j.Str("InstallLocation", ""); var exe = j.Str("LaunchExecutable", "");
                    var cats = j.Strings("AppCategories");
                    if (loc.Length == 0 || (cats.Count > 0 && !cats.Contains("games"))) continue; // plug-ins, engines and add-ons
                    var main = j.Str("MainGameAppName", ""); if (main.Length > 0 && main != j.Str("AppName")) continue;
                    res.Add(new Game { Id = "epic:" + j.Str("AppName"), Name = j.Str("DisplayName"), Dir = loc.Replace('/', '\\'), Exe = exe.Length > 0 && !NotGame.IsMatch(Path.GetFileName(exe)) ? Path.Combine(loc, exe).Replace('/', '\\') : null, Store = "Epic", Launch = $"com.epicgames.launcher://apps/{Uri.EscapeDataString(j.Str("AppName"))}?action=launch&silent=true" });
                }
                catch (Exception e) { Log.Error("Games.Epic", e); }
        }

        static void Riot(List<Game> res)
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Riot Games\Metadata");
            if (!Directory.Exists(dir)) return;
            string client = null;
            var installs = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"Riot Games\RiotClientInstalls.json");
            if (File.Exists(installs)) client = Json.Obj(File.ReadAllText(installs)).Str("rc_default")?.Replace('/', '\\');
            foreach (var f in Directory.GetFiles(dir, "*.product_settings.yaml", SearchOption.AllDirectories))
            {
                var m = Regex.Match(File.ReadAllText(f), "product_install_full_path:\\s*\"?([^\"\\r\\n]+)"); if (!m.Success) continue;
                var id = Path.GetFileName(f).Split('.')[0]; var loc = m.Groups[1].Value.Trim().Replace('/', '\\');
                if (id == "Riot Client" || !Directory.Exists(loc)) continue;
                var name = id == "valorant" ? "VALORANT" : id == "league_of_legends" ? "League of Legends" : id == "bacon" ? "Legends of Runeterra" : CultureName(id.Replace('_', ' '));
                res.Add(new Game { Id = "riot:" + id, Name = name, Dir = loc, Store = "Riot", Launch = client != null ? $"{client}|--launch-product={id} --launch-patchline=live" : null });
            }
        }
        static string CultureName(string s) => System.Globalization.CultureInfo.InvariantCulture.TextInfo.ToTitleCase(s);

        static void Ubisoft(List<Game> res)
        {
            using (var h = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry32)) using (var k = h.OpenSubKey(@"SOFTWARE\Ubisoft\Launcher\Installs"))
                if (k != null) foreach (var id in k.GetSubKeyNames())
                        using (var g = k.OpenSubKey(id))
                        {
                            var dir = (g?.GetValue("InstallDir") as string)?.Replace('/', '\\').TrimEnd('\\'); if (string.IsNullOrEmpty(dir)) continue;
                            res.Add(new Game { Id = "ubisoft:" + id, Name = Path.GetFileName(dir), Dir = dir, Store = "Ubisoft", Launch = $"uplay://launch/{id}/0" });
                        }
        }

        static void Gog(List<Game> res)
        {
            using (var h = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry32)) using (var k = h.OpenSubKey(@"SOFTWARE\GOG.com\Games"))
                if (k != null) foreach (var id in k.GetSubKeyNames())
                        using (var g = k.OpenSubKey(id))
                        {
                            var dir = g?.GetValue("path") as string; if (string.IsNullOrEmpty(dir) || !string.IsNullOrEmpty(g.GetValue("dependsOn") as string)) continue;
                            res.Add(new Game { Id = "gog:" + id, Name = g.GetValue("gameName") as string ?? Path.GetFileName(dir), Dir = dir, Exe = g.GetValue("exe") as string, Store = "GOG", Launch = g.GetValue("exe") as string });
                        }
        }

        static void Xbox(List<Game> res)
        {
            foreach (var d in DriveInfo.GetDrives().Where(d => d.DriveType == DriveType.Fixed && d.IsReady))
            {
                var root = Path.Combine(d.RootDirectory.FullName, "XboxGames"); if (!Directory.Exists(root)) continue;
                foreach (var g in Directory.GetDirectories(root))
                {
                    var c = Path.Combine(g, "Content"); if (!Directory.Exists(c) || Path.GetFileName(g) == "GameSave") continue;
                    res.Add(new Game { Id = "xbox:" + Path.GetFileName(g).ToLowerInvariant(), Name = Path.GetFileName(g), Dir = c, Store = "Xbox" });
                }
            }
        }

        /// <summary>Battle.net, EA and Rockstar games register themselves like normal programs.</summary>
        static void Installed(List<Game> res)
        {
            var pubs = new Dictionary<string, string> { ["Blizzard Entertainment"] = "Battle.net", ["Activision"] = "Battle.net", ["Electronic Arts"] = "EA", ["Electronic Arts, Inc."] = "EA", ["Rockstar Games"] = "Rockstar" };
            foreach (var view in new[] { RegistryView.Registry64, RegistryView.Registry32 })
                using (var h = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, view)) using (var k = h.OpenSubKey(@"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"))
                    if (k != null) foreach (var id in k.GetSubKeyNames())
                            using (var g = k.OpenSubKey(id))
                            {
                                var pub = g?.GetValue("Publisher") as string; var dir = (g?.GetValue("InstallLocation") as string)?.Trim('"').TrimEnd('\\'); var name = g?.GetValue("DisplayName") as string;
                                if (pub == null || string.IsNullOrEmpty(dir) || name == null || !pubs.TryGetValue(pub, out var store) || !Directory.Exists(dir)) continue;
                                if (Regex.IsMatch(name, @"^(Battle\.net|EA app|Origin|EA Desktop|Rockstar Games (Launcher|Social Club)|EA\b.*Anti.?cheat)", RegexOptions.IgnoreCase)) continue;
                                res.Add(new Game { Id = "app:" + id.ToLowerInvariant(), Name = name, Dir = dir, Store = store });
                            }
        }

        /// <summary>The game's own exe: the biggest program in its folder that is not a helper.</summary>
        static string MainExe(string dir)
        {
            try
            {
                var best = Exes(dir, 0).Where(f => !NotGame.IsMatch(Path.GetFileNameWithoutExtension(f))).Select(f => new FileInfo(f)).OrderByDescending(f => f.Name.IndexOf("shipping", StringComparison.OrdinalIgnoreCase) >= 0).ThenByDescending(f => f.Length).FirstOrDefault();
                return best?.FullName;
            }
            catch { return null; }
        }

        static IEnumerable<string> Exes(string dir, int depth)
        {
            string[] files, dirs;
            try { files = Directory.GetFiles(dir, "*.exe"); dirs = depth < 4 ? Directory.GetDirectories(dir) : new string[0]; } catch { yield break; }
            foreach (var f in files) yield return f;
            foreach (var d in dirs)
            {
                if (Regex.IsMatch(Path.GetFileName(d), @"^(_?commonredist|redist|engine|support|directx|easyanticheat|battleye|mods|content|data|dlc|locali[sz]ation|soundtrack)$", RegexOptions.IgnoreCase)) continue;
                foreach (var f in Exes(d, depth + 1)) yield return f;
            }
        }

        static readonly ConcurrentDictionary<string, string> Art = new ConcurrentDictionary<string, string>();
        /// <summary>Small box art or, without one, the program's icon (data URLs).</summary>
        public static Dictionary<string, object> Pictures(IEnumerable<string> ids)
        {
            List<Game> gs; lock (L) gs = _games.ToList();
            var res = new ConcurrentDictionary<string, object>();
            Parallel.ForEach(ids.Distinct(), new ParallelOptions { MaxDegreeOfParallelism = 4 }, id =>
            {
                var g = gs.FirstOrDefault(x => x.Id == id); if (g == null) return;
                res[id] = Art.GetOrAdd(id, _ =>
                {
                    if (g.Cover != null)
                        try
                        {
                            using (var src = System.Drawing.Image.FromFile(g.Cover)) using (var bmp = new System.Drawing.Bitmap(200, 300)) using (var gr = System.Drawing.Graphics.FromImage(bmp)) using (var ms = new MemoryStream())
                            {
                                gr.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                                gr.DrawImage(src, 0, 0, 200, 300);
                                bmp.Save(ms, System.Drawing.Imaging.ImageFormat.Jpeg);
                                return "data:image/jpeg;base64," + Convert.ToBase64String(ms.ToArray());
                            }
                        }
                        catch { }
                    return BigIcon.Of(g.Exe);
                });
            });
            return new Dictionary<string, object>(res);
        }

        public static void Start(string id, string exe)
        {
            Game g; lock (L) g = _games.FirstOrDefault(x => x.Id == id);
            if (g == null) throw new Exception("This game is not in the list any more.");
            var launch = g.Launch ?? g.Exe ?? throw new Exception("V2Link doesn't know how to start this game. Start it from its own launcher.");
            var parts = launch.Split(new[] { '|' }, 2);
            Process.Start(new ProcessStartInfo(parts[0], parts.Length > 1 ? parts[1] : "") { UseShellExecute = true, WorkingDirectory = parts[0].Contains("://") ? "" : Path.GetDirectoryName(parts[0]) });
        }

        // ---------- which game is running ----------
        static void Watch()
        {
            if (_timer == null) _timer = new Timer(_ => { if (Interlocked.Exchange(ref _busy, 1) == 1) return; try { Tick(); } catch (Exception e) { Log.Error("Games.Tick", e); } finally { Interlocked.Exchange(ref _busy, 0); } }, null, 1500, 4000);
        }

        static void Tick()
        {
            List<Game> gs; lock (L) gs = _games;
            if (gs.Count == 0) return;
            var ids = new int[4096]; if (!EnumProcesses(ids, ids.Length * 4, out int bytes)) return;
            var now = new Dictionary<int, string>();
            for (int i = 0; i < bytes / 4; i++) if (ids[i] > 4) now[ids[i]] = _pids.TryGetValue(ids[i], out var known) ? known : NetStat.ImagePath(ids[i]) ?? "";
            _pids = now;
            var found = new Dictionary<string, int>();
            foreach (var kv in now)
            {
                if (kv.Value.Length == 0) continue;
                foreach (var g in gs)
                    if (kv.Value.StartsWith(g.Dir.TrimEnd('\\') + "\\", StringComparison.OrdinalIgnoreCase) && (string.Equals(kv.Value, g.Exe, StringComparison.OrdinalIgnoreCase) || !NotGame.IsMatch(Path.GetFileNameWithoutExtension(kv.Value))))
                    { if (!found.ContainsKey(g.Id) || string.Equals(kv.Value, g.Exe, StringComparison.OrdinalIgnoreCase)) found[g.Id] = kv.Key; break; }
            }
            foreach (var id in found.Keys.Where(x => !Running.ContainsKey(x)).ToList()) { Running[id] = found[id]; Tell(gs, id, true); }
            foreach (var id in Running.Keys.Where(x => !found.ContainsKey(x)).ToList()) { Running.Remove(id); Tell(gs, id, false); }
            Boost.Update(Running.ToDictionary(x => x.Key, x => x.Value));
        }

        static void Tell(List<Game> gs, string id, bool on)
        {
            var name = gs.FirstOrDefault(g => g.Id == id)?.Name ?? id;
            Log.Write($"Game {(on ? "started" : "closed")}: {name}");
            Changed?.Invoke(id, name, on);
        }

        public static object[] Playing() { lock (L) return Running.Keys.ToArray().Select(id => (object)new Dictionary<string, object> { ["id"] = id, ["name"] = _games.FirstOrDefault(g => g.Id == id)?.Name ?? id }).ToArray(); }

        [DllImport("psapi.dll")] static extern bool EnumProcesses(int[] ids, int size, out int needed);
    }

    /// <summary>
    /// Game Boost: while a game runs, Windows uses the fast power plan, gives the game priority and pauses its own
    /// downloads and indexing. Everything goes back when the game closes (also after a crash: see boost.json).
    /// </summary>
    static class Boost
    {
        static readonly object L = new object();
        static bool _on = true, _power = true, _priority = true, _services = true;
        static bool _active; static Guid _oldPlan;
        static readonly List<string> Paused = new List<string>();
        static readonly HashSet<int> Raised = new HashSet<int>();
        static HashSet<string> _except = new HashSet<string>(); // games the user doesn't want boosted
        static DateTime _lastSeen;
        static readonly string[] Quiet = { "BITS", "DoSvc", "wuauserv", "UsoSvc", "WSearch", "SysMain" };
        static string FilePath => Path.Combine(Paths.DataDir, "boost.json");
        public static event Action<bool> Changed;
        public static bool Active => _active;

        public static void Set(Dictionary<string, object> a)
        {
            lock (L) { _on = a.Bool("on", true); _power = a.Bool("power", true); _priority = a.Bool("priority", true); _services = a.Bool("services", true); _except = new HashSet<string>(a.Strings("except")); }
            if (!_on && _active) Off();
        }

        public static Dictionary<string, object> State() { lock (L) return new Dictionary<string, object> { ["active"] = _active, ["paused"] = Paused.ToArray(), ["plan"] = _oldPlan != Guid.Empty && _active }; }

        /// <summary>Called every few seconds with the games that are running.</summary>
        public static void Update(Dictionary<string, int> games)
        {
            List<int> pids; lock (L) pids = games.Where(g => !_except.Contains(g.Key)).Select(g => g.Value).ToList();
            if (pids.Count > 0)
            {
                _lastSeen = DateTime.UtcNow;
                if (_on && !_active) On();
                if (_active && _priority) foreach (var pid in pids) if (Raised.Add(pid)) try { using (var p = Process.GetProcessById(pid)) if (p.PriorityClass == ProcessPriorityClass.Normal) p.PriorityClass = ProcessPriorityClass.AboveNormal; } catch { /* protected by an anti-cheat: leave it */ }
            }
            else if (_active && (DateTime.UtcNow - _lastSeen).TotalSeconds > 12) Off(); // not during a quick restart of the game
        }

        static void On()
        {
            lock (L)
            {
                _active = true; Paused.Clear(); Raised.Clear(); _oldPlan = Guid.Empty;
                if (_power) { var fast = Power.Fastest(); var cur = Power.Active; if (fast != Guid.Empty && fast != cur) { _oldPlan = cur; Keep(); Power.Active = fast; } }
                if (_services && Sys.IsAdmin) foreach (var s in Quiet) if (Tweaks.ServiceRunning(s)) { Paused.Add(s); Keep(); Tweaks.Service("stop", s); }
                Log.Write($"Game Boost on (plan {(_oldPlan != Guid.Empty ? "changed" : "kept")}, paused: {string.Join(", ", Paused)})");
            }
            Changed?.Invoke(true);
        }

        public static void Off()
        {
            lock (L)
            {
                if (!_active) return;
                _active = false;
                Undo(_oldPlan, Paused);
                _oldPlan = Guid.Empty; Paused.Clear(); Raised.Clear();
                Log.Write("Game Boost off");
            }
            Changed?.Invoke(false);
        }

        static void Undo(Guid plan, IEnumerable<string> services)
        {
            if (plan != Guid.Empty) Power.Active = plan;
            foreach (var s in services.ToList()) if (Tweaks.ServiceStart(s) != 4) Tweaks.Service("start", s);
            try { File.Delete(FilePath); } catch { }
        }

        static void Keep() { try { Sys.WriteAtomic(FilePath, Json.Stringify(new Dictionary<string, object> { ["plan"] = _oldPlan.ToString(), ["services"] = Paused.ToArray() })); } catch { } }

        /// <summary>V2Link was closed or crashed during a game: put things back at the next start.</summary>
        public static void Recover()
        {
            try
            {
                if (!File.Exists(FilePath)) return;
                var d = Json.Obj(File.ReadAllText(FilePath)); Guid.TryParse(d.Str("plan"), out var plan);
                Undo(plan, d.Strings("services")); Log.Write("Game Boost: restored after an unexpected exit");
            }
            catch (Exception e) { Log.Error("Boost.Recover", e); }
        }
    }

    /// <summary>Large program icons (48–256 px) for the games page.</summary>
    static class BigIcon
    {
        public static string Of(string path)
        {
            try
            {
                if (string.IsNullOrEmpty(path) || !File.Exists(path)) return "";
                var h = new IntPtr[1];
                if (PrivateExtractIcons(path, 0, 128, 128, h, null, 1, 0) > 0 && h[0] != IntPtr.Zero)
                    try { using (var ico = System.Drawing.Icon.FromHandle(h[0])) using (var bmp = ico.ToBitmap()) using (var ms = new MemoryStream()) { bmp.Save(ms, System.Drawing.Imaging.ImageFormat.Png); return "data:image/png;base64," + Convert.ToBase64String(ms.ToArray()); } }
                    finally { DestroyIcon(h[0]); }
            }
            catch { }
            return NetStat.Icon(path);
        }
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint PrivateExtractIcons(string file, int index, int cx, int cy, IntPtr[] icons, uint[] ids, uint n, uint flags);
        [DllImport("user32.dll")] static extern bool DestroyIcon(IntPtr h);
    }

    /// <summary>
    /// Round-trip times to game regions, with and without the VPN. Uses the public UDP ping beacons of
    /// Amazon GameLift: the same data centres many games run their servers in.
    /// </summary>
    static class RegionPing
    {
        const int Port = 7770;

        /// <summary>socksPort 0: straight from this PC; otherwise through that local SOCKS port.</summary>
        public static async Task<Dictionary<string, object>> Run(List<string> regions, int socksPort, int count, CancellationToken ct)
        {
            var res = new ConcurrentDictionary<string, object>();
            using (var gate = new SemaphoreSlim(8))
                await Task.WhenAll(regions.Distinct().Select(async r =>
                {
                    await gate.WaitAsync(ct);
                    try { res[r] = await One(r, socksPort, count, ct); }
                    catch (Exception) { res[r] = null; }
                    finally { gate.Release(); }
                }));
            return new Dictionary<string, object>(res);
        }

        static async Task<object> One(string region, int socksPort, int count, CancellationToken ct)
        {
            if (!Regex.IsMatch(region, "^[a-z]{2}-[a-z]+-[0-9]$")) return null;
            var host = $"gamelift-ping.{region}.api.aws";
            var lookup = Dns.GetHostAddressesAsync(host);
            if (await Task.WhenAny(lookup, Task.Delay(4000, ct)) != lookup) return null;
            var ip = (await lookup).FirstOrDefault(a => a.AddressFamily == AddressFamily.InterNetwork); if (ip == null) return null;
            TcpClient ctl = null; var hdr = new byte[0]; var to = new IPEndPoint(ip, Port); int nic = 0;
            try
            {
                if (socksPort == 0) nic = Links.MainIndex();
                if (socksPort > 0)
                {
                    ctl = new TcpClient(); await ctl.ConnectAsync(IPAddress.Loopback, socksPort);
                    var s = ctl.GetStream(); s.ReadTimeout = 4000; var b = new byte[64];
                    await s.WriteAsync(new byte[] { 5, 1, 0 }, 0, 3, ct); await s.ReadAsync(b, 0, 2, ct);
                    await s.WriteAsync(new byte[] { 5, 3, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10, ct); if (await s.ReadAsync(b, 0, 10, ct) < 10 || b[1] != 0) return null;
                    var a = ip.GetAddressBytes(); hdr = new byte[] { 0, 0, 0, 1, a[0], a[1], a[2], a[3], Port >> 8, Port & 255 };
                    to = new IPEndPoint(IPAddress.Loopback, b[8] << 8 | b[9]);
                }
                using (var udp = new UdpClient(new IPEndPoint(socksPort > 0 ? IPAddress.Loopback : IPAddress.Any, 0)))
                {
                    if (nic > 0) Links.Pin(udp.Client, nic);
                    // the first packet only opens the path (through a VPN that takes longer) and is not counted
                    var times = new List<double>(); int lost = 0; Task<UdpReceiveResult> rx = null;
                    for (int i = 0; i <= count && !ct.IsCancellationRequested; i++)
                    {
                        if (i == 4 && times.Count == 0) return null;
                        var pkt = hdr.Concat(Encoding.ASCII.GetBytes("v2link" + i)).ToArray(); var sw = Stopwatch.StartNew();
                        await udp.SendAsync(pkt, pkt.Length, to);
                        bool ok = false;
                        while (sw.ElapsedMilliseconds < (i == 0 ? 2500 : 1500))
                        {
                            rx = rx ?? udp.ReceiveAsync(); // one receive at a time: an abandoned one would swallow the next answer
                            if (await Task.WhenAny(rx, Task.Delay((int)Math.Max(1, (i == 0 ? 2500 : 1500) - sw.ElapsedMilliseconds), ct)) != rx) break;
                            var got = (await rx).Buffer; rx = null;
                            if (Encoding.ASCII.GetString(got).EndsWith("v2link" + i)) { ok = true; break; } // a late answer to an older packet is skipped
                        }
                        if (i == 0) continue;
                        if (ok) times.Add(sw.Elapsed.TotalMilliseconds); else lost++;
                        await Task.Delay(60, ct);
                    }
                    rx?.ContinueWith(x => x.Exception); // the socket closes under it: not an error
                    if (times.Count == 0) return null;
                    var sorted = times.OrderBy(x => x).ToList();
                    return new Dictionary<string, object>
                    {
                        ["ms"] = (int)Math.Round(sorted[sorted.Count / 2]), ["loss"] = (int)Math.Round(100.0 * lost / (lost + times.Count)),
                        ["jitter"] = (int)Math.Round(times.Count > 1 ? times.Zip(times.Skip(1), (x, y) => Math.Abs(x - y)).Average() : 0),
                    };
                }
            }
            finally { ctl?.Dispose(); }
        }
    }
}
