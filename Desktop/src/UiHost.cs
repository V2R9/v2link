using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Windows.Forms;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

namespace V2Link
{
    /// <summary>Connects one web view to the UI files inside the exe and to the command bridge.</summary>
    sealed class UiHost
    {
        public const string Host = "https://v2link.app/";
        readonly WebView2 _web;
        readonly Control _owner;
        readonly Bridge _bridge;
        readonly string _uiDir;

        public UiHost(Control owner, WebView2 web, Bridge bridge, string uiDir) { _owner = owner; _web = web; _bridge = bridge; _uiDir = uiDir; }

        public void Open(string page, bool dev)
        {
            var w = _web.CoreWebView2;
            w.Settings.AreDevToolsEnabled = dev;
            w.Settings.AreDefaultContextMenusEnabled = dev;
            w.Settings.IsStatusBarEnabled = false;
            w.Settings.IsZoomControlEnabled = false;
            w.Settings.AreBrowserAcceleratorKeysEnabled = dev;
            w.Settings.IsPasswordAutosaveEnabled = false;
            w.Settings.IsGeneralAutofillEnabled = false;
            w.AddWebResourceRequestedFilter(Host + "*", CoreWebView2WebResourceContext.All);
            w.WebResourceRequested += OnResource;
            w.WebMessageReceived += OnMessage;
            w.NewWindowRequested += (s, e) => { e.Handled = true; OpenOutside(e.Uri); };
            w.NavigationStarting += (s, e) => { if (!e.Uri.StartsWith(Host)) { e.Cancel = true; OpenOutside(e.Uri); } };
            w.Navigate(Host + page);
        }

        static void OpenOutside(string uri)
        {
            if (uri.StartsWith("http://") || uri.StartsWith("https://")) Process.Start(new ProcessStartInfo(uri) { UseShellExecute = true });
        }

        void OnResource(object sender, CoreWebView2WebResourceRequestedEventArgs e)
        {
            var path = new Uri(e.Request.Uri).AbsolutePath.TrimStart('/');
            if (path.Length == 0) path = "index.html";
            Stream data = null;
            if (_uiDir != null)
            {
                var f = Path.Combine(_uiDir, path.Replace('/', '\\'));
                if (File.Exists(f)) data = new MemoryStream(File.ReadAllBytes(f));
            }
            else data = Assembly.GetExecutingAssembly().GetManifestResourceStream("ui/" + path);
            var env = _web.CoreWebView2.Environment;
            if (data == null) { e.Response = env.CreateWebResourceResponse(null, 404, "Not Found", ""); return; }
            var ext = Path.GetExtension(path).ToLowerInvariant();
            string type = ext == ".html" ? "text/html; charset=utf-8" : ext == ".css" ? "text/css; charset=utf-8" : ext == ".js" ? "text/javascript; charset=utf-8"
                : ext == ".webp" ? "image/webp" : ext == ".svg" ? "image/svg+xml" : ext == ".png" ? "image/png" : ext == ".json" ? "application/json" : "application/octet-stream";
            e.Response = env.CreateWebResourceResponse(data, 200, "OK", $"Content-Type: {type}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'self' https://v2link.app; img-src 'self' data: https://v2link.app; style-src 'self' 'unsafe-inline' https://v2link.app; script-src 'self' https://v2link.app; connect-src 'none'");
        }

        async void OnMessage(object sender, CoreWebView2WebMessageReceivedEventArgs e)
        {
            Dictionary<string, object> msg;
            try { msg = Json.Obj(e.WebMessageAsJson); } catch { return; }
            if (msg == null) return;
            var id = msg.Str("id");
            var cmd = msg.Str("cmd");
            var reply = new Dictionary<string, object> { ["id"] = id };
            try
            {
                reply["result"] = await _bridge.Handle(cmd, msg.Dict("args") ?? new Dictionary<string, object>());
                reply["ok"] = true;
            }
            catch (Exception ex)
            {
                var inner = ex is AggregateException ag && ag.InnerException != null ? ag.InnerException : ex;
                if (inner is TargetInvocationException && inner.InnerException != null) inner = inner.InnerException;
                if (inner is System.Net.Http.HttpRequestException && inner.InnerException != null) inner = inner.InnerException;
                reply["ok"] = false;
                reply["error"] = inner.Message;
                if (cmd != "realtest" && cmd != "fetch") Log.Write($"[{cmd}] {inner.GetType().Name}: {inner.Message}");
            }
            Post(reply);
        }

        public void Post(object o)
        {
            var json = Json.Stringify(o);
            Action go = () => { try { _web.CoreWebView2?.PostWebMessageAsJson(json); } catch { } };
            if (_owner.IsDisposed) return;
            try { if (_owner.InvokeRequired) _owner.BeginInvoke(go); else go(); } catch (InvalidOperationException) { /* closing */ }
        }

        public void Emit(string evt, object data) => Post(new Dictionary<string, object> { ["event"] = evt, ["data"] = data });
    }
}
