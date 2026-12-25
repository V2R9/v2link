using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace V2Link
{
    /// <summary>
    /// The small question near the clock: "Discord wants to use the internet · Allow / Block".
    /// It never takes the keyboard away from the program you are using, and stays away while a game is full screen.
    /// </summary>
    sealed class AskForm : Form
    {
        readonly WebView2 _web;
        readonly UiHost _host;
        readonly Timer _slide = new Timer { Interval = 12 };
        readonly Timer _later = new Timer { Interval = 5000 };
        readonly Stopwatch _sw = new Stopwatch();
        Point _to; int _from;
        bool _loaded, _wanted;
        int _wantH = 230;

        public AskForm(Bridge bridge, string uiDir)
        {
            FormBorderStyle = FormBorderStyle.None;
            ShowInTaskbar = false; TopMost = true; StartPosition = FormStartPosition.Manual;
            Text = "V2Link"; BackColor = Color.FromArgb(24, 25, 28);
            Size = new Size(10, 10); Location = new Point(-4000, -4000);
            _web = new WebView2 { Dock = DockStyle.Fill, DefaultBackgroundColor = BackColor };
            Controls.Add(_web);
            _host = new UiHost(this, _web, bridge, uiDir);
            _slide.Tick += (s, e) => Slide();
            _later.Tick += (s, e) => { if (!Busy()) { _later.Stop(); Pop(); } };
        }

        protected override bool ShowWithoutActivation => true;
        protected override CreateParams CreateParams
        {
            get { var p = base.CreateParams; p.ExStyle |= 0x08000000 /*NOACTIVATE*/ | 0x80 /*TOOLWINDOW*/ | 0x8 /*TOPMOST*/; return p; }
        }

        public async Task Open(CoreWebView2Environment env, bool dev)
        {
            if (_loaded) return;
            _loaded = true;
            var h = Handle;
            int round = 2; DwmSetWindowAttribute(h, 33, ref round, 4);
            Size = new Size((int)(396 * DeviceDpi / 96f), (int)(_wantH * DeviceDpi / 96f)); // the page measures its height at the real width
            await _web.EnsureCoreWebView2Async(env);
            _host.Open("ask.html", dev);
        }

        /// <summary>New questions, or an answer was given elsewhere.</summary>
        public void Refresh_() { _host.Emit("ask", null); }

        /// <summary>The page has something to ask and knows how tall it is.</summary>
        public void Ask(int cssHeight)
        {
            _wantH = Math.Max(120, Math.Min(640, cssHeight));
            _wanted = true;
            if (Busy()) { _later.Start(); return; }
            Pop();
        }

        public void Done() { _wanted = false; _later.Stop(); _slide.Stop(); if (Visible) Hide(); }

        void Pop()
        {
            if (!_wanted) return;
            var area = Screen.PrimaryScreen.WorkingArea;
            float k = DeviceDpi / 96f;
            var size = new Size((int)(396 * k), (int)(_wantH * k));
            _to = new Point(area.Right - size.Width - (int)(14 * k), area.Bottom - size.Height - (int)(14 * k));
            bool was = Visible;
            Size = size;
            if (was) { Location = _to; return; }
            _from = _to.Y + (int)(46 * k);
            Location = new Point(_to.X, _from);
            Show();
            SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010); // topmost, without activating
            _sw.Restart(); _slide.Start();
        }

        void Slide()
        {
            double t = Math.Min(1, _sw.Elapsed.TotalMilliseconds / 220);
            double e = 1 - Math.Pow(1 - t, 3);
            Location = new Point(_to.X, (int)(_from + (_to.Y - _from) * e));
            if (t >= 1) _slide.Stop();
        }

        /// <summary>A full-screen game or presentation is in front: wait until it isn't.</summary>
        static bool Busy()
        {
            try { return SHQueryUserNotificationState(out int s) == 0 && (s == 3 /*D3D full screen*/ || s == 4 /*presentation*/); } catch { return false; }
        }

        public void SetDark(bool dark)
        {
            BackColor = dark ? Color.FromArgb(24, 25, 28) : Color.White;
            _web.DefaultBackgroundColor = BackColor;
            if (_loaded) _host.Emit("theme", new Dictionary<string, object> { ["dark"] = dark });
        }

        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (e.CloseReason == CloseReason.UserClosing) { e.Cancel = true; Done(); return; }
            base.OnFormClosing(e);
        }

        [DllImport("dwmapi.dll")] static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);
        [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
        [DllImport("shell32.dll")] static extern int SHQueryUserNotificationState(out int state);
    }
}
