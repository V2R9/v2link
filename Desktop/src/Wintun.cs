using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

namespace V2Link
{
    /// <summary>A virtual network adapter (Wintun, the same driver Xray's TUN mode uses). Needs administrator rights.</summary>
    sealed unsafe class Wintun : IDisposable
    {
        const int Ring = 0x400000; // 4 MB
        IntPtr _adapter, _session; Thread _reader; volatile bool _stop;
        readonly object _send = new object(); static bool _loaded;
        public readonly string Name;

        /// <summary>packet: buffer, offset 1 is where the IP packet starts, and its length. Called on the reader thread.</summary>
        public Action<byte[], int> Packet;

        public Wintun(string name, Guid id)
        {
            Name = name;
            if (!_loaded)
            {
                var dll = Path.Combine(Paths.CoreDir, "wintun.dll");
                if (LoadLibrary(dll) == IntPtr.Zero) throw new Exception("wintun.dll is missing. Open Settings → Core and download it.");
                _loaded = true;
            }
            _adapter = WintunCreateAdapter(name, "V2Link", ref id);
            if (_adapter == IntPtr.Zero) throw new Exception($"Windows could not create the network adapter (error {Marshal.GetLastWin32Error()}).");
            _session = WintunStartSession(_adapter, Ring);
            if (_session == IntPtr.Zero) { int e = Marshal.GetLastWin32Error(); WintunCloseAdapter(_adapter); throw new Exception($"Windows could not start the network adapter (error {e})."); }
        }

        public void Start()
        {
            _reader = new Thread(Read) { IsBackground = true, Name = "mesh-adapter", Priority = ThreadPriority.AboveNormal };
            _reader.Start();
        }

        void Read()
        {
            var wait = new EventWaitHandle(false, EventResetMode.AutoReset) { SafeWaitHandle = new Microsoft.Win32.SafeHandles.SafeWaitHandle(WintunGetReadWaitEvent(_session), false) };
            var buf = new byte[0x10000];
            while (!_stop)
            {
                byte* p = WintunReceivePacket(_session, out int size);
                if (p == null)
                {
                    int e = Marshal.GetLastWin32Error();
                    if (e != 259) { if (!_stop) Log.Write($"LAN adapter closed (error {e})"); return; } // 259: nothing to read yet
                    wait.WaitOne(250); continue;
                }
                bool ok = size > 0 && size < buf.Length - 1;
                if (ok) Marshal.Copy((IntPtr)p, buf, 1, size);
                WintunReleaseReceivePacket(_session, p);
                if (ok) try { Packet?.Invoke(buf, size); } catch (Exception ex) { Log.Error("Wintun.Packet", ex); }
            }
        }

        /// <summary>Hands an IP packet to Windows, as if it came in from the network.</summary>
        public void Write(byte[] buf, int at, int len)
        {
            lock (_send)
            {
                if (_stop) return;
                byte* p = WintunAllocateSendPacket(_session, len);
                if (p == null) return; // the ring is full: drop, like a real network card
                Marshal.Copy(buf, at, (IntPtr)p, len);
                WintunSendPacket(_session, p);
            }
        }

        public void Dispose()
        {
            _stop = true;
            if (_reader != null && _reader != Thread.CurrentThread) _reader.Join(1500);
            lock (_send)
            {
                if (_session != IntPtr.Zero) WintunEndSession(_session); _session = IntPtr.Zero;
                if (_adapter != IntPtr.Zero) WintunCloseAdapter(_adapter); _adapter = IntPtr.Zero;
            }
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr LoadLibrary(string path);
        [DllImport("wintun.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr WintunCreateAdapter(string name, string type, ref Guid id);
        [DllImport("wintun.dll")] static extern void WintunCloseAdapter(IntPtr a);
        [DllImport("wintun.dll", SetLastError = true)] static extern IntPtr WintunStartSession(IntPtr a, int capacity);
        [DllImport("wintun.dll")] static extern void WintunEndSession(IntPtr s);
        [DllImport("wintun.dll")] static extern IntPtr WintunGetReadWaitEvent(IntPtr s);
        [DllImport("wintun.dll", SetLastError = true)] static extern byte* WintunReceivePacket(IntPtr s, out int size);
        [DllImport("wintun.dll")] static extern void WintunReleaseReceivePacket(IntPtr s, byte* p);
        [DllImport("wintun.dll", SetLastError = true)] static extern byte* WintunAllocateSendPacket(IntPtr s, int size);
        [DllImport("wintun.dll")] static extern void WintunSendPacket(IntPtr s, byte* p);
    }
}
