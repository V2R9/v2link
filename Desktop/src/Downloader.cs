using System;
using System.IO;
using System.IO.Compression;
using System.Net;
using System.Net.Http;
using System.Threading.Tasks;

namespace V2Link
{
    /// <summary>Downloads Xray-core, geo data files and wintun.dll from their official sources.</summary>
    static class Downloader
    {
        public const string XrayZip = "https://github.com/XTLS/Xray-core/releases/latest/download/Xray-windows-64.zip";
        public const string GeoIp = "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geoip.dat";
        public const string GeoSite = "https://github.com/Loyalsoldier/v2ray-rules-dat/releases/latest/download/geosite.dat";
        public const string Wintun = "https://www.wintun.net/builds/wintun-0.14.1.zip";

        public static HttpClient Client(int viaHttpProxyPort)
        {
            var h = new HttpClientHandler { AutomaticDecompression = DecompressionMethods.GZip | DecompressionMethods.Deflate };
            if (viaHttpProxyPort > 0) { h.Proxy = new WebProxy("127.0.0.1", viaHttpProxyPort); h.UseProxy = true; }
            else h.UseProxy = false;
            var c = new HttpClient(h) { Timeout = TimeSpan.FromMinutes(5) };
            c.DefaultRequestHeaders.UserAgent.ParseAdd("V2Link-Desktop/1.0");
            return c;
        }

        static async Task<byte[]> Get(HttpClient c, string url, Action<string, double> progress, string label)
        {
            using (var resp = await c.GetAsync(url, HttpCompletionOption.ResponseHeadersRead))
            {
                resp.EnsureSuccessStatusCode();
                long total = resp.Content.Headers.ContentLength ?? -1;
                using (var s = await resp.Content.ReadAsStreamAsync())
                using (var ms = new MemoryStream())
                {
                    var buf = new byte[81920];
                    int n; long done = 0; var last = DateTime.MinValue;
                    while ((n = await s.ReadAsync(buf, 0, buf.Length)) > 0)
                    {
                        ms.Write(buf, 0, n); done += n;
                        if ((DateTime.UtcNow - last).TotalMilliseconds > 200)
                        {
                            last = DateTime.UtcNow;
                            progress?.Invoke(label, total > 0 ? (double)done / total : -1);
                        }
                    }
                    progress?.Invoke(label, 1);
                    return ms.ToArray();
                }
            }
        }

        /// <summary>what: "xray" | "geo" | "wintun" | "all"</summary>
        public static async Task<string> Run(string what, int viaProxyPort, Action<string, double> progress)
        {
            var dir = Paths.CoreDir;
            if (!Paths.IsWritable(dir)) { dir = Path.Combine(Bundle.LocalDir, "core"); Directory.CreateDirectory(dir); }
            using (var c = Client(viaProxyPort))
            {
                if (what == "xray" || what == "all")
                {
                    if (Core.I.Running) throw new Exception("Disconnect first to update Xray.");
                    var zip = await Get(c, XrayZip, progress, "Xray core");
                    using (var za = new ZipArchive(new MemoryStream(zip)))
                    {
                        foreach (var e in za.Entries)
                        {
                            var name = e.FullName.Replace('\\', '/');
                            if (name.Contains("/")) continue;
                            if (name != "xray.exe" && name != "geoip.dat" && name != "geosite.dat" && name != "wintun.dll") continue;
                            if (name != "xray.exe" && what == "xray" && File.Exists(Path.Combine(dir, name))) continue;
                            var tmp = Path.Combine(dir, name + ".new");
                            e.ExtractToFile(tmp, true);
                            Replace(tmp, Path.Combine(dir, name));
                        }
                    }
                }
                if (what == "geo" || what == "all")
                {
                    foreach (var (url, name) in new[] { (GeoIp, "geoip.dat"), (GeoSite, "geosite.dat") })
                    {
                        var bytes = await Get(c, url, progress, name);
                        if (bytes.Length < 10_000) throw new Exception(name + " download looks broken");
                        var tmp = Path.Combine(dir, name + ".new");
                        File.WriteAllBytes(tmp, bytes);
                        Replace(tmp, Path.Combine(dir, name));
                    }
                }
                if (what == "wintun" || what == "all" || (what == "xray" && !File.Exists(Path.Combine(dir, "wintun.dll"))))
                {
                    var zip = await Get(c, Wintun, progress, "wintun");
                    using (var za = new ZipArchive(new MemoryStream(zip)))
                    {
                        var e = za.GetEntry("wintun/bin/amd64/wintun.dll");
                        if (e == null) throw new Exception("wintun.dll not found in archive");
                        var tmp = Path.Combine(dir, "wintun.dll.new");
                        e.ExtractToFile(tmp, true);
                        Replace(tmp, Path.Combine(dir, "wintun.dll"));
                    }
                }
            }
            Paths.ResolveCoreDir();
            V2Link.GeoIp.LoadAsync();
            return dir;
        }

        static void Replace(string tmp, string dest)
        {
            if (File.Exists(dest))
            {
                try { File.Delete(dest); }
                catch
                {
                    // file in use (e.g. wintun.dll loaded): move it aside
                    var old = dest + ".old";
                    if (File.Exists(old)) File.Delete(old);
                    File.Move(dest, old);
                }
            }
            File.Move(tmp, dest);
        }
    }
}
