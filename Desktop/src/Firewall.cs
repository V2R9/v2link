using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Text;
using System.Text.RegularExpressions;

namespace V2Link
{
    /// <summary>
    /// Windows Defender Firewall integration. All rules created by V2Link live in the "V2Link" group
    /// (kill switch rules in "V2Link Kill Switch"), so they are easy to find and remove.
    /// Requires administrator rights.
    /// </summary>
    static class Firewall
    {
        public const string Group = "V2Link";
        public const string KsGroup = "V2Link Kill Switch";
        const int IN = 1, OUT = 2, BLOCK = 0, ALLOW = 1, ANY = 256, ALL_PROFILES = 0x7FFFFFFF;

        static string KsFile => Path.Combine(Paths.DataDir, "killswitch.json");
        static readonly object L = new object();

        static dynamic Policy() => Activator.CreateInstance(Type.GetTypeFromProgID("HNetCfg.FwPolicy2"));
        static dynamic NewRule() => Activator.CreateInstance(Type.GetTypeFromProgID("HNetCfg.FWRule"));

        static void Need()
        {
            if (!Sys.IsAdmin) throw new Exception("Firewall changes need administrator rights. Use “Restart as Administrator”.");
        }

        /// <summary>Replaces every rule in the V2Link group with the given lists.</summary>
        /// ips: IPs / CIDRs / ranges to block (both directions)
        /// apps: program paths whose internet access is blocked
        /// ports: [{port, proto}] inbound ports to close
        public static int Sync(List<string> ips, List<string> apps, List<Dictionary<string, object>> ports)
        {
            Need();
            lock (L)
            {
                var pol = Policy();
                RemoveGroup(pol, Group);
                int n = 0;
                // Windows accepts up to ~1000 addresses per rule; chunk to be safe
                var valid = ips.Select(NormalizeAddress).Where(x => x != null).Distinct().ToList();
                for (int i = 0; i < valid.Count; i += 400)
                {
                    var chunk = string.Join(",", valid.Skip(i).Take(400));
                    string suffix = valid.Count > 400 ? $" ({i / 400 + 1})" : "";
                    Add((object)pol, $"V2Link · Blocked IPs out{suffix}", OUT, BLOCK, r => r.RemoteAddresses = chunk);
                    Add((object)pol, $"V2Link · Blocked IPs in{suffix}", IN, BLOCK, r => r.RemoteAddresses = chunk);
                    n += 2;
                }
                foreach (var app in apps.Distinct(StringComparer.OrdinalIgnoreCase))
                {
                    if (!File.Exists(app)) continue;
                    var name = Path.GetFileName(app);
                    Add((object)pol, $"V2Link · Block {name} out", OUT, BLOCK, r => r.ApplicationName = app);
                    Add((object)pol, $"V2Link · Block {name} in", IN, BLOCK, r => r.ApplicationName = app);
                    n += 2;
                }
                foreach (var p in ports)
                {
                    int port = p.Int("port");
                    if (port <= 0 || port > 65535) continue;
                    var proto = (p.Str("proto", "TCP") ?? "TCP").ToUpperInvariant();
                    foreach (var pr in proto == "ANY" ? new[] { "TCP", "UDP" } : new[] { proto })
                    {
                        Add((object)pol, $"V2Link · Close port {pr} {port}", IN, BLOCK, r =>
                        {
                            r.Protocol = pr == "UDP" ? 17 : 6;
                            r.LocalPorts = port.ToString();
                        });
                        n++;
                    }
                }
                Log.Write($"Firewall synced: {n} rules");
                return n;
            }
        }

        static void Add(object polObj, string name, int dir, int action, Action<dynamic> set)
        {
            dynamic pol = polObj;
            dynamic r = NewRule();
            r.Name = name;
            r.Description = "Created by V2Link. Remove it from V2Link → Firewall.";
            r.Grouping = name.Contains("Kill Switch") ? KsGroup : Group;
            r.Direction = dir;
            r.Action = action;
            r.Protocol = ANY;
            r.Profiles = ALL_PROFILES;
            set(r);
            r.Enabled = true;
            pol.Rules.Add(r);
        }

        /// <summary>
        /// Lets a program through Windows Firewall in both directions. Windows itself adds block rules when somebody closes its
        /// "allow this app?" question, and those win over every allow rule: friends can't join, and hosting fails.
        /// </summary>
        public static int AllowProgram(string exe, string name)
        {
            if (!Sys.IsAdmin) throw new Exception("Changing Windows Firewall needs administrator rights.");
            if (!File.Exists(exe)) throw new Exception("The program was not found: " + exe);
            dynamic pol = Policy();
            var bad = new List<string>(); bool have = false; var mine = "V2Link game: " + name;
            foreach (dynamic r in pol.Rules)
            {
                string app = null; try { app = r.ApplicationName; } catch { }
                if (app == null || !string.Equals(Environment.ExpandEnvironmentVariables(app), exe, StringComparison.OrdinalIgnoreCase)) continue;
                if ((int)r.Action == 0 && (bool)r.Enabled && (int)r.Direction == 1) { r.Enabled = false; bad.Add((string)r.Name); } // switched off, not deleted
                else if ((string)r.Name == mine) have = true;
            }
            if (!have)
            {
                dynamic n = NewRule();
                n.Name = mine; n.Description = "Added by V2Link (Games)"; n.Grouping = "V2Link Games"; n.ApplicationName = exe;
                n.Direction = 1; n.Action = 1; n.Profiles = 0x7fffffff; n.Enabled = true;
                pol.Rules.Add(n);
            }
            Log.Write($"Windows Firewall lets {Path.GetFileName(exe)} in" + (bad.Count > 0 ? $"; {bad.Count} block rule(s) switched off" : ""));
            return bad.Count;
        }

        static void RemoveGroup(dynamic pol, string group)
        {
            var names = new List<string>();
            foreach (dynamic r in pol.Rules)
            {
                try { if ((string)r.Grouping == group) names.Add((string)r.Name); } catch { }
            }
            foreach (var n in names.Distinct())
            {
                for (int guard = 0; guard < 50; guard++)
                {
                    try { pol.Rules.Remove(n); } catch { break; }
                    if (!Exists(pol, n)) break;
                }
            }
        }

        static bool Exists(dynamic pol, string name)
        {
            try { var x = pol.Rules.Item(name); return x != null; } catch { return false; }
        }

        /// <summary>Accepts 1.2.3.4, 1.2.3.0/24, 1.2.3.4-1.2.3.9 and IPv6 forms; returns null when invalid.</summary>
        public static string NormalizeAddress(string s)
        {
            s = (s ?? "").Trim();
            if (s.Length == 0) return null;
            if (s.Contains("-"))
            {
                var parts = s.Split('-');
                return parts.Length == 2 && System.Net.IPAddress.TryParse(parts[0].Trim(), out _) && System.Net.IPAddress.TryParse(parts[1].Trim(), out _)
                    ? parts[0].Trim() + "-" + parts[1].Trim() : null;
            }
            var ip = s.Split('/')[0];
            if (!System.Net.IPAddress.TryParse(ip, out var a)) return null;
            if (s.Contains("/"))
            {
                if (!int.TryParse(s.Split('/')[1], out int pf) || pf < 0 || pf > (a.AddressFamily == System.Net.Sockets.AddressFamily.InterNetworkV6 ? 128 : 32)) return null;
            }
            return s;
        }

        /// <summary>Rules in the V2Link groups (for display / verification).</summary>
        public static List<Dictionary<string, object>> List()
        {
            var res = new List<Dictionary<string, object>>();
            if (!Sys.IsAdmin) return res;
            try
            {
                var pol = Policy();
                foreach (dynamic r in pol.Rules)
                {
                    string g;
                    try { g = r.Grouping; } catch { continue; }
                    if (g != Group && g != KsGroup) continue;
                    res.Add(new Dictionary<string, object>
                    {
                        ["name"] = (string)r.Name, ["group"] = g, ["dir"] = (int)r.Direction == IN ? "in" : "out",
                        ["action"] = (int)r.Action == ALLOW ? "allow" : "block", ["enabled"] = (bool)r.Enabled,
                    });
                }
            }
            catch (Exception e) { Log.Error("Firewall.List", e); }
            return res;
        }

        // ---------------- Kill switch ----------------
        public static bool KillSwitchOn => File.Exists(KsFile);

        /// <summary>
        /// Blocks all outbound traffic except: Xray (the tunnel), V2Link, the TUN adapter, LAN, DHCP,
        /// optionally DNS, and user-chosen apps. Previous firewall policy is saved and restored later.
        /// </summary>
        public static void KillSwitch(bool on, List<string> allowApps, bool allowLan, bool allowDns, List<string> tunAddresses)
        {
            Need();
            lock (L)
            {
                var pol = Policy();
                if (!on)
                {
                    RemoveGroup(pol, KsGroup);
                    if (File.Exists(KsFile))
                    {
                        try
                        {
                            var saved = Json.Obj(File.ReadAllText(KsFile));
                            foreach (var prof in new[] { "domainprofile", "privateprofile", "publicprofile" })
                            {
                                var pval = saved.Str(prof);
                                if (!string.IsNullOrEmpty(pval)) Netsh($"advfirewall set {prof} firewallpolicy {pval}");
                            }
                        }
                        catch (Exception e)
                        {
                            Log.Error("KillSwitch.Restore", e);
                            Netsh("advfirewall set allprofiles firewallpolicy blockinbound,allowoutbound");
                        }
                        File.Delete(KsFile);
                    }
                    Log.Write("Kill switch off");
                    return;
                }

                if (!File.Exists(KsFile))
                {
                    var saved = CurrentPolicies();
                    Sys.WriteAtomic(KsFile, Json.Stringify(saved));
                }
                RemoveGroup(pol, KsGroup);
                var programs = new List<string> { Paths.Xray, Paths.XrayTest, Paths.ExePath };
                programs.AddRange(allowApps.Where(File.Exists));
                foreach (var app in programs.Distinct(StringComparer.OrdinalIgnoreCase))
                {
                    var a = app;
                    Add((object)pol, $"V2Link Kill Switch · Allow {Path.GetFileName(a)}", OUT, ALLOW, r => r.ApplicationName = a);
                }
                if (tunAddresses != null && tunAddresses.Count > 0)
                {
                    var addrs = string.Join(",", tunAddresses);
                    Add((object)pol, "V2Link Kill Switch · Allow TUN", OUT, ALLOW, r => r.LocalAddresses = addrs);
                }
                if (allowLan)
                    Add((object)pol, "V2Link Kill Switch · Allow LAN", OUT, ALLOW, r => r.RemoteAddresses = "LocalSubnet,10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,169.254.0.0/16,fe80::/10,fc00::/7,224.0.0.0/4,255.255.255.255");
                Add((object)pol, "V2Link Kill Switch · Allow DHCP", OUT, ALLOW, r => { r.Protocol = 17; r.RemotePorts = "67,547"; });
                if (allowDns)
                    Add((object)pol, "V2Link Kill Switch · Allow DNS", OUT, ALLOW, r => { r.Protocol = 17; r.RemotePorts = "53"; });
                Netsh("advfirewall set allprofiles firewallpolicy blockinbound,blockoutbound");
                Log.Write("Kill switch on");
            }
        }

        static Dictionary<string, object> CurrentPolicies()
        {
            var d = new Dictionary<string, object>();
            var text = Netsh("advfirewall show allprofiles firewallpolicy");
            // output: "Domain Profile Settings:" ... "Firewall Policy    BlockInbound,AllowOutbound"
            string current = null;
            foreach (var raw in text.Split('\n'))
            {
                var line = raw.Trim();
                if (line.StartsWith("Domain Profile")) current = "domainprofile";
                else if (line.StartsWith("Private Profile")) current = "privateprofile";
                else if (line.StartsWith("Public Profile")) current = "publicprofile";
                var m = Regex.Match(line, @"^Firewall Policy\s+(\S+)");
                if (m.Success && current != null) d[current] = m.Groups[1].Value.ToLowerInvariant();
            }
            foreach (var k in new[] { "domainprofile", "privateprofile", "publicprofile" })
                if (!d.ContainsKey(k)) d[k] = "blockinbound,allowoutbound";
            return d;
        }

        static string Netsh(string args)
        {
            var psi = new ProcessStartInfo("netsh.exe", args)
            {
                UseShellExecute = false, CreateNoWindow = true, RedirectStandardOutput = true, RedirectStandardError = true,
                StandardOutputEncoding = Encoding.UTF8,
            };
            using (var p = Process.Start(psi))
            {
                var o = p.StandardOutput.ReadToEnd();
                p.WaitForExit(15000);
                if (p.ExitCode != 0) Log.Write($"netsh {args} → {p.ExitCode}: {o.Trim()}");
                return o;
            }
        }

        /// <summary>Removes everything V2Link added (used by "Reset firewall" and uninstall).</summary>
        public static void RemoveAll()
        {
            Need();
            KillSwitch(false, new List<string>(), false, false, null);
            lock (L) RemoveGroup(Policy(), Group);
        }
    }
}
