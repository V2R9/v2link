// LAN Party page: V2Link's own network between friends (MeshEngine.cs). The settings live in state.mesh; the engine
// reports who is there and how good the way to them is.
'use strict';
const MESH_SERVERS = ['broker.emqx.io:8883', 'broker.hivemq.com:8883', 'test.mosquitto.org:8886'];
const MESH_DEFAULT = { on: false, nick: '', port: 0, mtu: 1300, path: 'auto', relay: true, upnp: true, files: false, rdp: false, priority: true, presence: true, servers: MESH_SERVERS, blocked: [], nets: [] };
rt.mesh = { nets: [], servers: [] }; rt.meshChat = {}; rt.meshFiles = []; rt.meshUnread = {};
const M = () => (state.mesh = { ...MESH_DEFAULT, ...(state.mesh || {}) });
const meshIpOk = (ip) => /^10\.66\.\d{1,3}\.\d{1,3}$/.test(ip || '');

// ---------- engine ----------
let meshTimer = null;
function meshApply(soon = 250) { clearTimeout(meshTimer); meshTimer = setTimeout(meshApplyNow, soon); }
async function meshApplyNow() {
  const m = M(), pp = Number(S().probePort) || 10816;
  try {
    rt.mesh = await api('meshSet', { ...m, on: m.on && m.nets.some((n) => n.on !== false), nick: m.nick || rt.info.user || '', servers: m.servers.length ? m.servers : MESH_SERVERS, vpnSocks: pp + 2, vpnHttp: pp });
    rt.meshError = null;
  } catch (e) { rt.meshError = e.message; }
  renderMesh();
}
async function meshLoad() { try { rt.mesh = await api('meshGet'); } catch (e) { return; } renderMesh(); }
const meshNet = () => { const m = M(); return m.nets.find((n) => n.id === rt.meshOpen) || m.nets[0] || null; };
const liveNet = (id) => (rt.mesh.nets || []).find((n) => n.id === id) || { members: [] };
const meshMember = (net, id) => liveNet(net).members.find((x) => x.id === id);

// ---------- drawing ----------
const PATH_TEXT = { lan: 'same home network', direct: 'straight to them', vpn: 'through your VPN server', relay: 'through a friend' };
const NAT_TEXT = { public: ['Friends can always reach you', 'on'], open: ['Router lets friends in', 'on'], strict: ['Strict router', 'warn'], unknown: ['Checking your router…', ''], off: ['No internet', 'warn'] };
const quality = (m) => { const p = m.ping < 0 ? 999 : m.ping + (m.loss || 0) * 12; return p < 60 ? 4 : p < 120 ? 3 : p < 220 ? 2 : 1; };
const hue = (id) => `hsl(${(parseInt(String(id).slice(0, 6), 16) * 137) % 360} 40% 44%)`;
function meshBadge() { const n = (rt.mesh.nets || []).reduce((a, x) => a + x.members.filter((m) => m.online).length, 0), b = $('navLan'), un = Object.values(rt.meshUnread).reduce((a, x) => a + x, 0); b.className = un ? 'hot' : rt.mesh.on ? 'live' : ''; b.textContent = un || (rt.mesh.on ? n || 'on' : state.lan && state.lan.on && rt.lanRunning ? 'on' : ''); }

function renderMesh() {
  meshBadge();
  if (rt.page !== 'lan') return;
  const m = M(), E = rt.mesh, net = meshNet();
  // problems worth a button
  const noAdapter = E.on && !E.adapter;
  $('meshBanner').innerHTML = rt.meshError ? `<div class="alert">${esc(rt.meshError)}</div>` : noAdapter && !rt.info.admin ? `<div class="banner"><div class="banner-text"><b>Games need the network adapter</b><span>You can already chat and send files. For games, V2Link has to run as administrator.</span></div><button class="btn filled" id="meshAdmin">Restart as administrator</button></div>`
    : noAdapter && E.adapterError ? `<div class="alert">The network adapter did not start: ${esc(E.adapterError)}</div>` : state.firewall.killSwitch && !state.firewall.ksLan && E.on ? `<div class="banner"><div class="banner-text"><b>The kill switch hides your friends</b><span>Allow the home network in Firewall, Kill switch.</span></div><button class="btn gray" data-go2="firewall:kill">Open</button></div>` : '';
  if ($('meshAdmin')) $('meshAdmin').onclick = () => elevate(rt.connected);
  $$('[data-go2]', $('meshBanner')).forEach((b) => { b.onclick = () => go(b.dataset.go2); });
  // this PC
  const nat = NAT_TEXT[E.nat] || NAT_TEXT.unknown, meeting = (E.servers || []).filter((s) => s.on).length;
  $('meshMe').innerHTML = `<div class="grow"><small class="muted">${esc(m.nick || rt.info.user || 'This PC')}</small><br>${E.on ? `<button class="me-ip" id="meshIp" title="Copy your address">${esc(E.ip || '…')}</button>` : `<span class="me-ip muted">${m.nets.length ? 'Off' : 'No network yet'}</span>`}
    <div class="me-facts">${E.on ? `<span class="badge ${nat[1]}" style="margin:0">${nat[0]}</span><span class="badge ${meeting ? 'on' : 'warn'}" style="margin:0">${meeting ? 'Friends can find you' : 'Looking for a meeting server…'}</span>${E.adapter ? '<span class="badge on" style="margin:0">Ready for games</span>' : ''}${E.vpn ? '<span class="badge" style="margin:0">VPN server as second way</span>' : ''}` : `<span class="muted">${m.nets.length ? 'Turn it on to see your friends.' : 'Everyone in a network gets an address like 10.66.12.7, and games see each other as if on one cable.'}</span>`}</div></div>
    ${m.nets.length ? `<span class="switch"><input type="checkbox" id="meshOn" ${m.on ? 'checked' : ''}><i></i></span>` : ''}`;
  if ($('meshIp')) $('meshIp').onclick = () => copy(E.ip);
  if ($('meshOn')) $('meshOn').onchange = (e) => { M().on = e.target.checked; save(); meshApply(0); };
  // settings fold
  for (const [id, k] of [['meshRelay', 'relay'], ['meshUpnp', 'upnp'], ['meshPresence', 'presence'], ['meshShare', 'files'], ['meshRdp', 'rdp'], ['meshPriority', 'priority']]) $(id).checked = !!m[k];
  for (const [id, v] of [['meshNick', m.nick], ['meshPort', m.port], ['meshMtu', m.mtu], ['meshPath', m.path], ['meshServers', m.servers.join('\n')]]) if (document.activeElement !== $(id)) $(id).value = v;
  $('meshNick').placeholder = rt.info.user || 'Player';

  const body = $('meshBody');
  if (!net) {
    if (body.dataset.k !== 'empty') { body.dataset.k = 'empty'; body.innerHTML = `<div class="steps" style="margin-top:14px">
      <div class="group step">${icon('plus')}<b>1. Make a network</b><p>Give it a name. V2Link makes a strong password for it.</p><button class="btn filled" data-m="new">New network</button></div>
      <div class="group step">${icon('link')}<b>2. Send the invite</b><p>Friends click the link or paste it into Join. They need V2Link too.</p><button class="btn tinted" data-m="join">I have an invite</button></div>
      <div class="group step">${icon('pad')}<b>3. Play</b><p>Open the game, choose LAN or “join by address”, and use your friend’s address.</p></div></div>
      <div class="footnote">Works with games that have LAN or direct-address play, such as Minecraft, Counter-Strike, Terraria, Valheim, Left 4 Dead and Age of Empires. Friends connect straight to each other, everything is encrypted, and nothing is limited or paid.</div>`; $$('[data-m]', body).forEach((b) => { b.onclick = b.dataset.m === 'new' ? meshCreate : meshJoinSheet; }); }
    return;
  }
  const L = liveNet(net.id), members = L.members || [], key = `net:${net.id}`;
  if (body.dataset.k !== key) {
    body.dataset.k = key;
    body.innerHTML = `<div class="mesh-tabs" id="meshTabs"></div><div class="mesh-grid"><div class="group"><div class="card-head"><b id="meshName"></b><button class="btn tinted small" id="meshInvite">${icon('link')}Invite</button><button class="mini" id="meshNetMenu" title="More">${icon('more')}</button></div><div class="members" id="meshMembers"></div></div>
      <div class="group"><div class="card-head"><b id="chatTitle">Chat</b><button class="mini" id="chatTo" title="Write to one friend">${icon('user')}</button></div><div id="meshOffers"></div><div class="chat" id="chatBox"></div><div class="chat-send"><button class="icon-btn" id="chatFile" title="Send a file">${icon('clip')}</button><input type="text" id="chatInput" placeholder="Write to everyone" maxlength="4000"><button class="icon-btn filled" id="chatGo" title="Send">${icon('send')}</button></div></div></div>`;
    $('meshInvite').onclick = () => meshInvite(net); $('meshNetMenu').onclick = (e) => netMenu(net, e.clientX, e.clientY);
    $('chatGo').onclick = chatSend; $('chatInput').onkeydown = (e) => { if (e.key === 'Enter') chatSend(); };
    $('chatTo').onclick = (e) => { const on = liveNet(net.id).members.filter((x) => x.online); showMenu(e.clientX - 180, e.clientY, [{ head: 'Write to' }, { label: 'Everyone', icon: 'more', action: () => chatWith(null) }, ...on.map((x) => ({ label: x.nick, icon: 'vpn', action: () => chatWith(x.id) }))]); };
    $('chatFile').onclick = (e) => { const on = liveNet(net.id).members.filter((x) => x.online); if (!on.length) { toast('Nobody is online'); return; } if (on.length === 1) return meshFile(net.id, on[0]); showMenu(e.clientX, e.clientY - 40 * on.length, [{ head: 'Send a file to' }, ...on.map((x) => ({ label: x.nick, icon: 'folder', action: () => meshFile(net.id, x) }))]); };
    rt.chatTo = null; chatLoad(net.id);
  }
  rt.meshUnread[net.id] = 0;
  $('meshTabs').innerHTML = m.nets.map((n) => { const on = liveNet(n.id).members.filter((x) => x.online).length; return `<button class="mesh-tab${n.id === net.id ? ' active' : ''}" data-n="${esc(n.id)}"><span class="sdot ${n.on === false || !E.on ? '' : on ? 'on' : 'wait'}"></span>${esc(n.name)}<small>${n.on === false ? 'off' : E.on ? on + 1 + ' online' : ''}</small>${rt.meshUnread[n.id] ? '<em class="badge warn" style="margin:0">new</em>' : ''}</button>`; }).join('');
  $$('[data-n]', $('meshTabs')).forEach((b) => { b.onclick = () => { rt.meshOpen = b.dataset.n; renderMesh(); }; });
  $('meshName').textContent = net.name;
  const row = (x) => {
    const best = quality(x), sub = x.online ? [x.ip, x.via ? `through ${x.via}` : PATH_TEXT[x.path] || '', x.game ? `playing ${x.game}` : ''].filter(Boolean).join(' · ') : x.trying ? `${x.ip} · connecting…` : `${x.ip} · offline`;
    return `<div class="member${x.online ? ' on' : ''}" data-u="${esc(x.id)}"><span class="face" style="--h:${hue(x.id)}">${esc((x.nick || '?')[0].toUpperCase())}</span><div class="grow"><b>${esc(x.nick)}</b>${x.blocked ? '<span class="badge warn">blocked</span>' : ''}<div class="row-sub one-line">${esc(sub)}</div></div>${x.online ? `<div class="link"><b>${x.ping < 0 ? '…' : x.ping + ' ms'}</b>${x.loss ? `<span class="${x.loss > 4 ? 'bad' : 'mid'}">${x.loss}% lost</span>` : 'nothing lost'}</div><span class="bars s${best}"><i></i><i></i><i></i><i></i></span>` : ''}</div>`;
  };
  $('meshMembers').innerHTML = `<div class="member${E.on ? ' on' : ''}"><span class="face" style="--h:var(--card-3);color:var(--label)">${esc((m.nick || rt.info.user || 'Y')[0].toUpperCase())}</span><div class="grow"><b>${esc(m.nick || rt.info.user || 'You')}</b><span class="badge">you</span><div class="row-sub">${esc(E.ip || '')}</div></div></div>` + members.map(row).join('')
    + (members.length ? '' : `<div class="empty-row" style="padding:26px 20px">${E.on ? 'Nobody else is here yet. Send the invite to your friends; they appear by themselves, usually within 10 seconds.' : 'Turn the network on to see who is here.'}</div>`);
  $$('[data-u]', $('meshMembers')).forEach((r) => { const open = (e) => { e.preventDefault(); const x = meshMember(net.id, r.dataset.u); if (x) friendMenu(net, x, e.clientX, e.clientY); }; r.onclick = open; r.oncontextmenu = open; });
  renderOffers();
}

// ---------- friends ----------
function friendMenu(net, x, px, py) {
  showMenu(px, py, [
    { head: `${x.nick} · ${x.ip}` },
    { label: 'Copy the address', icon: 'copy', action: () => copy(x.ip) },
    { label: 'Write privately', icon: 'web', disabled: !x.online, action: () => { chatWith(x.id); $('chatInput').focus(); } },
    { label: 'Send a file…', icon: 'folder', disabled: !x.online, action: () => meshFile(net.id, x) }, '-',
    { label: 'Open shared folders', icon: 'folder', disabled: !x.online, action: () => api('meshOpen', { ip: x.ip, what: 'share' }).catch((e) => toast(e.message, 'err')) },
    { label: 'Remote Desktop', icon: 'direct', disabled: !x.online, action: () => api('meshOpen', { ip: x.ip, what: 'rdp' }).catch((e) => toast(e.message, 'err')) },
    { label: 'Quality of the way', icon: 'more', disabled: !x.online, action: () => confirmBox(x.nick, wayText(x), { ok: 'Close', cancel: null }) }, '-',
    { label: x.blocked ? 'Unblock' : 'Block', icon: x.blocked ? 'unlock' : 'block', danger: !x.blocked, action: () => { const m = M(); m.blocked = x.blocked ? m.blocked.filter((i) => i !== x.id) : [...m.blocked, x.id]; save(); meshApply(0); toast(x.blocked ? `${x.nick} is unblocked` : `${x.nick} can’t reach this PC any more`); } },
  ]);
}
function wayText(x) {
  const lines = [`Way: ${x.via ? 'through ' + x.via : PATH_TEXT[x.path] || 'unknown'}`, `Ping: ${x.ping < 0 ? 'measuring' : x.ping + ' ms'}, changes by ${x.jitter} ms`, `Lost packets: ${x.loss}%${x.twice ? ' (small packets are sent twice to hide it)' : ''}`, `Received ${bytes(x.rx)}, sent ${bytes(x.tx)}`, `Together for ${duration((x.seconds || 0) * 1000)}`];
  if (x.path === 'vpn') lines.push('', 'Your routers don’t let you reach each other directly, so the packets take the longer way through your VPN server. If one of you can turn on UPnP in the router, the ping drops.');
  if (x.path === 'relay') lines.push('', 'The packets go through another member. They stay encrypted, that member can’t read them.');
  return lines.join('\n');
}

// ---------- networks ----------
const PASS_CHARS = 'abcdefghjkmnpqrstuvwxyz23456789';
function strongPass() { const b = crypto.getRandomValues(new Uint8Array(20)); return [...b].map((x, i) => (i && i % 5 === 0 ? '-' : '') + PASS_CHARS[x % PASS_CHARS.length]).join(''); }
function meshAdd(name, pass, servers) {
  const m = M(), same = m.nets.find((n) => n.name === name && n.pass === pass);
  if (same) { rt.meshOpen = same.id; same.on = true; m.on = true; } else { const n = { id: uid(), name, pass, on: true }; m.nets.push(n); rt.meshOpen = n.id; m.on = true; }
  for (const s of servers || []) if (/^[a-z0-9.-]+:\d+$/i.test(s) && !m.servers.includes(s)) m.servers.push(s);
  save(); go('lan'); meshApply(0);
}
function meshCreate() {
  inputSheet('New network', [{ id: 'n', label: 'Name', placeholder: 'Friday games' }, { id: 'p', label: 'Password', placeholder: 'made for you' }], 'Friends need the same name and password. The invite carries both, so nobody has to type them.', (v) => {
    const name = v.n.trim(), pass = v.p.trim() || strongPass();
    if (name.length < 2) { toast('Give the network a name', 'err'); return false; }
    if (pass.length < 8) { toast('The password needs at least 8 characters', 'err'); return false; }
    meshAdd(name, pass); setTimeout(() => meshInvite(meshNet()), 250);
  });
  $('inSave').textContent = 'Create';
}
function meshJoinSheet() {
  inputSheet('Join a network', [{ id: 'i', label: 'Invite', placeholder: 'v2net://…' }, { id: 'n', label: 'or name', placeholder: '' }, { id: 'p', label: 'and password', placeholder: '' }], 'Only join networks of people you trust: they can reach the games and servers on this PC.', (v) => {
    if (v.i.trim()) return /^v2lan:/i.test(v.i.trim()) ? (joinInvite(v.i.trim()), true) : meshInviteOpen(v.i);
    if (!v.n.trim() || !v.p.trim()) { toast('Paste an invite, or type the name and the password', 'err'); return false; }
    meshAdd(v.n.trim(), v.p.trim()); return true;
  });
  $('inSave').textContent = 'Join';
}
const b64u = { enc: (s) => btoa(String.fromCharCode(...new TextEncoder().encode(s))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, ''), dec: (s) => new TextDecoder().decode(Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0))) };
function meshLink(n) { const own = M().servers.filter((s) => !MESH_SERVERS.includes(s)); return 'v2net://' + b64u.enc(JSON.stringify({ n: n.name, p: n.pass, ...(own.length ? { s: own } : {}) })); }
function meshInviteOpen(text) {
  let j; try { j = JSON.parse(b64u.dec(String(text).trim().replace(/^v2net:\/\//i, '').replace(/[/?#].*$/, ''))); } catch (e) { j = null; }
  if (!j || !j.n || !j.p) { toast('This is not a V2Link invite', 'err'); return false; }
  meshAdd(String(j.n).slice(0, 60), String(j.p).slice(0, 200), Array.isArray(j.s) ? j.s.map(String) : []);
  toast(`Joined ${j.n}`, 'ok'); return true;
}
function meshInvite(n) {
  if (!n) return;
  $('invTitle').textContent = `Invite to ${n.name}`; $('invText').value = meshLink(n);
  $('invHint').textContent = 'Whoever has this link can join, so send it privately. Friends click it, or open V2Link, LAN Party, Join.';
  $('invVpnGroup').classList.remove('hidden'); $('invCopy').onclick = async () => { await api('copy', { text: $('invText').value }); toast('Invite copied', 'ok'); };
  $('invVpn').querySelector('.row-title').textContent = 'Copy name and password'; $('invVpn').querySelector('.row-sub').textContent = 'For typing them in by hand';
  $('invVpn').onclick = async () => { await api('copy', { text: `Network: ${n.name}\nPassword: ${n.pass}` }); toast('Copied', 'ok'); };
  $('invVpnQr').querySelector('.row-title').textContent = 'Show as QR code'; $('invVpnQr').querySelector('.row-sub').textContent = 'To hand it over with a phone';
  $('invVpnQr').onclick = () => showQr(n.name, meshLink(n), 'Scan it, send yourself the text, and open it in V2Link.');
  openSheet('inviteSheet');
}
function netMenu(n, x, y) {
  showMenu(x, y, [
    { head: n.name },
    { label: 'Invite friends', icon: 'copy', action: () => meshInvite(n) },
    { label: n.on === false ? 'Turn on' : 'Turn off', icon: 'more', action: () => { n.on = n.on === false; if (n.on) M().on = true; save(); meshApply(0); } },
    { label: 'Clear the chat', icon: 'more', action: async () => { await api('meshChatClear', { net: n.id }); rt.meshChat[n.id] = []; chatDraw(); } }, '-',
    { label: 'Leave this network', icon: 'kill', danger: true, action: async () => { if (!(await confirmBox(`Leave ${n.name}?`, 'Your friends don’t see you there any more. To come back you need the invite or the password again.', { ok: 'Leave', danger: true }))) return; const m = M(); m.nets = m.nets.filter((z) => z.id !== n.id); if (!m.nets.length) m.on = false; rt.meshOpen = null; save(); meshApply(0); } },
  ]);
}

// ---------- chat ----------
async function chatLoad(id) { rt.meshChat[id] = await api('meshChatLog', { net: id }).catch(() => []); chatDraw(); }
function chatWith(id) { rt.chatTo = id; const x = id && meshMember(meshNet().id, id); $('chatTitle').textContent = x ? `Only ${x.nick}` : 'Chat'; $('chatInput').placeholder = x ? `Write to ${x.nick}` : 'Write to everyone'; }
function chatDraw() {
  const box = $('chatBox'), n = meshNet(); if (!box || !n) return;
  let day = ''; const html = (rt.meshChat[n.id] || []).map((c) => {
    const d = new Date(c.at), k = d.toDateString(), head = k !== day ? `<div class="day">${k === new Date().toDateString() ? 'Today' : d.toLocaleDateString()}</div>` : ''; day = k;
    return `${head}<div class="bubble${c.me ? ' me' : ''}" title="${esc(d.toLocaleString())}">${c.me ? (c.to ? `<small>to ${esc(c.toNick || 'one friend')}${c.n ? '' : ' · not delivered'}</small>` : c.n === 0 ? '<small>nobody was online</small>' : '') : `<small>${esc(c.nick)}${c.to ? ' · only you' : ''}</small>`}${esc(c.text)}</div>`;
  }).join('') || '<div class="empty-row" style="margin:auto">Say hello. Messages go only to members who are online.</div>';
  const stick = box.scrollTop + box.clientHeight >= box.scrollHeight - 40 || !box.childElementCount;
  box.innerHTML = html; if (stick) box.scrollTop = box.scrollHeight;
}
async function chatSend() {
  const t = $('chatInput').value.trim(), n = meshNet(); if (!t || !n) return;
  if (!rt.mesh.on) { toast('Turn the network on first'); return; }
  $('chatInput').value = '';
  try { await api('meshChat', { net: n.id, to: rt.chatTo || null, text: t }); } catch (e) { toast(e.message, 'err'); $('chatInput').value = t; }
}
function onMeshChat(d) {
  const list = (rt.meshChat[d.net] = rt.meshChat[d.net] || []); list.push(d); if (list.length > 300) list.shift();
  const here = rt.page === 'lan' && meshNet() && meshNet().id === d.net && !document.hidden;
  if (here) { chatDraw(); $('chatBox').scrollTop = $('chatBox').scrollHeight; }
  else if (!d.me) { rt.meshUnread[d.net] = (rt.meshUnread[d.net] || 0) + 1; meshBadge(); if (document.hidden) api('notify', { title: d.nick, text: d.text.slice(0, 160) }).catch(() => {}); else toast(`${d.nick}: ${d.text.slice(0, 80)}`); }
}

// ---------- files ----------
async function meshFile(net, x) {
  const f = await api('pickFile', { filter: 'All files|*.*', text: false }); if (!f) return;
  try { await api('meshSend', { net, to: x.id, path: f.path }); toast(`Waiting for ${x.nick} to accept`, 'ok'); } catch (e) { toast(e.message, 'err'); }
}
function onMeshFile(d) {
  const i = rt.meshFiles.findIndex((f) => f.id === d.id); if (i >= 0) rt.meshFiles[i] = d; else rt.meshFiles.unshift(d);
  if (d.state === 'offer' && d.in && (rt.page !== 'lan' || document.hidden)) { const t = `${d.nick} wants to send you ${d.name} (${bytes(d.size)})`; if (document.hidden) api('notify', { title: 'LAN Party', text: t }).catch(() => {}); else toast(t); }
  if (d.state === 'done') toast(d.in ? `${d.name} is in Downloads\\V2Link` : `${d.name} arrived`, 'ok');
  renderOffers();
}
const FILE_STATE = { waiting: 'waiting for an answer', done: 'done', failed: 'failed', declined: 'declined', cancelled: 'cancelled', expired: 'nobody answered' };
function renderOffers() {
  const box = $('meshOffers'), n = meshNet(); if (!box || !n) return;
  const list = rt.meshFiles.filter((f) => f.net === n.id && (['offer', 'waiting', 'moving'].includes(f.state) || Date.now() - f.at < 120000)).slice(0, 4);
  box.innerHTML = list.map((f) => `<div class="file-row" data-f="${esc(f.id)}">${icon(f.in ? 'down' : 'up')}<div class="grow"><b>${esc(f.name)}</b><div class="row-sub">${f.in ? 'from' : 'to'} ${esc(f.nick)} · ${f.state === 'moving' ? `${bytes(f.done)} of ${bytes(f.size)} · ${speed(f.speed)}` : f.state === 'offer' ? bytes(f.size) : FILE_STATE[f.state] || ''}${f.error ? ' · ' + esc(f.error) : ''}</div>${f.state === 'moving' ? `<div class="bar"><i style="width:${Math.round(f.done / Math.max(1, f.size) * 100)}%"></i></div>` : ''}</div>
    ${f.state === 'offer' && f.in ? '<button class="btn ok small" data-y>Accept</button><button class="btn gray small" data-x>No</button>' : f.state === 'done' && f.in ? '<button class="btn tinted small" data-o>Show</button>' : ['waiting', 'moving'].includes(f.state) ? '<button class="mini" data-x title="Stop">' + icon('x') + '</button>' : ''}</div>`).join('');
  $$('[data-f]', box).forEach((r) => { const id = r.dataset.f, f = rt.meshFiles.find((z) => z.id === id), on = (s, fn) => { const b = r.querySelector(s); if (b) b.onclick = fn; }; on('[data-y]', () => api('meshAnswer', { id, yes: true }).catch((e) => toast(e.message, 'err'))); on('[data-x]', () => api('meshAnswer', { id, yes: false }).catch(() => {})); on('[data-o]', () => api('reveal', { path: f.path }).catch(() => {})); });
}

// ---------- settings ----------
function meshPut(k, v) { M()[k] = v; save(); meshApply(); }
for (const [id, k] of [['meshRelay', 'relay'], ['meshUpnp', 'upnp'], ['meshPresence', 'presence'], ['meshPriority', 'priority']]) $(id).addEventListener('change', (e) => meshPut(k, e.target.checked));
for (const [id, k, t] of [['meshShare', 'files', 'Everyone in your networks can then try to open the folders you share in Windows. Windows still asks them for your user name and password unless you turned that off.'], ['meshRdp', 'rdp', 'Everyone in your networks can then reach the sign-in screen of this PC. Use a strong Windows password.']])
  $(id).addEventListener('change', async (e) => { const on = e.target.checked; if (on && !(await confirmBox('Allow this for friends?', t, { ok: 'Allow' }))) { e.target.checked = false; return; } meshPut(k, on); });
$('meshPath').addEventListener('change', (e) => meshPut('path', e.target.value));
$('meshNick').addEventListener('change', (e) => meshPut('nick', e.target.value.trim().slice(0, 24)));
$('meshPort').addEventListener('change', (e) => { const v = parseInt(e.target.value || '0', 10); if (!(v >= 0 && v <= 65535)) { toast('Use a number from 0 to 65535', 'err'); renderMesh(); return; } meshPut('port', v); });
$('meshMtu').addEventListener('change', (e) => { const v = parseInt(e.target.value, 10); if (!(v >= 1100 && v <= 1400)) { toast('Use a number from 1100 to 1400', 'err'); e.target.value = M().mtu; return; } meshPut('mtu', v); });
$('meshServers').addEventListener('change', (e) => { const v = e.target.value.split(/\s+/).map((x) => x.trim().toLowerCase()).filter(Boolean), bad = v.find((x) => !/^[a-z0-9.-]+:\d{1,5}$/.test(x)); if (bad) { toast(`“${bad}” is not a server address with a port`, 'err'); return; } meshPut('servers', v.length ? v : MESH_SERVERS); });
$('meshNew').onclick = meshCreate; $('meshJoin').onclick = meshJoinSheet;
pages.lan = { show: () => { $('meshBody').dataset.k = ''; api('meshView', { on: true }).catch(() => {}); api('meshFiles').then((f) => { rt.meshFiles = f || []; renderOffers(); }).catch(() => {}); renderMesh(); meshLoad(); renderLan(true); if (state.lan && (state.lan.joined.length || state.lan.host.enabled)) $('lanOldBox').open = true; }, hide: () => api('meshView', { on: false }).catch(() => {}) };
setInterval(() => { if (rt.page === 'lan' && rt.mesh.on && !document.hidden) meshLoad(); }, 2000);
hostEvents.mesh = meshLoad; hostEvents.meshChat = onMeshChat; hostEvents.meshFile = onMeshFile;
ready.push(() => { if (M().on && M().nets.length) meshApply(0); });
