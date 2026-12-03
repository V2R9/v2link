using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net.Http;
using System.Security.Cryptography;
using System.Threading.Tasks;
using System.Windows.Forms;

namespace V2Link
{
    /// <summary>
    /// Updates V2Link from the project's GitHub releases. A release must carry "V2Link.exe" and "V2Link.exe.sha256";
    /// the download is only installed when its SHA-256 matches.
    /// </summary>
    static class Updater
    {
        public const string Repo = "V2R9/v2link";
        public static string ReleasesPage => $"https://github.com/{Repo}/releases";

        static string NewPath => Path.Combine(Paths.DataDir, "update", "V2Link.exe");
        static string OldPath => Paths.ExePath + ".old";

        /// <summary>Removes the previous version after an update (it could not be deleted while running).</summary>
        public static void Cleanup()
        {
            try { if (File.Exists(OldPath)) File.Delete(OldPath); } catch { }
            try { if (File.Exists(NewPath)) File.Delete(NewPath); } catch { }
        }

        public static int Compare(string a, string b)
        {
            int[] P(string v) => (v ?? "").TrimStart('v', 'V').Split('.', '-').Take(3).Select(x => int.TryParse(x, out var n) ? n : 0).Concat(new[] { 0, 0, 0 }).Take(3).ToArray();
            var x1 = P(a); var y1 = P(b);
            for (int i = 0; i < 3; i++) if (x1[i] != y1[i]) return x1[i].CompareTo(y1[i]);
            return 0;
        }

        public static async Task<Dictionary<string, object>> Check(int proxyPort)
        {
            using (var c = Downloader.Client(proxyPort))
            {
                c.Timeout = TimeSpan.FromSeconds(20);
                c.DefaultRequestHeaders.Accept.ParseAdd("application/vnd.github+json");
                var j = Json.Obj(await c.GetStringAsync($"https://api.github.com/repos/{Repo}/releases/latest"));
                var tag = j.Str("tag_name", "");
                var assets = (j.List("assets") ?? new List<object>()).OfType<Dictionary<string, object>>().ToList();
                string Asset(string name) => assets.FirstOrDefault(a => string.Equals(a.Str("name"), name, StringComparison.OrdinalIgnoreCase))?.Str("browser_download_url");
                var cur = Application.ProductVersion;
                return new Dictionary<string, object>
                {
                    ["version"] = tag.TrimStart('v', 'V'), ["current"] = cur, ["newer"] = Compare(tag, cur) > 0,
                    ["notes"] = j.Str("body", ""), ["page"] = j.Str("html_url", ReleasesPage),
                    ["exe"] = Asset("V2Link.exe"), ["sha"] = Asset("V2Link.exe.sha256"),
                };
            }
        }

        /// <summary>Downloads, checks and puts the new exe in place of this one, then starts it.</summary>
        public static async Task Install(string exeUrl, string shaUrl, int proxyPort, Action<double> progress)
        {
            if (string.IsNullOrEmpty(exeUrl) || string.IsNullOrEmpty(shaUrl)) throw new Exception("This release has no Windows download. Get it from the releases page.");
            if (!exeUrl.StartsWith("https://github.com/" + Repo + "/", StringComparison.OrdinalIgnoreCase) || !shaUrl.StartsWith("https://github.com/" + Repo + "/", StringComparison.OrdinalIgnoreCase))
                throw new Exception("Unexpected download address");
            Directory.CreateDirectory(Path.GetDirectoryName(NewPath));
            using (var c = Downloader.Client(proxyPort))
            {
                var shaText = (await c.GetStringAsync(shaUrl)).Trim();
                var want = new string(shaText.TakeWhile(Uri.IsHexDigit).ToArray()).ToLowerInvariant();
                if (want.Length != 64) throw new Exception("The release's checksum file is not valid");
                using (var r = await c.GetAsync(exeUrl, HttpCompletionOption.ResponseHeadersRead))
                {
                    r.EnsureSuccessStatusCode();
                    long total = r.Content.Headers.ContentLength ?? 0, done = 0;
                    using (var src = await r.Content.ReadAsStreamAsync())
                    using (var dst = File.Create(NewPath))
                    {
                        var buf = new byte[81920]; int n; var last = DateTime.MinValue;
                        while ((n = await src.ReadAsync(buf, 0, buf.Length)) > 0)
                        {
                            await dst.WriteAsync(buf, 0, n); done += n;
                            if (total > 0 && (DateTime.UtcNow - last).TotalMilliseconds > 250) { last = DateTime.UtcNow; progress?.Invoke((double)done / total); }
                        }
                    }
                }
                string got;
                using (var f = File.OpenRead(NewPath)) using (var sha = SHA256.Create()) got = BitConverter.ToString(sha.ComputeHash(f)).Replace("-", "").ToLowerInvariant();
                if (got != want) { try { File.Delete(NewPath); } catch { } throw new Exception("The download is damaged (checksum mismatch). Try again."); }
            }
            // Windows lets a running exe be renamed: move this one aside, put the new one in its place
            var cur = Paths.ExePath;
            if (!Paths.IsWritable(Path.GetDirectoryName(cur))) throw new Exception("V2Link can't replace itself in " + Path.GetDirectoryName(cur) + ". Download the new version from the releases page.");
            if (File.Exists(OldPath)) File.Delete(OldPath);
            File.Move(cur, OldPath);
            try { File.Copy(NewPath, cur); }
            catch { File.Move(OldPath, cur); throw; }
            try { File.Delete(NewPath); } catch { }
            Log.Write("Updated; restarting");
            Process.Start(new ProcessStartInfo(cur, "--restart --updated") { UseShellExecute = true });
        }
    }
}
