using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// One connection through a test port to a test server on the internet, kept open from one request to the next, so a ping
    /// measures the way and not the handshake. Plain HTTP on purpose: with fifty servers at once the encryption of every single
    /// request would measure this PC. (The way to the VPN server is encrypted as always, and what travels is random test data.)
    /// </summary>
    sealed class TestPipe : IDisposable
    {
        const string Main = "speed.cloudflare.com", Spare = "cachefly.cachefly.net"; // the spare one is for downloads when the first says "too many requests"
        static readonly Lazy<byte[]> Noise = new Lazy<byte[]>(() => { var b = new byte[4 * 1024 * 1024]; new Random().NextBytes(b); return b; });

        readonly TcpClient _tcp = new TcpClient { NoDelay = true };
        readonly byte[] _b = new byte[32 * 1024];
        NetworkStream _s; int _at, _end; long _left; string _host = Main; readonly int _socks;
        public bool Closed { get; private set; }

        public TestPipe(int socksPort) { _socks = socksPort; }
        public void Dispose() { Closed = true; try { _tcp.LingerState = new LingerOption(true, 0); } catch { } try { _tcp.Close(); } catch { } } // at once: nothing that is still queued matters any more

        /// <summary>Closes the connection when time is up or the test is stopped; whatever waits for it ends with an error.</summary>
        IDisposable Limit(int ms, CancellationToken ct)
        {
            var t = new Timer(_ => Dispose(), null, ms, Timeout.Infinite); var r = ct.Register(Dispose);
            return new Undo(() => { t.Dispose(); r.Dispose(); });
        }
        sealed class Undo : IDisposable { Action _a; public Undo(Action a) { _a = a; } public void Dispose() { _a?.Invoke(); _a = null; } }

        async Task Open(string host)
        {
            await _tcp.ConnectAsync(IPAddress.Loopback, _socks).ConfigureAwait(false);
            _s = _tcp.GetStream(); _host = host;
            await _s.WriteAsync(new byte[] { 5, 1, 0 }, 0, 3).ConfigureAwait(false); await Need(2).ConfigureAwait(false); if (_b[_at + 1] != 0) throw new IOException("The test port refused"); _at += 2;
            var h = Encoding.ASCII.GetBytes(host); var q = new byte[] { 5, 1, 0, 3, (byte)h.Length }.Concat(h).Concat(new byte[] { 0, 80 }).ToArray();
            await _s.WriteAsync(q, 0, q.Length).ConfigureAwait(false); await Need(10).ConfigureAwait(false); if (_b[_at + 1] != 0) throw new IOException("The server refused"); _at += 10;
        }
        Task Ready() => _s == null ? Open(Main) : Task.CompletedTask;
        async Task Need(int n)
        {
            while (_end - _at < n)
            {
                if (_at == _end) _at = _end = 0;
                int k = await _s.ReadAsync(_b, _end, _b.Length - _end).ConfigureAwait(false); if (k <= 0) throw new IOException("The connection was closed"); _end += k;
            }
        }

        /// <summary>Reads the head of an answer and returns its status; what follows is _left bytes long (-1: in chunks).</summary>
        async Task<int> Head()
        {
            int seen = 0;
            while (true)
            {
                for (int i = _at + Math.Max(0, seen - 3); i + 3 < _end; i++)
                    if (_b[i] == 13 && _b[i + 1] == 10 && _b[i + 2] == 13 && _b[i + 3] == 10)
                    {
                        var lines = Encoding.ASCII.GetString(_b, _at, i - _at).Split(new[] { "\r\n" }, StringSplitOptions.None); _at = i + 4; _left = 0;
                        foreach (var l in lines.Skip(1))
                        {
                            if (l.StartsWith("Content-Length:", StringComparison.OrdinalIgnoreCase)) long.TryParse(l.Substring(15).Trim(), out _left);
                            else if (l.StartsWith("Transfer-Encoding:", StringComparison.OrdinalIgnoreCase) && l.IndexOf("chunked", StringComparison.OrdinalIgnoreCase) > 0) { _left = -1; break; }
                        }
                        var p = lines[0].Split(' '); return p.Length > 1 && int.TryParse(p[1], out int s) ? s : 0;
                    }
                seen = _end - _at; if (seen > 16000) throw new IOException("Unexpected answer"); await Need(seen + 1).ConfigureAwait(false);
            }
        }
        /// <summary>Reads the rest of a short answer, so the connection is ready for the next request.</summary>
        async Task Rest()
        {
            if (_left >= 0) { while (_left > 0) { if (_at == _end) await Need(1).ConfigureAwait(false); int n = (int)Math.Min(_left, _end - _at); _at += n; _left -= n; } return; }
            while (true)
            {
                int e; while ((e = Array.IndexOf(_b, (byte)10, _at, _end - _at)) < 0) await Need(_end - _at + 1).ConfigureAwait(false);
                int n = Convert.ToInt32(Encoding.ASCII.GetString(_b, _at, e - _at).Split(';')[0].Trim(), 16) + 2; _at = e + 1;
                bool last = n == 2; while (n > 0) { if (_at == _end) await Need(1).ConfigureAwait(false); int k = Math.Min(n, _end - _at); _at += k; n -= k; } if (last) return;
            }
        }
        Task Ask(string line, string more = "") { var q = Encoding.ASCII.GetBytes($"{line} HTTP/1.1\r\nHost: {_host}\r\nUser-Agent: Mozilla/5.0 (Windows NT 10.0; Win64; x64)\r\nAccept: */*\r\n{more}\r\n"); return _s.WriteAsync(q, 0, q.Length); }

        /// <summary>One small question and its answer, in ms. The first one opens the connection and takes longer.</summary>
        public async Task<double> Ping(int timeoutMs, CancellationToken ct)
        {
            using (Limit(timeoutMs, ct))
            {
                var sw = Stopwatch.StartNew(); await Ready().ConfigureAwait(false);
                await Ask("GET /__down?bytes=0").ConfigureAwait(false); await Head().ConfigureAwait(false); await Rest().ConfigureAwait(false); return sw.Elapsed.TotalMilliseconds;
            }
        }

        /// <summary>Sends this many bytes; done when the test server has said that all of them arrived.</summary>
        public async Task Post(int size, int timeoutMs, CancellationToken ct)
        {
            using (Limit(timeoutMs, ct))
            {
                await Ready().ConfigureAwait(false); await Ask("POST /__up", $"Content-Type: application/octet-stream\r\nContent-Length: {size}\r\n").ConfigureAwait(false);
                for (int sent = 0; sent < size;) { int n = Math.Min(64 * 1024, size - sent), from = sent % (Noise.Value.Length - 64 * 1024); await _s.WriteAsync(Noise.Value, from, n).ConfigureAwait(false); sent += n; }
                int status = await Head().ConfigureAwait(false); await Rest().ConfigureAwait(false); if (status != 200) throw new IOException(status == 429 ? "The test server is busy" : "Status " + status);
            }
        }

        /// <summary>Receives until time is up; got is called with every piece.</summary>
        public async Task Get(int ms, Action<int> got, CancellationToken ct)
        {
            using (Limit(ms, ct))
                try
                {
                    await Ready().ConfigureAwait(false);
                    while (true)
                    {
                        await Ask(_host == Main ? "GET /__down?bytes=50000000" : "GET /50mb.test").ConfigureAwait(false); int status = await Head().ConfigureAwait(false);
                        if (status != 200) { if (_host != Main) throw new IOException("Status " + status); Dispose(); using (var p = new TestPipe(_socks)) using (p.Limit(ms, ct)) { await p.Open(Spare).ConfigureAwait(false); await p.Get(ms, got, ct).ConfigureAwait(false); } return; }
                        if (_end > _at) { got((int)Math.Min(_left, _end - _at)); _left -= _end - _at; _at = _end = 0; }
                        while (_left > 0) { int n = await _s.ReadAsync(_b, 0, _b.Length).ConfigureAwait(false); if (n <= 0) return; got(n); _left -= n; }
                    }
                }
                catch (Exception) when (Closed) { } // time is up
        }
    }

    /// <summary>
    /// Tests many servers together, in steps that don't spoil each other: everybody connects; then pings and voice packets, which are
    /// small enough for all at once; then uploads, as many together as the line can carry; then downloads. Alone() measures one
    /// server with the whole line for itself.
    /// </summary>
    sealed class Crowd
    {
        sealed class One { public string Id; public int Socks; public TestPipe Pipe; public double Base, Live = -1; public readonly HashSet<string> Now = new HashSet<string>(); public readonly Dictionary<string, object> R = new Dictionary<string, object>(); public void Set(string k, object v) { lock (R) R[k] = v; } public void Drop(string k) { lock (R) R.Remove(k); } public void Busy(string k, bool on) { lock (R) if (on) Now.Add(k); else Now.Remove(k); } }

        readonly List<One> _all; readonly CancellationToken _ct; readonly Dictionary<string, object> _line = new Dictionary<string, object>();
        string _stage = ""; int _done, _of; double _work = 1, _worked, _slowest;

        public Crowd(IEnumerable<KeyValuePair<string, int>> idsAndPorts, CancellationToken ct) { _all = idsAndPorts.Select(x => new One { Id = x.Key, Socks = x.Value }).ToList(); _ct = ct; }

        /// <summary>What is known at this moment, for the window.</summary>
        public Dictionary<string, object> State()
        {
            var servers = new Dictionary<string, object>();
            foreach (var x in _all) lock (x.R) servers[x.Id] = new Dictionary<string, object> { ["r"] = new Dictionary<string, object>(x.R), ["now"] = x.Now.ToArray(), ["live"] = x.Live < 0 ? null : (object)Math.Round(x.Live, 2) };
            lock (_line) return new Dictionary<string, object> { ["stage"] = _stage, ["done"] = _done, ["of"] = _of, ["part"] = Math.Min(1, _worked / _work), ["line"] = new Dictionary<string, object>(_line), ["servers"] = servers };
        }

        void Begin(string stage, int of) { _stage = stage; _done = 0; _of = of; }
        /// <summary>Does the same with each of these servers, `many` at any moment.</summary>
        async Task Each(List<One> list, int many, string kind, double cost, Func<One, Task> fn)
        {
            int next = -1;
            await Task.WhenAll(Enumerable.Range(0, Math.Min(many, list.Count)).Select(async _ =>
            {
                for (int i; (i = Interlocked.Increment(ref next)) < list.Count && !_ct.IsCancellationRequested;)
                {
                    var x = list[i]; x.Busy(kind, true);
                    try { await fn(x).ConfigureAwait(false); } finally { x.Busy(kind, false); if (kind != "voice") x.Live = -1; Interlocked.Increment(ref _done); lock (_line) _worked += cost; }
                }
            })).ConfigureAwait(false);
        }
        static string Why(Exception e, string quiet) => e is SocketException || e is IOException || e is ObjectDisposedException || e is InvalidOperationException ? (e is IOException && e.InnerException == null ? e.Message : quiet) : e.Message;

        public async Task Run(HashSet<string> kinds, int at)
        {
            bool voice = kinds.Contains("voice"), sendUp = kinds.Contains("up"), down = kinds.Contains("down"); int many = at <= 0 ? _all.Count : at, light = Math.Max(many, Math.Min(8, _all.Count));
            _work = _all.Count * (2 + 2 + (voice ? 1 : 0) + (sendUp ? 3 : 0) + (down ? 2 : 0));

            Begin("Connecting", _all.Count); await Hellos(_all, light, 2).ConfigureAwait(false);
            var ok = _all.Where(x => x.Pipe != null).ToList(); var quiet = _all.Where(x => x.Pipe == null).ToList(); bool again = quiet.Count > 0 && ok.Count > 0;
            _work = Math.Max(1, _all.Count * 2 + ok.Count * (2 + (voice ? 1 : 0) + (sendUp ? 3 : 0) + (down ? 2 : 0))); _worked = _all.Count * 2;

            Task Look(List<One> l) => Task.WhenAll(Each(l, light, "ping", 2, Pings), voice ? Each(l, light, "voice", 1, x => Voice(x, l.Count)) : Task.CompletedTask);
            Begin(voice ? "Ping and calls" : "Ping", ok.Count * (voice ? 2 : 1));
            // nobody is called dead after one try: when everybody talks at once, somebody is overheard
            await Task.WhenAll(Look(ok), again ? Hellos(quiet, Math.Min(light, 20), 0, (int)Math.Max(3000, Math.Min(9000, _slowest * 3))) : Task.CompletedTask).ConfigureAwait(false);
            var late = quiet.Where(x => x.Pipe != null).ToList(); if (late.Count > 0 && !_ct.IsCancellationRequested) { ok.AddRange(late); Begin("Ping and calls", late.Count); await Look(late).ConfigureAwait(false); }
            ok = ok.OrderBy(x => x.Base).ToList();

            if (sendUp && at != 1)
            {
                // a home line has little room upwards: a few start, and what they reach together says how many fit
                Begin("Upload", ok.Count); var rest = new Queue<One>(ok); int g = Math.Min(many, 8); double best = 0; var budget = Stopwatch.StartNew();
                while (rest.Count > 0 && !_ct.IsCancellationRequested)
                {
                    // on a very slow line that would take minutes: then more of them share it
                    int rounds = Math.Max(1, (int)((22 - budget.Elapsed.TotalSeconds) / 3.6)); g = Math.Min(many, Math.Max(g, (rest.Count + rounds - 1) / rounds));
                    var part = new List<One>(); while (part.Count < g && rest.Count > 0) part.Add(rest.Dequeue());
                    var clock = Stopwatch.StartNew(); long sent = 0; await Each(part, part.Count, "up", 3, x => Up(x, clock, 2.6, n => Interlocked.Add(ref sent, n))).ConfigureAwait(false);
                    double rate = sent / Math.Max(1, clock.Elapsed.TotalSeconds); best = Math.Max(best, rate); lock (_line) _line["up"] = Math.Round(best * 8 / 1e6, 2);
                    g = Math.Max(4, Math.Min(many, (int)(rate / 14000)));
                }
            }
            if (down && at != 1)
            {
                Begin("Download", ok.Count); long best = 0;
                for (int i = 0; i < ok.Count && !_ct.IsCancellationRequested; i += many)
                {
                    var part = ok.Skip(i).Take(many).ToList(); long all = 0; var clock = Stopwatch.StartNew();
                    await Each(part, part.Count, "down", 2, x => Down(x, clock, 4.5, n => { if (clock.ElapsedMilliseconds > 1500) Interlocked.Add(ref all, n); })).ConfigureAwait(false);
                    best = Math.Max(best, (long)(all / Math.Max(1, clock.Elapsed.TotalSeconds - 1.5))); lock (_line) _line["down"] = Math.Round(best * 8 / 1e6, 2);
                }
            }
            foreach (var x in _all) x.Pipe?.Dispose();
        }

        /// <summary>
        /// Everybody opens a connection. Waiting ends when the answers dry up: three times as long as the latest one took,
        /// at least three seconds, at most nine. So a few dead servers don't hold up the others.
        /// </summary>
        async Task Hellos(List<One> list, int many, double cost, int most = 9000)
        {
            using (var late = CancellationTokenSource.CreateLinkedTokenSource(_ct))
            {
                var clock = Stopwatch.StartNew(); int got = 0;
                await Each(list, many, "ping", cost, async x =>
                {
                    var p = new TestPipe(x.Socks);
                    try
                    {
                        x.Base = await p.Ping(most, late.Token).ConfigureAwait(false); x.Pipe = p; x.Drop("error"); lock (_line) _slowest = Math.Max(_slowest, x.Base);
                        if (many >= list.Count && Interlocked.Increment(ref got) >= Math.Max(3, list.Count / 4)) late.CancelAfter((int)Math.Max(0, Math.Max(3000, clock.ElapsedMilliseconds * 3) - clock.ElapsedMilliseconds));
                    }
                    catch (Exception e) { p.Dispose(); if (!_ct.IsCancellationRequested) x.Set("error", Why(e, "No answer")); }
                }).ConfigureAwait(false);
            }
        }

        /// <summary>The connection of this server, opened again if it was closed.</summary>
        async Task<TestPipe> Pipe(One x)
        {
            if (x.Pipe != null && !x.Pipe.Closed) return x.Pipe;
            var p = new TestPipe(x.Socks); try { await p.Ping(9000, _ct).ConfigureAwait(false); return x.Pipe = p; } catch { p.Dispose(); throw; }
        }

        async Task Pings(One x)
        {
            var t = new List<double>();
            await Task.Delay(new Random(x.Socks).Next(350)).ConfigureAwait(false); // not all in the same millisecond
            var clock = Stopwatch.StartNew();
            for (int i = 0; i < 6 && !_ct.IsCancellationRequested && clock.ElapsedMilliseconds < (t.Count > 0 ? 7000 : 12000); i++)
                try { t.Add(await (await Pipe(x).ConfigureAwait(false)).Ping(5000, _ct).ConfigureAwait(false)); x.Live = Math.Round(t.Min()); } catch (Exception) { if (i > 1 && t.Count == 0) break; }
            if (t.Count == 0) { if (!_ct.IsCancellationRequested) x.Set("error", "No answer"); return; }
            var s = t.OrderBy(v => v).ToList(); x.Base = s[0];
            x.Set("ping", new Dictionary<string, object> { ["ms"] = (int)Math.Round(s[0]), ["avg"] = (int)Math.Round(s[s.Count / 2]), ["jitter"] = (int)(t.Count > 1 ? t.Zip(t.Skip(1), (a, b) => Math.Abs(a - b)).Average() : 0) });
        }

        async Task Voice(One x, int together)
        {
            try { x.Set("voice", await Bench.UdpPing(x.Socks, "1.1.1.1", 12, 1500, _ct, Math.Max(80, Math.Min(300, together * 5))).ConfigureAwait(false)); }
            catch (Exception e) { if (!_ct.IsCancellationRequested) x.Set("voiceError", Why(e, "No UDP answers")); }
        }

        /// <summary>Sends pieces that grow or shrink until one takes about two thirds of a second; every piece counts when its arrival is confirmed.</summary>
        async Task Up(One x, Stopwatch clock, double seconds, Action<int> sent)
        {
            long all = 0; double last = 0; int piece = 16 * 1024; string error = null; double start = clock.Elapsed.TotalSeconds;
            for (int tries = 0; clock.Elapsed.TotalSeconds < seconds && !_ct.IsCancellationRequested && tries < 3;)
                try
                {
                    var p = await Pipe(x).ConfigureAwait(false); double t0 = clock.Elapsed.TotalSeconds; if (all == 0) start = t0; await p.Post(piece, (int)((seconds + 3 - t0) * 1000), _ct).ConfigureAwait(false);
                    double t = clock.Elapsed.TotalSeconds; all += piece; last = t; sent(piece); x.Live = all * 8 / (t - start) / 1e6; piece = Math.Min(512 * 1024, Step(piece, t - t0 - x.Base / 1000));
                }
                catch (Exception e) { error = Why(e, "Too slow"); tries++; piece = 8 * 1024; }
            if (all > 0) x.Set("up", Speed(all, last - start - x.Base / 1000, true)); else if (!_ct.IsCancellationRequested) x.Set("upError", error ?? "Too slow");
        }
        static int Step(int piece, double took) => (int)Math.Max(8 * 1024, Math.Min(4 * 1024 * 1024, piece * Math.Max(.5, Math.Min(4, .65 / Math.Max(.05, took))))); // took: without the round trip
        static Dictionary<string, object> Speed(long bytes, double seconds, bool shared) => new Dictionary<string, object> { ["mbps"] = Math.Round(bytes * 8 / Math.Max(.4, seconds) / 1e6, 2), ["bytes"] = bytes, ["shared"] = shared };

        async Task Down(One x, Stopwatch clock, double seconds, Action<int> got)
        {
            long all = 0; double first = -1; string error = null;
            try
            {
                var p = await Pipe(x).ConfigureAwait(false);
                await p.Get((int)Math.Max(200, (seconds - clock.Elapsed.TotalSeconds) * 1000), n => { all += n; double t = clock.Elapsed.TotalSeconds; if (first < 0) first = t; got(n); x.Live = all * 8 / Math.Max(.5, t - first) / 1e6; }, _ct).ConfigureAwait(false);
            }
            catch (Exception e) { error = Why(e, "Too slow"); }
            if (all > 0) x.Set("down", Speed(all, clock.Elapsed.TotalSeconds - first, true)); else if (!_ct.IsCancellationRequested) x.Set("downError", error ?? "Too slow");
        }

        /// <summary>
        /// One server with the whole line for itself: four connections, first up, then down. usual: its ping when nothing else runs;
        /// the test waits a moment until it is back there, because what the tests before have sent can still be on its way.
        /// next: the port of the server that follows; its connections are opened meanwhile.
        /// </summary>
        public static async Task<Dictionary<string, object>> Alone(int socks, HashSet<string> kinds, double seconds, double usual, int next, Action<string, double> live, CancellationToken ct)
        {
            var r = new Dictionary<string, object>(); List<TestPipe> pipes = null;
            try
            {
                Task<List<TestPipe>> ready; lock (Warm) { if (Warm.TryGetValue(socks, out ready)) Warm.Remove(socks); }
                pipes = ready == null ? null : (await ready.ConfigureAwait(false)).Where(p => !p.Closed).ToList(); if (pipes == null || pipes.Count < 2) { pipes?.ForEach(p => p.Dispose()); pipes = await Heat(socks, ct).ConfigureAwait(false); }
                if (pipes.Count == 0) throw new Exception("No answer");
                double low = 1e9;
                for (var w = Stopwatch.StartNew(); w.Elapsed.TotalSeconds < 5 && !ct.IsCancellationRequested;)
                {
                    var p = pipes.FirstOrDefault(x => !x.Closed); if (p == null) throw new Exception("No answer");
                    try { double t = await p.Ping(4000, ct).ConfigureAwait(false); low = Math.Min(low, t); if (t < (usual > 0 ? usual : low) * 1.4 + 40) break; } catch (Exception) { continue; } // one of the four was cut: ask the next
                    await Task.Delay(150).ConfigureAwait(false);
                }
                if (low > 1e8) low = usual > 0 ? usual : 300;
                if (kinds.Contains("up"))
                {
                    long all = 0; double last = 0; var clock = Stopwatch.StartNew(); if (!kinds.Contains("down")) Prepare(next, ct);
                    await Task.WhenAll(pipes.Select(async p =>
                    {
                        int piece = 16 * 1024;
                        while (clock.Elapsed.TotalSeconds < seconds && !p.Closed && !ct.IsCancellationRequested)
                            try { double t0 = clock.Elapsed.TotalSeconds; await p.Post(piece, (int)((seconds + 2.5 - t0) * 1000), ct).ConfigureAwait(false); double t = clock.Elapsed.TotalSeconds; Interlocked.Add(ref all, piece); lock (r) last = Math.Max(last, t); live("up", Interlocked.Read(ref all) * 8 / t / 1e6); piece = Step(piece, t - t0 - low / 1000); }
                            catch (Exception) { return; }
                    })).ConfigureAwait(false);
                    if (all > 0) r["up"] = Speed(all, last - low / 1000, false); else r["upError"] = "Too slow";
                }
                if (kinds.Contains("down") && !ct.IsCancellationRequested)
                {
                    for (int i = 0; i < pipes.Count; i++) if (pipes[i].Closed) pipes[i] = new TestPipe(socks);
                    long all = 0, ramp = 0; double first = -1; var clock = Stopwatch.StartNew(); const double Skip = 1; // the start, while every connection still finds its speed, doesn't count
                    await Task.WhenAll(pipes.Select(async p =>
                    {
                        try { await p.Get((int)(seconds * 1000), n => { double t = clock.Elapsed.TotalSeconds; lock (r) { if (first < 0) { first = t; Prepare(next, ct); } all += n; if (t < first + Skip) ramp += n; live("down", (t < first + Skip ? all : all - ramp) * 8 / Math.Max(.4, t - first - (t < first + Skip ? 0 : Skip)) / 1e6); } }, ct).ConfigureAwait(false); } catch (Exception) { }
                    })).ConfigureAwait(false);
                    double took = clock.Elapsed.TotalSeconds - Math.Max(0, first);
                    if (all > 0) { var d = took > Skip + 1 && all > ramp ? Speed(all - ramp, took - Skip, false) : Speed(all, took, false); d["bytes"] = all; r["down"] = d; } else r["downError"] = "Too slow";
                }
                r["ping"] = (int)Math.Round(low); return r;
            }
            finally { pipes?.ForEach(p => p.Dispose()); }
        }
        static readonly Dictionary<int, Task<List<TestPipe>>> Warm = new Dictionary<int, Task<List<TestPipe>>>();
        static async Task<List<TestPipe>> Heat(int socks, CancellationToken ct)
        {
            var l = Enumerable.Range(0, 4).Select(_ => new TestPipe(socks)).ToList();
            await Task.WhenAll(l.Select(async p => { try { await p.Ping(9000, ct).ConfigureAwait(false); } catch (Exception) { p.Dispose(); } })).ConfigureAwait(false); return l.Where(p => !p.Closed).ToList();
        }
        static void Prepare(int socks, CancellationToken ct) { if (socks <= 0) return; lock (Warm) if (!Warm.ContainsKey(socks)) Warm[socks] = Heat(socks, ct); }
        /// <summary>Closes what was opened in advance and not needed.</summary>
        public static void Cool() { List<Task<List<TestPipe>>> l; lock (Warm) { l = Warm.Values.ToList(); Warm.Clear(); } foreach (var t in l) t.ContinueWith(x => { if (x.Status == TaskStatus.RanToCompletion) x.Result.ForEach(p => p.Dispose()); }); }
    }
}
