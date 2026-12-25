using System;
using System.IO;
using System.IO.Pipes;
using System.Net;
using System.Text;
using System.Threading;
using System.Windows.Forms;

namespace V2Link
{
    static class Program
    {
        [STAThread]
        static void Main(string[] args)
        {
            System.Threading.ThreadPool.SetMinThreads(32, 32); // pings and lookups wait for the network; they must not queue behind each other
            Bundle.HookAssemblies();
            Run(args);
        }

        [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
        static void Run(string[] args)
        {
            // started by Chrome/Edge for the V2Link extension: no window, just the helper
            if (NativeHost.IsLaunch(args))
            {
                Paths.Init();
                try { NativeHost.Run(); } catch (Exception e) { Log.Error("NativeHost", e); }
                return;
            }
            bool restarting = Array.IndexOf(args, "--restart") >= 0;
            var mutex = new Mutex(false, @"Local\V2Link.Desktop.SingleInstance" + Paths.Suffix);
            bool owned;
            try { owned = mutex.WaitOne(restarting ? 8000 : 0); }
            catch (AbandonedMutexException) { owned = true; }
            if (!owned)
            {
                try
                {
                    using (var c = new NamedPipeClientStream(".", MainForm.PipeName, PipeDirection.Out))
                    {
                        c.Connect(2000);
                        // a link opened while V2Link runs: hand it to the running window
                        var link = LinkHandler.FromArgs(args);
                        var b = Encoding.UTF8.GetBytes(link != null ? "open " + link : "show");
                        c.Write(b, 0, b.Length);
                    }
                }
                catch { }
                return;
            }

            ServicePointManager.DefaultConnectionLimit = 64; // speed test and probes run several requests at once
            ServicePointManager.SecurityProtocol |= SecurityProtocolType.Tls12 | (SecurityProtocolType)12288; // TLS 1.2 + 1.3
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            Application.SetUnhandledExceptionMode(UnhandledExceptionMode.CatchException);
            Paths.Init();
            Log.Write($"V2Link {Application.ProductVersion} starting (admin: {Sys.IsAdmin}) {string.Join(" ", args)}");
            Application.ThreadException += (s, e) => Log.Error("UI", e.Exception);
            AppDomain.CurrentDomain.UnhandledException += (s, e) =>
            {
                Log.Write("Fatal: " + e.ExceptionObject);
                try { Core.I.Stop(); } catch { }
            };

            SysProxy.RecoverIfNeeded();
            Bundle.LoadNativeLoader();
            Bundle.ExtractCore();
            GeoIp.LoadAsync();
            System.Threading.Tasks.Task.Run(() => Bundle.EnsureStartMenu());
            System.Threading.Tasks.Task.Run(() => { Updater.Cleanup(); LinkHandler.Register(LinkHandler.Own, true); });
            try { Start(args); }
            finally
            {
                try { Core.I.Stop(); } catch { }
                try { mutex.ReleaseMutex(); } catch { }
            }
        }

        [System.Runtime.CompilerServices.MethodImpl(System.Runtime.CompilerServices.MethodImplOptions.NoInlining)]
        static void Start(string[] args) => Application.Run(new MainForm(args));
    }
}
