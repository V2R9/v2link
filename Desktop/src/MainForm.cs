using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;
using Microsoft.Win32;

namespace V2Link
{
    sealed class MainForm : Form
    {
        public static readonly string PipeName = "V2Link.Desktop.Pipe" + Paths.Suffix;

        readonly WebView2 _web;
        readonly NotifyIcon _tray;
        readonly Bridge _bridge;
        readonly UiHost _host;
        CoreWebView2Environment _env;
        bool _dev, _dark;
        AskForm _ask;
        readonly Icon _iconOff, _iconOn;
        readonly bool _startHidden;
        bool _firstShow = true, _quitting, _closeToTray = true, _minToTray = true, _ready, _connected;
        FormWindowState _lastState = FormWindowState.Normal;
        string _trayBase = "V2Link — Not connected";
        string _uiDir;
        public string StartArgs { get; }

        public MainForm(string[] args)
        {
            StartArgs = string.Join(" ", args);
            _startHidden = Array.IndexOf(args, "--minimized") >= 0;
            _uiDir = Environment.GetEnvironmentVariable("V2LINK_UI_DIR");
            _bridge = new Bridge(this);

            _iconOff = LoadIcon("icon.ico");
            _iconOn = LoadIcon("icon-on.ico");
            Text = "V2Link";
            Icon = _iconOff;
            MinimumSize = new Size(760, 540);
            StartPosition = FormStartPosition.CenterScreen;
            Size = new Size(1120, 760);
            bool dark = SystemDark();
            BackColor = dark ? Color.Black : Color.FromArgb(242, 242, 247);
            RestoreBounds_();

            _web = new WebView2 { Dock = DockStyle.Fill, DefaultBackgroundColor = BackColor };
            Controls.Add(_web);
            _host = new UiHost(this, _web, _bridge, _uiDir);

            _tray = new NotifyIcon { Icon = _iconOff, Text = "V2Link — Not connected", Visible = true };
            _tray.MouseClick += (s, e) => { if (e.Button == MouseButtons.Left) ToggleWindow(); };
            _tray.BalloonTipClicked += (s, e) => ShowWindow();
            BuildTrayMenu(new Dictionary<string, object>());

            Core.I.Crashed += err => Emit("core-exit", new Dictionary<string, object> { ["error"] = err });
            Core.I.CardLost += () => Emit("card-lost", null);
            LanCore.I.Crashed += err => Emit("lan-exit", new Dictionary<string, object> { ["error"] = err });
            Guard.Changed += () => { Emit("guard", null); if (_ask != null) UI(() => { _ask.Refresh_(); return true; }); };
            Guard.Asked += () => { if (Guard.Popup) UI(() => { ShowAsk(); return true; }); else Notify("App approval", "A program is waiting for your answer."); };
            Mesh.Event += (evt, data) => Emit(evt, data);
            Games.Changed += (id, name, on) => { Mesh.Playing(on ? name : ""); };
            Games.Changed += (id, name, on) => Emit("game", new Dictionary<string, object> { ["id"] = id, ["name"] = name, ["on"] = on });
            Boost.Changed += on => Emit("boost", Boost.State());
            SystemEvents.SessionEnding += (s, e) => { try { Core.I.Stop(); } catch { } try { LanCore.I.Stop(); } catch { } };
            SystemEvents.SessionSwitch += (s, e) => { if (e.Reason == SessionSwitchReason.SessionLock) _locked = true; else if (e.Reason == SessionSwitchReason.SessionUnlock) _locked = false; else return; try { UI(() => { Rest(); return true; }); } catch { } };
            _tray.MouseMove += (s, e) => { if (Math.Abs(Environment.TickCount - _tipAt) < 900) return; _tipAt = Environment.TickCount; ShowTip(); };
            SystemEvents.PowerModeChanged += (s, e) => { if (e.Mode == PowerModes.Resume) Emit("resume", null); };

            var h1 = Handle;      // make sure handles exist even when we start hidden
            var h2 = _web.Handle;
            Load += async (s, e) => await InitWeb();
            if (_startHidden) Task.Run(async () => { await Task.Delay(50); UI(() => { if (!_ready) { var t = InitWeb(); } return true; }); });
            StartPipeServer();
            SetDark(dark);
            Guard.Init();
            Links.Watch.Changed += () => Emit("links", null);
            Task.Run(() => Links.Watch.Listen());
            Core.ForgetSites(); // left behind when the PC was switched off while connected
            Road.Changed += () => Emit("links", null);
            Memory.Watch(); Task.Run(() => { Boost.Recover(); WeakMode.Recover(); Tweaks.Reapply(); DataUse.Start(); });
        }

        static Icon LoadIcon(string name)
        {
            using (var s = Assembly.GetExecutingAssembly().GetManifestResourceStream(name))
                return s != null ? new Icon(s) : SystemIcons.Application;
        }

        bool _initStarted;
        async Task InitWeb()
        {
            if (_initStarted) return;
            _initStarted = true;
            try
            {
                // While the window is hidden its page draws nothing, but the watch over the connection goes on in it: its clock must not be slowed down
                var browserArgs = "--disable-features=msSmartScreenProtection,IntensiveWakeUpThrottling --disable-background-timer-throttling --disable-renderer-backgrounding --no-proxy-server";
                var dbg = Environment.GetEnvironmentVariable("V2LINK_DEBUG_PORT");
                if (!string.IsNullOrEmpty(dbg)) browserArgs += " --remote-debugging-port=" + dbg;
                var opts = new CoreWebView2EnvironmentOptions(browserArgs);
                var env = await CoreWebView2Environment.CreateAsync(null, Path.Combine(Paths.DataDir, "webview"), opts);
                await _web.EnsureCoreWebView2Async(env);
                _env = env;
                _dev = StartArgs.Contains("--dev") || _uiDir != null;
                _host.Open("index.html", _dev);
                _ready = true; Rest();
            }
            catch (Exception ex)
            {
                Log.Error("WebView2", ex);
                var r = MessageBox.Show(this,
                    "V2Link needs the Microsoft Edge WebView2 Runtime, which could not be started.\n\n" + ex.Message +
                    "\n\nOpen the download page now?", "V2Link", MessageBoxButtons.YesNo, MessageBoxIcon.Error);
                if (r == DialogResult.Yes) Process.Start(new ProcessStartInfo("https://developer.microsoft.com/microsoft-edge/webview2/") { UseShellExecute = true });
                Quit();
            }
        }

        // ---------- JS bridge ----------
        public void Emit(string evt, object data) => _host.Emit(evt, data);

        public T UI<T>(Func<T> f)
        {
            if (IsDisposed) return default(T);
            if (InvokeRequired) return (T)Invoke(f);
            return f();
        }

        // ---------- rest ----------
        bool _locked, _seen = true; CoreWebView2Controller _page; int _tipAt;

        /// <summary>
        /// Tells the page whether anybody can see it. The web control doesn't do that when its window is closed to the tray or
        /// minimized: the page then believes it is in view and goes on drawing maps and charts all day.
        /// </summary>
        void Rest(bool coming = false)
        {
            if (!_ready || IsDisposed) return; bool see = coming || (Visible && WindowState != FormWindowState.Minimized && !_locked); if (see == _seen) return; _seen = see; if (see) Memory.Window = null; else { Memory.Window = () => UI(() => _seen || _env == null ? new int[0] : _env.GetProcessInfos().Select(x => x.ProcessId).ToArray()); Memory.Soon(true, 12000); }
            try
            {
                if (_page == null) _page = typeof(WebView2).GetField("_coreWebView2Controller", BindingFlags.NonPublic | BindingFlags.Instance)?.GetValue(_web) as CoreWebView2Controller;
                if (_page != null) _page.IsVisible = see;
            }
            catch (Exception e) { Log.Error("Rest", e); }
            try { _web.CoreWebView2.MemoryUsageTargetLevel = see ? CoreWebView2MemoryUsageTargetLevel.Normal : CoreWebView2MemoryUsageTargetLevel.Low; } catch (Exception) { /* an older WebView2 */ }
        }
        protected override void OnVisibleChanged(EventArgs e) { base.OnVisibleChanged(e); Rest(); }

        // ---------- window / tray ----------
        protected override void SetVisibleCore(bool value)
        {
            if (_firstShow && _startHidden) { _firstShow = false; if (!IsHandleCreated) CreateHandle(); base.SetVisibleCore(false); return; }
            _firstShow = false;
            base.SetVisibleCore(value);
        }

        public void ShowWindow()
        {
            UI(() =>
            {
                Rest(true); // the page wakes up first, so the window doesn't open empty
                Show();
                if (WindowState == FormWindowState.Minimized) WindowState = _lastState;
                Activate();
                BringToFront();
                return true;
            });
        }

        /// <summary>Tray click: bring the window up, or send it back to the tray if it is already in front.</summary>
        public void ToggleWindow()
        {
            UI(() =>
            {
                if (Visible && WindowState != FormWindowState.Minimized && Form.ActiveForm == this) HideToTray();
                else ShowWindow();
                return true;
            });
        }

        /// <summary>Hides the window into the notification area (no taskbar button).</summary>
        public void HideToTray()
        {
            UI(() =>
            {
                SaveBounds();
                Hide();
                TrayHintOnce();
                return true;
            });
        }

        void TrayHintOnce()
        {
            var flag = Path.Combine(Paths.DataDir, "tray-hint");
            if (File.Exists(flag)) return;
            try { File.WriteAllText(flag, DateTime.Now.ToString("o")); } catch { }
            Notify("V2Link is in the tray", _connected
                ? "Still connected. Click the V2Link icon near the clock to open it; right-click for quick actions."
                : "Click the V2Link icon near the clock to open it; right-click for quick actions.");
        }

        protected override void OnResize(EventArgs e)
        {
            base.OnResize(e); Rest();
            if (WindowState == FormWindowState.Minimized)
            {
                if (_minToTray && Visible && !_firstShow) BeginInvoke((Action)(() => { if (WindowState == FormWindowState.Minimized) HideToTray(); }));
            }
            else _lastState = WindowState;
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            SaveBounds();
            if (!_quitting && _closeToTray && e.CloseReason == CloseReason.UserClosing)
            {
                e.Cancel = true;
                HideToTray();
                return;
            }
            Cleanup();
            base.OnFormClosing(e);
        }

        /// <summary>Opens the small question window near the clock.</summary>
        async void ShowAsk()
        {
            if (_env == null) return;
            try
            {
                if (_ask == null) { _ask = new AskForm(_bridge, _uiDir); _ask.SetDark(_dark); await _ask.Open(_env, _dev); }
                else _ask.Refresh_();
            }
            catch (Exception e) { Log.Error("Ask", e); }
        }

        /// <summary>The question window reports its height (0: nothing left to ask).</summary>
        public void AskSize(int height) => UI(() => { if (height > 0) _ask?.Ask(height); else _ask?.Done(); return true; });

        void Cleanup()
        {
            Guard.Stop();
            try { Boost.Off(); } catch { }
            try { DataUse.Stop(); } catch { }
            try { WeakMode.Stop(); Road.Stop(); } catch { }
            try { Mesh.Stop(); } catch { }
            try { Core.I.Stop(); } catch { }
            try { LanCore.I.Stop(); } catch { }
            try { if (Firewall.KillSwitchOn && Sys.IsAdmin) Firewall.KillSwitch(false, new List<string>(), false, false, null); } catch { }
            _tray.Visible = false;
        }

        public void Quit()
        {
            _quitting = true;
            SaveBounds();
            Cleanup();
            Application.Exit();
        }

        public void RestartElevated()
        {
            try
            {
                Process.Start(new ProcessStartInfo(Paths.ExePath, "--restart") { UseShellExecute = true, Verb = "runas" });
                Quit();
            }
            catch (Win32Exception) { /* user cancelled UAC */ }
        }

        public void SetConnected(bool on, string server)
        {
            _connected = on;
            UI(() =>
            {
                _tray.Icon = on ? _iconOn : _iconOff;
                Icon = on ? _iconOn : _iconOff;
                _trayBase = on ? "V2Link — Connected" + (string.IsNullOrEmpty(server) ? "" : " · " + server) : "V2Link — Not connected";
                SetTrayTip(null); ShowTip();
                return true;
            });
        }

        volatile string _tipLine;
        /// <summary>The live line (speeds) of the tray's tooltip. Handing a text to Windows is slow, so that waits until the mouse is at the icon.</summary>
        public void SetTrayTip(string extra) => _tipLine = extra;
        void ShowTip()
        {
            var extra = _tipLine; var t = string.IsNullOrEmpty(extra) || !_connected ? _trayBase : _trayBase + "\n" + extra; if (string.IsNullOrEmpty(t)) return; // Windows shows up to 127 characters
            SetNotifyIconText(_tray, t.Length > 127 ? t.Substring(0, 127) : t);
        }

        // NotifyIcon.Text refuses more than 63 chars; the shell itself allows 127.
        static void SetNotifyIconText(NotifyIcon ni, string text)
        {
            try
            {
                var t = typeof(NotifyIcon);
                var bf = BindingFlags.NonPublic | BindingFlags.Instance;
                t.GetField("text", bf).SetValue(ni, text);
                if ((bool)t.GetField("added", bf).GetValue(ni)) t.GetMethod("UpdateIcon", bf).Invoke(ni, new object[] { true });
            }
            catch { ni.Text = text.Length > 63 ? text.Substring(0, 63) : text; }
        }

        public void SetTrayMenu(Dictionary<string, object> a)
        {
            _closeToTray = a.Bool("closeToTray", true);
            _minToTray = a.Bool("minimizeToTray", true);
            UI(() => { BuildTrayMenu(a); return true; });
        }

        void BuildTrayMenu(Dictionary<string, object> a)
        {
            bool connected = a.Bool("connected");
            string mode = a.Str("mode", "proxy");
            string server = a.Str("server", "");
            var labels = a.Dict("labels") ?? new Dictionary<string, object>(); // translated by the UI
            string L(string en) => labels.TryGetValue(en, out var v) && v is string t && t.Length > 0 ? t : en;
            var m = new ContextMenuStrip();
            if (a.Bool("rtl")) m.RightToLeft = RightToLeft.Yes;
            var head = new ToolStripMenuItem(connected ? L("Connected") + (server.Length > 0 ? " · " + server : "") : L("Not Connected")) { Enabled = false };
            m.Items.Add(head);
            m.Items.Add(new ToolStripSeparator());
            m.Items.Add(connected ? L("Disconnect") : L("Connect"), null, (s, e) => Emit("tray", new Dictionary<string, object> { ["action"] = "toggle" }));
            var modes = new ToolStripMenuItem(L("Mode"));
            foreach (var (id, label) in new[] { ("proxy", "System Proxy"), ("tun", "TUN · Whole System"), ("manual", "Ports Only") })
            {
                var it = new ToolStripMenuItem(L(label)) { Checked = id == mode };
                it.Click += (s, e) => Emit("tray", new Dictionary<string, object> { ["action"] = "mode", ["value"] = id });
                modes.DropDownItems.Add(it);
            }
            m.Items.Add(modes);
            var servers = a.List("servers").OfType<Dictionary<string, object>>().ToList();
            if (servers.Count > 0)
            {
                var sm = new ToolStripMenuItem(L("Server"));
                foreach (var s in servers.Take(40))
                {
                    var sid = s.Str("id");
                    var it = new ToolStripMenuItem(s.Str("name", "?")) { Checked = s.Bool("active") };
                    it.Click += (x, e) => Emit("tray", new Dictionary<string, object> { ["action"] = "server", ["value"] = sid });
                    sm.DropDownItems.Add(it);
                }
                m.Items.Add(sm);
            }
            m.Items.Add(new ToolStripSeparator());
            foreach (var (page, label) in new[] { ("network", "Network"), ("tools", "Tools"), ("firewall", "Firewall"), ("settings", "Settings") })
                m.Items.Add(L(label), null, (s, e) => { ShowWindow(); Emit("tray", new Dictionary<string, object> { ["action"] = "page", ["value"] = page }); });
            m.Items.Add(new ToolStripSeparator());
            var open = new ToolStripMenuItem(L("Open V2Link"), null, (s, e) => ShowWindow()) { Font = new Font(m.Font, FontStyle.Bold) };
            m.Items.Add(open);
            m.Items.Add(L("Quit"), null, (s, e) => Quit());
            var old = _tray.ContextMenuStrip;
            _tray.ContextMenuStrip = m;
            old?.Dispose();
        }

        public void Notify(string title, string text, bool error = false)
        {
            UI(() =>
            {
                _tray.BalloonTipTitle = title;
                _tray.BalloonTipText = string.IsNullOrEmpty(text) ? " " : text;
                _tray.BalloonTipIcon = error ? ToolTipIcon.Error : ToolTipIcon.Info;
                _tray.ShowBalloonTip(4000);
                return true;
            });
        }

        public void SetDark(bool dark)
        {
            _dark = dark;
            _ask?.SetDark(dark);
            BackColor = dark ? Color.Black : Color.FromArgb(242, 242, 247);
            if (_web != null) _web.DefaultBackgroundColor = BackColor;
            try
            {
                int v = dark ? 1 : 0;
                DwmSetWindowAttribute(Handle, 20, ref v, 4);
                int cap = dark ? 0x000000 : 0xF7F2F2; // COLORREF 0x00BBGGRR -> rgb(242,242,247)
                DwmSetWindowAttribute(Handle, 35, ref cap, 4);
            }
            catch { }
        }

        static bool SystemDark()
        {
            try
            {
                using (var k = Registry.CurrentUser.OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"))
                    return Convert.ToInt32(k?.GetValue("AppsUseLightTheme") ?? 1) == 0;
            }
            catch { return false; }
        }

        // ---------- remember window position ----------
        static string BoundsFile => Path.Combine(Paths.DataDir, "window.json");
        void SaveBounds()
        {
            try
            {
                var b = WindowState == FormWindowState.Normal ? Bounds : RestoreBounds;
                File.WriteAllText(BoundsFile, Json.Stringify(new Dictionary<string, object> { ["x"] = b.X, ["y"] = b.Y, ["w"] = b.Width, ["h"] = b.Height, ["max"] = WindowState == FormWindowState.Maximized }));
            }
            catch { }
        }
        void RestoreBounds_()
        {
            try
            {
                if (!File.Exists(BoundsFile)) return;
                var d = Json.Obj(File.ReadAllText(BoundsFile));
                var r = new Rectangle(d.Int("x"), d.Int("y"), Math.Max(940, d.Int("w")), Math.Max(620, d.Int("h")));
                if (Screen.AllScreens.Any(s => s.WorkingArea.IntersectsWith(r)))
                {
                    StartPosition = FormStartPosition.Manual;
                    Bounds = r;
                    if (d.Bool("max")) WindowState = FormWindowState.Maximized;
                }
            }
            catch { }
        }

        // ---------- single instance: a second launch just shows this window ----------
        void StartPipeServer()
        {
            Task.Run(async () =>
            {
                while (!IsDisposed)
                {
                    try
                    {
                        var sec = new PipeSecurity();
                        sec.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.AuthenticatedUserSid, null), PipeAccessRights.ReadWrite, AccessControlType.Allow));
                        using (var srv = new NamedPipeServerStream(PipeName, PipeDirection.In, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous, 256, 256, sec))
                        {
                            await Task.Factory.FromAsync(srv.BeginWaitForConnection, srv.EndWaitForConnection, null);
                            var ms = new System.IO.MemoryStream();
                            var buf = new byte[4096]; int n;
                            while ((n = await srv.ReadAsync(buf, 0, buf.Length)) > 0 && ms.Length < 256 * 1024) ms.Write(buf, 0, n);
                            var cmd = Encoding.UTF8.GetString(ms.ToArray());
                            if (cmd.StartsWith("show")) ShowWindow();
                            else if (cmd.StartsWith("open ")) { ShowWindow(); Emit("open-link", cmd.Substring(5).Trim()); }
                        }
                    }
                    catch (Exception e) { Log.Error("Pipe", e); await Task.Delay(1000); }
                }
            });
        }

        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);

        // ---------- global shortcut: Ctrl+Alt+V connects / disconnects from anywhere ----------
        [DllImport("user32.dll")] static extern bool RegisterHotKey(IntPtr hWnd, int id, uint mods, uint vk);
        [DllImport("user32.dll")] static extern bool UnregisterHotKey(IntPtr hWnd, int id);
        const int HotkeyId = 0x5632;
        public bool SetHotkey(bool on)
        {
            if (Paths.Alone) return false;
            UnregisterHotKey(Handle, HotkeyId);
            return !on || RegisterHotKey(Handle, HotkeyId, 0x0001 | 0x0002 | 0x4000, (uint)Keys.V); // Alt + Ctrl, no repeat
        }
        protected override void WndProc(ref Message m)
        {
            if (m.Msg == 0x0312 && m.WParam.ToInt32() == HotkeyId) Emit("tray", new Dictionary<string, object> { ["action"] = "toggle", ["hotkey"] = true });
            base.WndProc(ref m);
        }
    }
}
