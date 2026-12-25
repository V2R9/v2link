using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// The last stretch between the VPN core and the network cards, used when this PC has more than one internet connection
    /// or when the ping should stay low under load. Xray dials through it (a SOCKS port on this PC, with a password). For every
    /// connection it chooses a card, tries the next one at once when that card doesn't answer, and never sends faster than
    /// the line can carry, so the queue stays here, where calls and games may overtake, and not in the modem.
    /// </summary>
    static class Road
    {
        // what a connection is for: v = through the VPN, u = only uploads (XHTTP with a separate download connection), s = steady (calls, games, DNS), d = without the VPN
        public const string Kinds = "vusdt";

        sealed class Lane
        {
            public string Id, Name; public int Index, Cost; public IPAddress Ip;
            public long Down, Up; long _d0, _u0; public double DownRate, UpRate, TopDown, TopUp; // bytes per second; Top: the best seen, slowly forgotten
            public int Fails, Open, Dialing; public double Rtt = -1; public long RestUntil, Heard; public bool Gone; // Heard: when something last came in from the internet
            public readonly Pacer PaceDown = new Pacer(); public readonly Governor HoldDown = new Governor(); public readonly Window Out = new Window();
            public readonly ConcurrentDictionary<Conn, byte> Conns = new ConcurrentDictionary<Conn, byte>();
            public double Base = -1; public int Tick; // ping without load
            /// <summary>Connections that move data or have just been opened, and those being opened right now.</summary>
            public int Active { get { long now = Now; return Dialing + Conns.Keys.Count(c => now - c.LastBig < 3000); } }
            public void Measure(double s)
            {
                long d = Interlocked.Read(ref Down), u = Interlocked.Read(ref Up); DownRate = DownRate * .4 + (d - _d0) / s * .6; UpRate = UpRate * .4 + (u - _u0) / s * .6; _d0 = d; _u0 = u;
                TopDown = Math.Max(TopDown * (1 - s / 1800), DownRate); TopUp = Math.Max(TopUp * (1 - s / 1800), UpRate);
            }
            public bool Rests => Now < RestUntil;
            int _rest = 4000; long _late;
            public void Works(double ms) { if (ms > 2500) { Failed(); return; } Fails = 0; _rest = 4000; RestUntil = 0; Rtt = Rtt < 0 ? ms : Rtt * .8 + ms * .2; }
            /// <summary>Failures of connections that were started together count once.</summary>
            public void Failed() { if (Now - _late < 250) return; _late = Now; if (++Fails >= 2) { RestUntil = Now + _rest; _rest = Math.Min(60000, _rest * 2); } }
        }

        /// <summary>
        /// Uploads: how much may be on its way at once. Windows tells when the other side has received a piece, so the time a piece
        /// takes shows how long the modem's queue is. While it is short, allow more; when it grows past the target, allow less.
        /// (The idea of LEDBAT, RFC 6817.) Small, occasional pieces never wait here.
        /// </summary>
        sealed class Window
        {
            const double Least = 6000; double _size = 40000, _base = -1, _baseNext = -1; bool _start = true; long _baseAt, _cutAt; double _out; readonly Queue<double> _last = new Queue<double>();
            readonly Queue<(int n, TaskCompletionSource<bool> t)> _wait = new Queue<(int, TaskCompletionSource<bool>)>(); readonly object _l = new object();
            public bool Busy { get { lock (_l) return _wait.Count > 0; } }
            public double Size => _size; public double Base => _base; public double Delay { get { lock (_l) return _last.Count == 0 || _base < 0 ? 0 : _last.Min() - _base; } }
            public Task Enter(int n, bool first)
            {
                lock (_l)
                {
                    if (first || (_wait.Count == 0 && _out < _size)) { _out += n; return Task.CompletedTask; }
                    var t = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously); _wait.Enqueue((n, t)); return t.Task;
                }
            }
            public void Leave(int n, double ms, bool ok)
            {
                List<TaskCompletionSource<bool>> go = null;
                lock (_l)
                {
                    _out = Math.Max(0, _out - n); long now = Now;
                    if (ok)
                    {
                        // the shortest time of the last minute or two is the line without a queue
                        if (_base < 0 || ms < _base) _base = ms; if (_baseNext < 0 || ms < _baseNext) _baseNext = ms; if (now - _baseAt > 60000) { _baseAt = now; _base = _baseNext; _baseNext = -1; }
                        _last.Enqueue(ms); if (_last.Count > 4) _last.Dequeue();
                        double queue = _last.Min() - _base, target = 45 + _base * .15;
                        if (_start) { if (queue > target * .6) _start = false; else if (_wait.Count > 0 || _out > _size * .7) _size += n; }
                        else if (queue > target * 4 && now - _cutAt > 400 + ms) { _size = Math.Max(Least, _size * .6); _cutAt = now; }
                        else { double off = Math.Max(-1.5, (target - queue) / target); if (off < 0 || _wait.Count > 0 || _out > _size * .7) _size = Math.Max(Least, _size + off * n * Math.Max(2800, _size * .02) / _size); }
                        _size = Math.Min(_size, 16e6);
                    }
                    double room = _size - _out; while (_wait.Count > 0 && room > 0) { var x = _wait.Dequeue(); _out += x.n; room -= x.n; (go = go ?? new List<TaskCompletionSource<bool>>()).Add(x.t); }
                }
                if (go != null) foreach (var t in go) t.TrySetResult(true);
            }
        }

        /// <summary>
        /// Downloads: finds the speed at which the provider's queue stays short. When the ping grows under our own load, the line is full: what it
        /// carried just then is its size. Send little until the queue is gone, go on just below that size, and feel upwards slowly.
        /// </summary>
        sealed class Governor
        {
            readonly Queue<double> _seen = new Queue<double>(); double _size, _next; long _until, _changed;
            public void See(double rate) { lock (_seen) { _seen.Enqueue(rate); if (_seen.Count > 5) _seen.Dequeue(); } }
            public void Step(Pacer p, double extra, double limit, double floor, long asked)
            {
                lock (_seen)
                {
                    long now = Now; if (now < _until) return;
                    if (_next > 0) { p.Rate = _next; _next = 0; _changed = now; return; }
                    if (asked < _changed || _seen.Count == 0) return; // this ping left before the last change
                    if (extra > limit)
                    {
                        double carried = _seen.Max(); if (p.Rate > 0) carried = Math.Min(carried, p.Rate); _size = _size > 0 && now - _changed < 8000 ? Math.Max(Math.Min(carried, _size), _size * .9) : carried; _size = Math.Max(_size, floor);
                        _next = _size * .93; p.Rate = _size * .5; _until = now + (long)Math.Max(300, Math.Min(2500, extra * 1.7)); _changed = _until;
                    }
                    else if (p.Rate > 0 && extra < limit * .55) p.Rate *= p.Rate < _size * .97 ? 1.03 : 1.012;
                }
            }
            public void Idle(Pacer p) { lock (_seen) { _seen.Clear(); if (_next > 0 && Now >= _until) { p.Rate = _next; _next = 0; } } }
        }

        sealed class Conn { public Socket A, B; public long LastBig; public bool Test, Calm; public void Close() { if (Test) try { B.LingerState = new LingerOption(true, 0); } catch { }  try { A?.Dispose(); } catch { } try { B?.Dispose(); } catch { } } }

        /// <summary>Lets data through at a set speed. Small, occasional packets (games, key presses, page requests) don't wait behind downloads.</summary>
        sealed class Pacer
        {
            readonly object _l = new object(); double _tokens; long _at = Stopwatch.GetTimestamp(); double _rate; readonly Queue<(int n, TaskCompletionSource<bool> t)> _wait = new Queue<(int, TaskCompletionSource<bool>)>(); bool _running;
            public double Rate { get => _rate; set { lock (_l) _rate = value; } } // bytes per second, 0 = no limit
            public bool Busy { get { lock (_l) return _wait.Count > 0; } }
            void Fill() { long t = Stopwatch.GetTimestamp(); double s = (t - _at) / (double)Stopwatch.Frequency; _at = t; _tokens = Math.Min(Math.Max(8000, _rate * .02), _tokens + s * _rate); }
            public Task Take(int n, bool first)
            {
                if (_rate <= 0) return Task.CompletedTask;
                lock (_l)
                {
                    Fill();
                    if (first || (_wait.Count == 0 && _tokens > 0)) { _tokens = Math.Max(-_rate, _tokens - n); return Task.CompletedTask; }
                    var t = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously); _wait.Enqueue((n, t)); if (!_running) { _running = true; _ = Drain(); } return t.Task;
                }
            }
            async Task Drain()
            {
                while (true)
                {
                    double need; TaskCompletionSource<bool> go = null;
                    lock (_l)
                    {
                        Fill(); if (_rate <= 0) { while (_wait.Count > 0) _wait.Dequeue().t.TrySetResult(true); _running = false; return; }
                        if (_tokens > 0) { var x = _wait.Dequeue(); _tokens -= x.n; go = x.t; if (_wait.Count == 0) { _running = false; go.TrySetResult(true); return; } }
                        need = -_tokens / _rate;
                    }
                    if (go != null) { go.TrySetResult(true); continue; }
                    await Task.Delay(Math.Max(1, Math.Min(50, (int)(need * 1000)))).ConfigureAwait(false);
                }
            }
        }

        static readonly object L = new object();
        static List<Lane> _lanes = new List<Lane>(); static string _mode = "main", _main = "", _pass; static bool _pace, _direct; static double[] _share = { 0, 0 };
        static TcpListener _listen; static Timer _timer; static readonly Stopwatch Clock = Stopwatch.StartNew(); static long _last; static Lane _steady; static int _steadyFor; static long _swept;
        static long Now => Clock.ElapsedMilliseconds;
        /// <summary>Windows' internal card. While TUN is on, Xray ties its connections to a real card, and from there this PC itself can't be reached.</summary>
        public static readonly string LoopName = System.Net.NetworkInformation.NetworkInterface.GetAllNetworkInterfaces().FirstOrDefault(n => n.NetworkInterfaceType == System.Net.NetworkInformation.NetworkInterfaceType.Loopback)?.Name;
        public static bool On => _listen != null;
        public static event Action Changed;

        /// <summary>{ on, mode: main|both|backup, main: id, pace, direct, share: 0..1 for the second one (or -1: by speed), speeds: { id: { down, up } in Mbit/s } } → { port, pass }</summary>
        public static Dictionary<string, object> Set(Dictionary<string, object> a)
        {
            lock (L)
            {
                if (!a.Bool("on")) { Stop(); return Get(); }
                _mode = a.Str("mode", "main"); _main = a.Str("main", ""); _pace = a.Bool("pace"); _direct = a.Bool("direct"); var share = a.Num("share", -1); _share = share < 0 ? new double[] { 0, 0 } : new[] { Math.Max(.02, 1 - share), Math.Max(.02, share) };
                Refresh();
                foreach (var kv in a.Dict("speeds") ?? new Dictionary<string, object>()) { var l = _lanes.FirstOrDefault(x => x.Id == kv.Key); var v = kv.Value as Dictionary<string, object>; if (l == null || v == null) continue; l.TopDown = Math.Max(l.TopDown, v.Num("down") * 125000); l.TopUp = Math.Max(l.TopUp, v.Num("up") * 125000); }
                if (!_pace) foreach (var l in _lanes) l.PaceDown.Rate = 0;
                if (_listen == null)
                {
                    _pass = Guid.NewGuid().ToString("N"); _listen = new TcpListener(IPAddress.Loopback, 0); _listen.Start(200); _last = Now; _timer = new Timer(_ => { try { Control(); } catch (Exception e) { Log.Error("Road", e); } }, null, 500, 500);
                    var mine = _listen; Task.Run(() => Accept(mine)); Links.Watch.Changed += Refresh; Log.Write($"Shared connections: on ({_mode}, {_lanes.Count} connections)");
                }
                return Get();
            }
        }

        public static void Stop()
        {
            lock (L)
            {
                if (_listen == null) return; Links.Watch.Changed -= Refresh; _timer.Dispose(); _timer = null; _listen.Stop(); _listen = null;
                foreach (var l in _lanes) foreach (var c in l.Conns.Keys) c.Close(); foreach (var f in Flows.Keys) f.End(false); _lanes = new List<Lane>(); _steady = null; Log.Write("Shared connections: off");
            }
        }

        static void Refresh()
        {
            lock (L)
            {
                var now = Links.All();
                foreach (var l in _lanes.ToList())
                {
                    var n = now.FirstOrDefault(x => x.Id == l.Id); if (n != null && n.Ip == l.Ip.ToString()) continue;
                    l.Gone = true; foreach (var c in l.Conns.Keys) c.Close(); _lanes = _lanes.Where(x => x != l).ToList(); // unplugged, or it has a new address: its connections are dead
                }
                foreach (var n in now.Where(x => _lanes.All(l => l.Id != x.Id))) _lanes = _lanes.Concat(new[] { new Lane { Id = n.Id, Name = n.Name, Index = n.Index, Ip = IPAddress.Parse(n.Ip), Cost = n.Kind == "cable" || n.Kind == "wifi" ? 0 : 60 } }).ToList();
                foreach (var l in _lanes) if (Links.Watch.Stats.TryGetValue(l.Id, out var w) && !w.Up) foreach (var c in l.Conns.Keys) c.Close(); // stopped working: let the core dial again elsewhere
            }
            Changed?.Invoke();
        }

        public static Dictionary<string, object> Get()
        {
            lock (L) return new Dictionary<string, object>
            {
                ["port"] = _listen == null ? 0 : ((IPEndPoint)_listen.LocalEndpoint).Port, ["pass"] = _pass, ["loop"] = LoopName, ["mode"] = _mode, ["steady"] = Steady()?.Id,
                ["lanes"] = _lanes.Select(l => (object)new Dictionary<string, object> { ["id"] = l.Id, ["down"] = (long)l.DownRate, ["up"] = (long)l.UpRate, ["rx"] = l.Down, ["tx"] = l.Up, ["open"] = l.Conns.Count, ["active"] = l.Active, ["rtt"] = (int)l.Rtt, ["rests"] = l.Rests, ["limitDown"] = (long)l.PaceDown.Rate, ["window"] = (long)l.Out.Size, ["queue"] = (int)l.Out.Delay }).ToArray(),
            };
        }

        /// <summary>Did anything come in from the internet over this connection lately?</summary>
        public static bool Hears(string id, int ms) { var l = _lanes.FirstOrDefault(x => x.Id == id); return l != null && l.Heard > 0 && Now - l.Heard < ms; }

        // ---------- which card ----------
        static bool Alive(Lane l) => !l.Rests && (!Links.Watch.Stats.TryGetValue(l.Id, out var w) || w.Up);
        static Lane Main() => _lanes.FirstOrDefault(l => l.Id == _main) ?? _lanes.FirstOrDefault(l => l.Index == Links.MainIndex()) ?? _lanes.FirstOrDefault();

        /// <summary>The card for calls, games and DNS: the main one, unless another one has been clearly better for a while.</summary>
        static Lane Steady()
        {
            var main = Main(); if (_mode == "main" || main == null) return main;
            if (_steady == null || _steady.Gone) _steady = main; return Alive(_steady) ? _steady : _lanes.Where(Alive).FirstOrDefault() ?? main;
        }
        static double Score(Lane l) => Links.Watch.Stats.TryGetValue(l.Id, out var w) && w.Ms != null ? l.Cost + w.Ms.Value + w.Loss * 12 + w.Refused * 12 + w.Jitter * 1.5 + (l.Rests ? 400 : 0) : 1e6;
        static void PickSteady()
        {
            if (_mode == "main" || _lanes.Count < 2) return; var now = Steady(); if (now == null) return; var best = _lanes.Where(Alive).OrderBy(Score).FirstOrDefault();
            if (best != null && best != now && Score(best) < Score(now) * .65 - 15) { if (++_steadyFor >= 20) { _steady = best; _steadyFor = 0; Changed?.Invoke(); } } else _steadyFor = 0; // half a second each: ten seconds in a row
        }

        static bool Healthy(Lane l) => Alive(l) && Links.Watch.Stats.TryGetValue(l.Id, out var w) && w.Ms != null && w.Loss <= 4 && w.Refused <= 9 && w.Jitter < 80;

        static List<Lane> Order(char kind)
        {
            var all = _lanes; var main = Main(); if (main == null) return new List<Lane>(); if (_mode == "main") return new List<Lane> { main };
            var ok = all.Where(Alive).ToList(); if (ok.Count == 0) ok = all.ToList(); IEnumerable<Lane> best;
            if (kind == 't' || kind == 's' && _mode != "both") { var s = Steady(); best = ok.OrderBy(l => l == s ? 0 : 1); }
            else if (kind == 's')
            {
                // long answers and big uploads (Claude and the like): the steadier card first. When it is busy, the next one takes the
                // other card, if that is healthy too: several of them at once would only wait for each other
                var s = Steady(); best = ok.OrderBy(l => l == s || Healthy(l) ? l.Active + .3 * l.Conns.Keys.Count(c => c.Calm) + (l == s ? 0 : .5) : 999);
            }
            else if (_mode == "backup" || kind == 'd' && !_direct) best = ok.OrderBy(l => l == main ? 0 : 1);
            else
            {
                // the card that is least busy for its size gets the next connection; one big download alone takes the fastest card
                double top = Math.Max(1, all.Max(l => kind == 'u' ? l.TopUp : l.TopDown));
                double Size(Lane l) { if (_share[0] > 0) return l == main ? _share[0] : _share[1]; var t = kind == 'u' ? l.TopUp : l.TopDown; return t <= 0 ? .5 : Math.Max(.05, t / top); }
                best = ok.OrderBy(l => (l.Active + 1) / Size(l)).ThenBy(l => l == main ? 0 : 1);
            }
            return best.Concat(all.Where(l => !ok.Contains(l))).ToList();
        }

        static async Task<(Socket, Lane)> Dial(IPAddress ip, int port, char kind)
        {
            var order = Order(kind); if (order.Count == 0) throw new SocketException(10051);
            var runs = new List<(Task<Socket> t, Lane l, long at)>(); int next = 0; Exception last = null; long end = Now + 12000;
            while (Now < end)
            {
                if (next < order.Count) { var l = order[next++]; Interlocked.Increment(ref l.Dialing); var t = One(l, ip, port); _ = t.ContinueWith(_ => Interlocked.Decrement(ref l.Dialing), TaskContinuationOptions.ExecuteSynchronously); runs.Add((t, l, Now)); }
                else if (runs.Count == 0) break;
                var head = runs[runs.Count - 1].l; int wait = next < order.Count ? (int)Math.Max(300, Math.Min(1200, head.Rtt < 0 ? 700 : head.Rtt * 2.5)) : (int)(end - Now);
                var clock = Task.Delay(Math.Max(1, wait));
                while (runs.Count > 0)
                {
                    var any = await Task.WhenAny(runs.Select(r => (Task)r.t).Concat(new[] { clock })).ConfigureAwait(false); if (any == clock) break;
                    var done = runs.First(r => r.t == any); runs.Remove(done);
                    if (done.t.Status == TaskStatus.RanToCompletion) { done.l.Works(Now - done.at); foreach (var r in runs) { if (r.at < done.at) r.l.Failed(); Leave(r.t, r.l, r.at); } return (done.t.Result, done.l); }
                    last = done.t.Exception?.InnerException; done.l.Failed(); if (next < order.Count) break; // try the next card at once
                }
            }
            foreach (var r in runs) { r.l.Failed(); Leave(r.t, null, 0); }
            throw last ?? new SocketException(10060);
        }
        /// <summary>A slower card's attempt goes on in the background only to learn whether it works at all.</summary>
        static void Leave(Task<Socket> t, Lane l, long at) => t.ContinueWith(x => { if (x.Status == TaskStatus.RanToCompletion) { l?.Works(Now - at); x.Result.Dispose(); } else { _ = x.Exception; l?.Failed(); } }, TaskScheduler.Default);
        static async Task<Socket> One(Lane l, IPAddress ip, int port)
        {
            var s = new Socket(ip.AddressFamily, SocketType.Stream, ProtocolType.Tcp) { NoDelay = true };
            try
            {
                Links.Pin(s, l.Index); if (ip.AddressFamily == AddressFamily.InterNetwork) s.Bind(new IPEndPoint(l.Ip, 0));
                var c = Task.Factory.FromAsync(s.BeginConnect(ip, port, null, null), s.EndConnect); if (await Task.WhenAny(c, Task.Delay(8000)).ConfigureAwait(false) != c) { _ = c.ContinueWith(t => t.Exception); throw new SocketException(10060); }
                await c.ConfigureAwait(false); return s;
            }
            catch { s.Dispose(); throw; }
        }

        // ---------- the SOCKS port ----------
        static async Task Accept(TcpListener t)
        {
            while (true)
            {
                Socket s; try { s = await t.AcceptSocketAsync().ConfigureAwait(false); } catch (Exception) { if (_listen != t) return; await Task.Delay(50).ConfigureAwait(false); continue; }
                _ = Task.Run(() => Serve(s));
            }
        }
        static readonly ArraySegment<byte> Nothing = new ArraySegment<byte>(new byte[1], 0, 0);
        /// <summary>
        /// Memory for data on its way. A connection that waits has none of it: hundreds of them are open all day, and with a buffer
        /// each, nailed down for Windows, the memory of the program broke into pieces and grew to a gigabyte. The pieces come from
        /// big blocks that never move.
        /// </summary>
        static class Buffers
        {
            public const int Size = 32768; static readonly ConcurrentBag<ArraySegment<byte>> Free = new ConcurrentBag<ArraySegment<byte>>();
            public static ArraySegment<byte> Rent() { if (Free.TryTake(out var b)) return b; var block = new byte[16 * Size]; for (int i = 1; i < 16; i++) Free.Add(new ArraySegment<byte>(block, i * Size, Size)); return new ArraySegment<byte>(block, 0, Size); }
            public static void Return(ArraySegment<byte> b) => Free.Add(b);
        }
        static async Task Read(Socket s, byte[] b, int at, int n) { while (n > 0) { int k = await s.ReceiveAsync(new ArraySegment<byte>(b, at, n), SocketFlags.None).ConfigureAwait(false); if (k <= 0) throw new SocketException(10054); at += k; n -= k; } }
        static async Task Write(Socket s, byte[] b, int at, int n) { while (n > 0) { int k = await s.SendAsync(new ArraySegment<byte>(b, at, n), SocketFlags.None).ConfigureAwait(false); at += k; n -= k; } }

        static async Task Serve(Socket s)
        {
            Conn c = null; Lane lane = null;
            try
            {
                s.NoDelay = true; var b = new byte[600];
                await Read(s, b, 0, 2); int m = b[1]; await Read(s, b, 0, m); if (Array.IndexOf(b, (byte)2, 0, m) < 0) { await Write(s, new byte[] { 5, 255 }, 0, 2); return; }
                await Write(s, new byte[] { 5, 2 }, 0, 2); await Read(s, b, 0, 2); int ul = b[1]; await Read(s, b, 0, ul + 1); var user = Encoding.ASCII.GetString(b, 0, ul); int pl = b[ul]; await Read(s, b, 0, pl);
                bool good = Encoding.ASCII.GetString(b, 0, pl) == _pass && user.Length == 1 && Kinds.Contains(user); await Write(s, new byte[] { 1, (byte)(good ? 0 : 1) }, 0, 2); if (!good) return;
                await Read(s, b, 0, 4); int cmd = b[1]; var (ip, host) = await Address(s, b, b[3]); await Read(s, b, 0, 2); int port = b[0] << 8 | b[1];
                if (cmd == 3) { await Datagrams(s); return; }
                if (cmd != 1) { await Write(s, new byte[] { 5, 7, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10); return; }
                if (ip == null) { var look = Dns.GetHostAddressesAsync(host); if (await Task.WhenAny(look, Task.Delay(5000)) == look) ip = (await look).OrderBy(x => x.AddressFamily == AddressFamily.InterNetwork ? 0 : 1).FirstOrDefault(); }
                Socket o; try { if (ip == null) throw new SocketException(11001); (o, lane) = await Dial(ip, port, user[0]).ConfigureAwait(false); }
                catch (Exception e) { await Write(s, new byte[] { 5, (byte)(e is SocketException x && x.SocketErrorCode == SocketError.ConnectionRefused ? 5 : 4), 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10); return; }
                c = new Conn { A = s, B = o, LastBig = user[0] == 's' ? 0 : Now, Test = user[0] == 't', Calm = user[0] == 's' }; lane.Conns[c] = 1; Interlocked.Increment(ref lane.Open);
                bool pace = _pace && !c.Test; // a speed test has to see what the line can do
                if (pace) { s.ReceiveBufferSize = 32768; o.SendBufferSize = 0; o.ReceiveBufferSize = (int)Math.Max(393216, Math.Min(8e6, lane.TopDown * .4)); } // short queues, or calls would wait behind an upload inside this PC
                await Write(s, new byte[] { 5, 0, 0, 1, 0, 0, 0, 0, 0, 0 }, 0, 10);
                await Task.WhenAll(pace ? Upload(c, s, o, lane) : Pump(c, s, o, lane, true), Pump(c, o, s, lane, false)).ConfigureAwait(false);
            }
            catch (Exception) { /* one side went away */ }
            finally { if (c != null) { c.Close(); lane.Conns.TryRemove(c, out _); Interlocked.Decrement(ref lane.Open); } else s.Dispose(); }
        }

        static async Task<(IPAddress, string)> Address(Socket s, byte[] b, int type)
        {
            if (type == 1) { await Read(s, b, 0, 4); return (new IPAddress(b.Take(4).ToArray()), null); }
            if (type == 4) { await Read(s, b, 0, 16); return (new IPAddress(b.Take(16).ToArray()), null); }
            await Read(s, b, 0, 1); int n = b[0]; await Read(s, b, 0, n); var h = Encoding.ASCII.GetString(b, 0, n); return IPAddress.TryParse(h, out var ip) ? (ip, h) : ((IPAddress)null, h);
        }

        static async Task Pump(Conn c, Socket from, Socket to, Lane l, bool up)
        {
            long window = Now, moved = 0;
            try
            {
                while (true)
                {
                    if (from.Available == 0) await from.ReceiveAsync(Nothing, SocketFlags.None).ConfigureAwait(false); // comes back when there is something, or when it is over
                    var b = Buffers.Rent();
                    try
                    {
                        int n = from.Receive(b.Array, b.Offset, up ? 16384 : Buffers.Size, SocketFlags.None); if (n <= 0) break;
                        long now = Now; if (now - window > 1000) { moved = moved >> (int)Math.Min(20, (now - window) / 1000); window = now; } moved += n; if (moved > 40000) c.LastBig = now;
                        if (up) Interlocked.Add(ref l.Up, n); else { Interlocked.Add(ref l.Down, n); l.Heard = now; }
                        if (!up && !c.Test) { var t = l.PaceDown.Take(n, moved < 24000); if (!t.IsCompleted) await t.ConfigureAwait(false); } // little data lately: goes first
                        await Write(to, b.Array, b.Offset, n).ConfigureAwait(false);
                    }
                    finally { Buffers.Return(b); }
                }
                if (c.Test && up) c.Close(); // a test that is over: what is still on its way is only in the way
                else try { to.Shutdown(SocketShutdown.Send); } catch { }
            }
            catch (Exception) { c.Close(); }
        }

        /// <summary>Uploads with a short queue. The socket has no send buffer, so a send ends when the data has arrived at the other side.</summary>
        static async Task Upload(Conn c, Socket from, Socket to, Lane l)
        {
            long window = Now, moved = 0; var sends = new List<Task>();
            try
            {
                while (true)
                {
                    if (from.Available == 0) await from.ReceiveAsync(Nothing, SocketFlags.None).ConfigureAwait(false);
                    var b = Buffers.Rent(); int n; try { n = from.Receive(b.Array, b.Offset, (int)Math.Max(1400, Math.Min(16384, l.Out.Size / 4)), SocketFlags.None); } catch { Buffers.Return(b); throw; } if (n <= 0) { Buffers.Return(b); break; }
                    long now = Now; if (now - window > 1000) { moved = moved >> (int)Math.Min(20, (now - window) / 1000); window = now; } moved += n; if (moved > 40000) c.LastBig = now;
                    var t = l.Out.Enter(n, moved < 24000); if (!t.IsCompleted) await t.ConfigureAwait(false);
                    long at = Stopwatch.GetTimestamp(); Task<int> x; try { x = to.SendAsync(new ArraySegment<byte>(b.Array, b.Offset, n), SocketFlags.None); } catch { Buffers.Return(b); throw; }
                    sends.RemoveAll(z => z.IsCompleted);
                    sends.Add(x.ContinueWith(z => { Buffers.Return(b); bool ok = z.Status == TaskStatus.RanToCompletion; l.Out.Leave(n, (Stopwatch.GetTimestamp() - at) * 1000.0 / Stopwatch.Frequency, ok); if (ok) Interlocked.Add(ref l.Up, n); else { _ = z.Exception; c.Close(); } }, TaskContinuationOptions.ExecuteSynchronously));
                }
                try { to.Shutdown(SocketShutdown.Send); } catch { }
            }
            catch (Exception) { c.Close(); }
            await Task.WhenAll(sends).ConfigureAwait(false);
        }

        /// <summary>One program's UDP packets, as long as there are any.</summary>
        sealed class Flow
        {
            public Socket Ctl, Inner; public EndPoint Client; public volatile bool Ended; public long Last = Now; public bool Answered, Short; public readonly ConcurrentDictionary<(Lane, bool), Socket> Outs = new ConcurrentDictionary<(Lane, bool), Socket>();
            /// <summary>tell: a packet that makes no sense lets the engine end its side at once. It would wait for minutes otherwise, with a port in use.</summary>
            public void End(bool tell) { if (Ended) return; Ended = true; Flows.TryRemove(this, out _); if (tell && Client != null) try { Inner.SendTo(new byte[1], Client); } catch { } Inner.Close(); foreach (var o in Outs.Values) o.Close(); try { Ctl.Close(); } catch { } }
        }
        static readonly ConcurrentDictionary<Flow, byte> Flows = new ConcurrentDictionary<Flow, byte>();
        public static int UdpFlows => Flows.Count; static int _flowIdle = 150000;
        /// <summary>Ports where a program asks one question and gets one answer: names, time, "who is there?".</summary>
        static bool OneAnswer(int port) => port == 53 || port == 123 || port == 137 || port == 138 || port == 1900 || port == 3702 || port == 5353 || port == 5355;
        /// <summary>Ends the flows nobody uses any more. Every one of them keeps ports in use, and Windows has 16 thousand of them for all programs.</summary>
        static void SweepFlows()
        {
            long now = Now; bool many = Flows.Count > 800; foreach (var f in Flows.Keys) { long idle = now - Interlocked.Read(ref f.Last); if (idle > (f.Short ? 12000 : many ? 20000 : f.Answered ? _flowIdle : 60000)) f.End(true); }
        }

        /// <summary>UDP (calls, games): packets go out on the steady card, and move to another one when that changes.</summary>
        static async Task Datagrams(Socket ctl)
        {
            using (var inner = new Socket(AddressFamily.InterNetwork, SocketType.Dgram, ProtocolType.Udp))
            {
                inner.Bind(new IPEndPoint(IPAddress.Loopback, 0)); Quiet(inner); var f = new Flow { Ctl = ctl, Inner = inner }; Flows[f] = 1;
                int p = ((IPEndPoint)inner.LocalEndPoint).Port; await Write(ctl, new byte[] { 5, 0, 0, 1, 127, 0, 0, 1, (byte)(p >> 8), (byte)p }, 0, 10);
                async Task Back(Socket o, Lane l)
                {
                    var b = new byte[9248]; EndPoint any = new IPEndPoint(o.AddressFamily == AddressFamily.InterNetwork ? IPAddress.Any : IPAddress.IPv6Any, 0);
                    while (!f.Ended) try
                        {
                            var r = await o.ReceiveFromAsync(new ArraySegment<byte>(b, 32, b.Length - 32), SocketFlags.None, any).ConfigureAwait(false); Interlocked.Add(ref l.Down, r.ReceivedBytes); l.Heard = Now; Interlocked.Exchange(ref f.Last, Now); f.Answered = true;
                            var from = (IPEndPoint)r.RemoteEndPoint; var a = from.Address.GetAddressBytes(); int h = 4 + a.Length + 2, at = 32 - h; b[at] = b[at + 1] = b[at + 2] = 0; b[at + 3] = (byte)(a.Length == 4 ? 1 : 4); Buffer.BlockCopy(a, 0, b, at + 4, a.Length); b[30] = (byte)(from.Port >> 8); b[31] = (byte)from.Port;
                            if (f.Client != null) await inner.SendToAsync(new ArraySegment<byte>(b, at, h + r.ReceivedBytes), SocketFlags.None, f.Client).ConfigureAwait(false);
                        }
                        catch (SocketException) { if (f.Ended) return; } catch (ObjectDisposedException) { return; }
                }
                _ = Task.Run(async () => { try { var x = new byte[1]; await ctl.ReceiveAsync(new ArraySegment<byte>(x), SocketFlags.None).ConfigureAwait(false); } catch { } f.End(false); });
                var buf = new byte[9248]; EndPoint anyone = new IPEndPoint(IPAddress.Any, 0);
                while (!f.Ended) try
                    {
                        var r = await inner.ReceiveFromAsync(new ArraySegment<byte>(buf), SocketFlags.None, anyone).ConfigureAwait(false); f.Client = r.RemoteEndPoint; if (r.ReceivedBytes < 10 || buf[2] != 0) continue; Interlocked.Exchange(ref f.Last, Now);
                        IPAddress ip; int h; if (buf[3] == 1) { ip = new IPAddress(new[] { buf[4], buf[5], buf[6], buf[7] }); h = 10; } else if (buf[3] == 4 && r.ReceivedBytes > 22) { var a = new byte[16]; Buffer.BlockCopy(buf, 4, a, 0, 16); ip = new IPAddress(a); h = 22; } else continue;
                        var l = Order('s').FirstOrDefault(); if (l == null) continue; bool v6 = h == 22; int port = buf[h - 2] << 8 | buf[h - 1]; f.Short = OneAnswer(port);
                        if (!f.Outs.TryGetValue((l, v6), out var o)) { o = new Socket(ip.AddressFamily, SocketType.Dgram, ProtocolType.Udp); Quiet(o); Links.Pin(o, l.Index); o.Bind(new IPEndPoint(v6 ? IPAddress.IPv6Any : l.Ip, 0)); f.Outs[(l, v6)] = o; if (f.Ended) o.Close(); var mine = o; _ = Task.Run(() => Back(mine, l)); }
                        int n = r.ReceivedBytes - h; Interlocked.Add(ref l.Up, n); await o.SendToAsync(new ArraySegment<byte>(buf, h, n), SocketFlags.None, new IPEndPoint(ip, port)).ConfigureAwait(false);
                    }
                    catch (SocketException) { if (f.Ended) return; } catch (ObjectDisposedException) { return; }
            }
        }
        /// <summary>Windows reports "port unreachable" on the next receive of a UDP socket; that must not end the loop.</summary>
        static void Quiet(Socket s) { try { s.IOControl(-1744830452, new byte[4], null); } catch { } }

        // ---------- keeping the ping low ----------
        /// <summary>Twice a second: how fast each card is, and whether the ping grows because of our own traffic.</summary>
        static void Control()
        {
            long now = Now; double s = Math.Max(.05, (now - _last) / 1000.0); _last = now; var lanes = _lanes; PickSteady(); if (now - _swept > 3000) { _swept = now; SweepFlows(); }
            foreach (var l in lanes)
            {
                l.Measure(s); if (!_pace) continue; l.Tick++;
                bool down = l.DownRate > Math.Max(60000, l.TopDown * .4) || l.PaceDown.Busy; if (down) l.HoldDown.See(l.DownRate); else l.HoldDown.Idle(l.PaceDown);
                if (down || l.Tick % 12 == 0 || l.Base < 0) Probe(l, down);
            }
        }
        static void Probe(Lane l, bool down) => Task.Run(() =>
        {
            long asked = Now; var e = Links.Ping(l.Ip, l.Tick % 2 == 0 ? IPAddress.Parse("1.1.1.1") : IPAddress.Parse("8.8.8.8"), 1500); double ms = e.Ok ? e.Ms : 1500;
            if (!down) { if (e.Ok) l.Base = l.Base < 0 ? ms : Math.Min(l.Base * 1.05 + 1, ms * .5 + l.Base * .5); return; }
            if (l.Base < 0) { if (e.Ok) l.Base = ms; return; }
            l.HoldDown.Step(l.PaceDown, ms - l.Base - l.Out.Delay, Math.Max(140, l.Base), 40000, asked);
        });
    }
}
