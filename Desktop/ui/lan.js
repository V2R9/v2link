// V2Link LAN — a private network between friends (like Radmin VPN), built on Xray.
// One PC hosts (it must be reachable from the internet); friends join with an invite.
// Every member gets a virtual IP 10.77.<net>.<n>: the host is .1, members .2, .3, …
// Members reach the host and each other through the host; the host reaches members through VLESS reverse tunnels.
// Each member has two ids: one to send its own traffic, one that registers its reverse tunnel (Xray 26 keeps them apart).
(function (root) {
  'use strict';

  const PRIVATE = ['10.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '169.254.0.0/16', '100.64.0.0/10', 'fc00::/7', 'fe80::/10'];
  const LOOPBACK = ['127.0.0.0/8', '::1/128'];
  const LOCAL_IN = ['lan-tun', 'lan-socks', 'lan-http'];

  const ipOf = (net, n) => `10.77.${net}.${n}`;
  const b64u = (s) => btoa(unescape(encodeURIComponent(s))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  const unb64u = (s) => decodeURIComponent(escape(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((s.length + 3) % 4))));

  // ---- invites ----
  function makeInvite(host, member, publicAddr) {
    return 'v2lan://' + b64u(JSON.stringify({
      v: 1, n: host.name || 'V2Link LAN', a: publicAddr, p: Number(host.port), u: member.uuid, r: member.ruuid,
      k: host.publicKey, s: host.shortId, h: host.sni, net: host.net, me: member.n, mp: host.metricsPort || 0, inet: !!host.shareInternet,
    }));
  }
  function parseInvite(text) {
    const m = String(text || '').trim().match(/v2lan:\/\/([A-Za-z0-9_-]+)/);
    if (!m) throw new Error('This is not a V2Link LAN invite. It starts with v2lan://');
    let j;
    try { j = JSON.parse(unb64u(m[1])); } catch (e) { throw new Error('The invite is damaged. Ask your friend to copy it again.'); }
    if (!j.a || !j.p || !j.u || !j.k || !j.net || !j.me) throw new Error('The invite is incomplete. Ask your friend to copy it again.');
    return {
      name: j.n, addr: j.a, port: Number(j.p), uuid: j.u, ruuid: j.r || '', pbk: j.k, sid: j.s || '', sni: j.h || 'www.microsoft.com',
      net: Number(j.net), me: Number(j.me), metricsPort: Number(j.mp) || 0, inet: !!j.inet,
    };
  }
  // A normal vless:// link for the same member: use the host's internet as a VPN server (in V2Link or any Xray app)
  function vpnLink(host, member, publicAddr) {
    const q = new URLSearchParams({ encryption: 'none', security: 'reality', sni: host.sni, fp: 'chrome', pbk: host.publicKey, sid: host.shortId, type: 'tcp' });
    const a = publicAddr.includes(':') ? `[${publicAddr}]` : publicAddr;
    return `vless://${member.uuid}@${a}:${host.port}?${q}#${encodeURIComponent((host.name || 'LAN') + ' · ' + (member.name || 'friend'))}`;
  }
  // the host's internet as a VPN server, from an invite (when the host shares it)
  function inviteVpnLink(j) {
    const q = new URLSearchParams({ encryption: 'none', security: 'reality', sni: j.sni, fp: 'chrome', pbk: j.pbk, sid: j.sid, type: 'tcp' });
    const a = j.addr.includes(':') ? `[${j.addr}]` : j.addr;
    return `vless://${j.uuid}@${a}:${j.port}?${q}#${encodeURIComponent((j.name || 'LAN') + ' (internet)')}`;
  }

  function joinedOutbound(j, tag, reverseTag) {
    return {
      tag, protocol: 'vless',
      settings: { address: j.addr, port: Number(j.port), id: reverseTag ? j.ruuid : j.uuid, encryption: 'none', ...(reverseTag ? { reverse: { tag: reverseTag } } : {}) },
      streamSettings: { network: 'tcp', security: 'reality', realitySettings: { serverName: j.sni, publicKey: j.pbk, shortId: j.sid, fingerprint: 'chrome' } },
      // one warm connection for all traffic to the network (the reverse tunnel keeps its own)
      ...(reverseTag ? {} : { mux: { enabled: true, concurrency: 8, xudpConcurrency: 16 } }),
    };
  }

  // ---- the LAN Xray config ----
  // lan: { host: {enabled,name,port,net,privateKey,publicKey,shortId,sni,members:[{id,name,uuid,n,enabled}],shareInternet,shareLan,metricsPort},
  //        joined: [{id,name,addr,port,uuid,pbk,sid,sni,net,me,enabled,exposeMe}], socksPort, httpPort, metricsPort }
  function buildConfig(lan, opts) {
    opts = opts || {};
    const host = lan.host && lan.host.enabled ? lan.host : null;
    const joined = (lan.joined || []).filter((j) => j.enabled !== false);
    const members = host ? (host.members || []).filter((m) => m.enabled !== false) : [];
    const inbounds = [], outbounds = [], rules = [];
    const nets = [];
    // V2Link's own local ports (proxy, tests, stats) stay private even though the LAN can reach this PC
    const privatePorts = (opts.privatePorts || []).filter(Boolean).join(',');
    const guard = (inTags, ip) => { if (privatePorts) rules.push({ type: 'field', inboundTag: inTags, ip: [ip + '/32'], port: privatePorts, outboundTag: 'block' }); };

    inbounds.push({ tag: 'lan-socks', listen: '127.0.0.1', port: Number(lan.socksPort) || 10820, protocol: 'socks', settings: { auth: 'noauth', udp: true } });
    inbounds.push({ tag: 'lan-http', listen: '127.0.0.1', port: Number(lan.httpPort) || 10821, protocol: 'http', settings: {} });

    if (host) {
      nets.push({ net: host.net, me: 1 });
      inbounds.push({
        tag: 'lan-in', listen: host.listen || '0.0.0.0', port: Number(host.port), protocol: 'vless',
        settings: {
          decryption: 'none',
          clients: members.flatMap((m) => [{ id: m.uuid, email: 'm' + m.n }, ...(m.ruuid ? [{ id: m.ruuid, email: 'r' + m.n, reverse: { tag: 'portal-' + m.n } }] : [])]),
        },
        streamSettings: { network: 'tcp', security: 'reality', realitySettings: { target: host.sni + ':443', serverNames: [host.sni], privateKey: host.privateKey, shortIds: [host.shortId] } },
      });
      // the host itself, then each member (through its reverse tunnel)
      guard(['lan-in'], ipOf(host.net, 1));
      rules.push({ type: 'field', inboundTag: ['lan-in', ...LOCAL_IN], ip: [ipOf(host.net, 1) + '/32'], outboundTag: 'to-me' });
      for (const m of members) rules.push({ type: 'field', inboundTag: ['lan-in', ...LOCAL_IN], ip: [ipOf(host.net, m.n) + '/32'], outboundTag: 'portal-' + m.n });
      rules.push({ type: 'field', inboundTag: ['lan-in'], ip: [`10.77.${host.net}.0/24`, ...LOOPBACK], outboundTag: 'block' });
      // the host's home network (router, NAS, printers) and its internet are each shared only when allowed
      rules.push({ type: 'field', inboundTag: ['lan-in'], ip: PRIVATE, outboundTag: host.shareLan ? 'direct' : 'block' });
      rules.push({ type: 'field', inboundTag: ['lan-in'], outboundTag: host.shareInternet ? 'direct' : 'block' });
    }

    joined.forEach((j, i) => {
      if (host && j.net === host.net) return; // can't be in your own network twice
      const k = 'j' + i;
      nets.push({ net: j.net, me: j.me });
      outbounds.push(joinedOutbound(j, 'lan-' + k));
      if (j.exposeMe !== false && j.ruuid) {
        // registers this PC's reverse tunnel at the host; whatever the network sends back arrives as inbound "back-<k>"
        outbounds.push(joinedOutbound(j, 'rev-' + k, 'back-' + k));
        guard(['back-' + k], ipOf(j.net, j.me));
        rules.push({ type: 'field', inboundTag: ['back-' + k], ip: [ipOf(j.net, j.me) + '/32'], outboundTag: 'to-me' });
        rules.push({ type: 'field', inboundTag: ['back-' + k], outboundTag: 'block' });
      }
      rules.push({ type: 'field', inboundTag: LOCAL_IN, ip: [ipOf(j.net, j.me) + '/32'], outboundTag: 'to-me' });
      rules.push({ type: 'field', inboundTag: LOCAL_IN, ip: [`10.77.${j.net}.0/24`], outboundTag: 'lan-' + k });
    });
    rules.push({ type: 'field', inboundTag: LOCAL_IN, outboundTag: 'block' });

    if (opts.tun && nets.length) {
      inbounds.push({
        tag: 'lan-tun', protocol: 'tun',
        settings: {
          name: 'V2Link LAN', desc: 'V2Link LAN', mtu: 1400,
          gateway: nets.map((x) => ipOf(x.net, x.me) + '/24'),
          autoSystemRoutingTable: nets.map((x) => `10.77.${x.net}.0/24`),
          autoOutboundsInterface: 'auto',
        },
      });
    }

    // the first outbound is the default: keep it a blackhole so nothing unexpected leaves through a tunnel
    outbounds.unshift({ tag: 'block', protocol: 'blackhole' });
    outbounds.push({ tag: 'direct', protocol: 'freedom' });
    outbounds.push({ tag: 'to-me', protocol: 'freedom', settings: { redirect: '127.0.0.1:0', finalRules: [{ action: 'allow', ip: ['127.0.0.1'] }] } });

    return {
      log: { loglevel: opts.logLevel || 'warning', access: 'none' },
      stats: {},
      metrics: { tag: 'metrics', listen: '127.0.0.1:' + (Number(lan.metricsPort) || 10822) },
      policy: { levels: { 0: { statsUserUplink: true, statsUserDownlink: true } }, system: { statsOutboundUplink: true, statsOutboundDownlink: true } },
      inbounds, outbounds,
      routing: { domainStrategy: 'AsIs', rules },
    };
  }

  const randomNet = () => 2 + Math.floor(Math.random() * 250);
  const randomPort = () => 20000 + Math.floor(Math.random() * 40000);
  const randomHex = (n) => [...crypto.getRandomValues(new Uint8Array(n))].map((b) => b.toString(16).padStart(2, '0')).join('');
  function uuid() {
    if (crypto.randomUUID) return crypto.randomUUID();
    const h = randomHex(16).split('');
    h[12] = '4'; h[16] = '89ab'[parseInt(h[16], 16) & 3];
    const s = h.join('');
    return `${s.slice(0, 8)}-${s.slice(8, 12)}-${s.slice(12, 16)}-${s.slice(16, 20)}-${s.slice(20)}`;
  }

  root.V2Lan = { buildConfig, makeInvite, parseInvite, vpnLink, inviteVpnLink, ipOf, randomNet, randomPort, randomHex, uuid };
})(typeof self !== 'undefined' ? self : globalThis);
