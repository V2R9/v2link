using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.Security;
using System.Net.Sockets;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>
    /// A connection to one meeting server (MQTT). Members of a network leave each other short encrypted notes there
    /// ("this is where you can reach me"). The server sees a random-looking room name and unreadable notes, nothing else.
    /// Only the first contact uses it; the traffic itself goes straight between the members.
    /// </summary>
    sealed class Meeting : IDisposable
    {
        public readonly string Host; public readonly int Port; public readonly bool Tls;
        readonly Func<int> _vpnPort; readonly Func<IEnumerable<string>> _rooms;
        readonly CancellationTokenSource _stop = new CancellationTokenSource();
        Stream _s; TcpClient _tcp; readonly SemaphoreSlim _write = new SemaphoreSlim(1, 1);
        public volatile bool Connected; public volatile string Via = "", Error = "";
        public Action<string, byte[]> Received; public Action<Meeting> Ready;

        /// <summary>vpnPort: V2Link's own HTTP proxy port while the VPN is on, else 0 (used when the direct way is blocked).</summary>
        public Meeting(string address, Func<int> vpnPort, Func<IEnumerable<string>> rooms)
        {
            var u = new Uri(address.Contains("://") ? address : "mqtts://" + address);
            Host = u.Host; Tls = u.Scheme != "mqtt" && u.Scheme != "tcp"; Port = u.Port > 0 ? u.Port : Tls ? 8883 : 1883; _vpnPort = vpnPort; _rooms = rooms;
        }

        public void Start() => Task.Run(Loop);

        async Task Loop()
        {
            int wait = 2;
            while (!_stop.IsCancellationRequested)
            {
                foreach (var viaVpn in new[] { false, true })
                {
                    int px = viaVpn ? _vpnPort() : 0;
                    if (viaVpn && px <= 0) continue;
                    try
                    {
                        await Open(px); wait = 2; Via = px > 0 ? "vpn" : "direct"; Error = ""; Connected = true;
                        foreach (var r in _rooms().ToList()) await Subscribe(r);
                        try { Ready?.Invoke(this); } catch (Exception e) { Log.Error("Meeting.Ready", e); }
                        await Read();
                    }
                    catch (Exception e) { var x = e; while (x.InnerException != null) x = x.InnerException; Error = x.Message; }
                    bool was = Connected; Connected = false; Close();
                    if (was || _stop.IsCancellationRequested) break;
                }
                try { await Task.Delay(TimeSpan.FromSeconds(wait + Rnd.Int(2)), _stop.Token); } catch { return; }
                wait = Math.Min(60, wait * 2);
            }
        }

        async Task Open(int proxy)
        {
            var t = new TcpClient { NoDelay = true }; _tcp = t;
            await Limit(proxy > 0 ? t.ConnectAsync(IPAddress.Loopback, proxy) : t.ConnectAsync(Host, Port), 8000);
            Stream s = t.GetStream();
            if (proxy > 0)
            {
                var req = Encoding.ASCII.GetBytes($"CONNECT {Host}:{Port} HTTP/1.1\r\nHost: {Host}:{Port}\r\n\r\n"); await s.WriteAsync(req, 0, req.Length);
                var head = new StringBuilder(); var one = new byte[1];
                while (!head.ToString().EndsWith("\r\n\r\n") && head.Length < 4096) { if (await Limit(s.ReadAsync(one, 0, 1), 10000) == 0) throw new IOException("closed"); head.Append((char)one[0]); }
                if (!head.ToString().Split(' ').Skip(1).FirstOrDefault().StartsWith("200")) throw new IOException("the VPN could not reach the meeting server");
            }
            if (Tls) { var ssl = new SslStream(s, false); await Limit(ssl.AuthenticateAsClientAsync(Host, null, System.Security.Authentication.SslProtocols.Tls12, false), 12000); s = ssl; }
            var id = "v2l" + BitConverter.ToString(Rnd.Bytes(8)).Replace("-", "").ToLowerInvariant();
            var body = new List<byte> { 0, 4, (byte)'M', (byte)'Q', (byte)'T', (byte)'T', 4, 2, 0, 60 }; Text(body, id);
            await Send(s, 0x10, body.ToArray());
            var (type, ack) = await Limit(Packet(s), 10000);
            if (type != 0x20 || ack.Length < 2 || ack[1] != 0) throw new IOException("the meeting server refused");
            _s = s;
        }

        async Task Read()
        {
            var s = _s;
            using (var beat = new Timer(_ => { Send(_s, 0xC0, new byte[0]).ContinueWith(t => { if (t.Exception != null) Close(); }); }, null, 40000, 40000))
                while (!_stop.IsCancellationRequested)
                {
                    var (type, d) = await Limit(Packet(s), 100000); // the answer to our heartbeat comes every 40 s at the latest
                    if ((type & 0xF0) != 0x30) continue;
                    int n = d[0] << 8 | d[1], at = 2 + n + ((type & 6) != 0 ? 2 : 0);
                    if (at > d.Length) continue;
                    var body = new byte[d.Length - at]; Buffer.BlockCopy(d, at, body, 0, body.Length);
                    try { Received?.Invoke(Encoding.UTF8.GetString(d, 2, n), body); } catch (Exception e) { Log.Error("Meeting.Received", e); }
                }
        }

        public async Task Subscribe(string room) { var b = new List<byte> { 0, 1 }; Text(b, room); b.Add(0); await Send(_s, 0x82, b.ToArray()); }
        public async Task Publish(string room, byte[] note) { if (!Connected) return; var b = new List<byte>(); Text(b, room); b.AddRange(note); await Send(_s, 0x30, b.ToArray()); }

        static void Text(List<byte> b, string s) { var t = Encoding.UTF8.GetBytes(s); b.Add((byte)(t.Length >> 8)); b.Add((byte)t.Length); b.AddRange(t); }

        async Task Send(Stream s, byte type, byte[] body)
        {
            if (s == null) return;
            var p = new List<byte> { type }; int n = body.Length;
            do { int d = n % 128; n /= 128; p.Add((byte)(n > 0 ? d | 128 : d)); } while (n > 0);
            p.AddRange(body); var a = p.ToArray();
            await _write.WaitAsync(); try { await Limit(s.WriteAsync(a, 0, a.Length), 15000); } finally { _write.Release(); }
        }

        static async Task<(int, byte[])> Packet(Stream s)
        {
            int type = (await Exact(s, 1))[0], len = 0, shift = 0; byte b;
            do { b = (await Exact(s, 1))[0]; len |= (b & 127) << shift; shift += 7; } while ((b & 128) != 0 && shift < 28);
            if (len > 256 * 1024) throw new IOException("oversized packet");
            return (type, await Exact(s, len));
        }
        static async Task<byte[]> Exact(Stream s, int n) { var b = new byte[n]; for (int i = 0; i < n;) { int r = await s.ReadAsync(b, i, n - i); if (r == 0) throw new IOException("the meeting server closed the connection"); i += r; } return b; }
        async Task Limit(Task t, int ms) { if (await Task.WhenAny(t, Task.Delay(ms, _stop.Token)) != t) { Forget(t); throw new TimeoutException("no answer"); } await t; }
        async Task<T> Limit<T>(Task<T> t, int ms) { if (await Task.WhenAny(t, Task.Delay(ms, _stop.Token)) != t) { Forget(t); throw new TimeoutException("no answer"); } return await t; }
        static void Forget(Task t) => t.ContinueWith(x => x.Exception, TaskContinuationOptions.OnlyOnFaulted);

        void Close() { try { _s?.Dispose(); } catch { } try { _tcp?.Close(); } catch { } _s = null; _tcp = null; }
        public void Dispose() { _stop.Cancel(); Connected = false; Close(); }
    }
}
