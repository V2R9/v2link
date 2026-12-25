// The small question window near the clock (AskForm.cs shows it, moves it and gives it the height it asks for).
'use strict';
const $ = (id) => document.getElementById(id);
const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const pending = new Map(); let seq = 0;
const host = window.chrome && chrome.webview;
function api(cmd, args = {}) { return new Promise((ok, no) => { const id = 'k' + ++seq; pending.set(id, [ok, no]); host.postMessage({ id, cmd, args }); }); }
host.addEventListener('message', (e) => {
  const m = e.data; if (!m) return;
  if (m.event === 'ask') { load(); return; }
  if (m.event === 'theme') { document.documentElement.setAttribute('data-theme', m.data.dark ? 'dark' : 'light'); return; }
  const p = pending.get(m.id); if (!p) return; pending.delete(m.id); m.ok ? p[0](m.result) : p[1](new Error(m.error));
});

let list = [], shown = null, minutes = 0;
const details = {};
async function load() { list = (await api('askList').catch(() => [])) || []; if (!list.some((w) => w.path === shown)) { shown = list.length ? list[0].path : null; setFor(0); } draw(); }
function setFor(v) { minutes = v; for (const b of $('askFor').querySelectorAll('button')) b.classList.toggle('active', +b.dataset.v === v); }
async function draw() {
  const w = list.find((x) => x.path === shown);
  if (!w) { api('askSize', { h: 0 }); return; }
  const box = $('ask'); if (box.dataset.p !== w.path) { box.dataset.p = w.path; box.classList.remove('in'); void box.offsetWidth; box.classList.add('in'); }
  // "Tell me" only reports: the app is online already, so there is nothing to wait for
  const tell = w.kind === 'new'; $('askWhat').textContent = tell ? 'New app went online' : 'New app wants the internet'; $('askAllow').textContent = tell ? 'That’s fine' : 'Allow'; $('askKeep').classList.toggle('hidden', tell);
  $('askN').textContent = `${list.length - 1} more`; $('askN').classList.toggle('hidden', list.length < 2);
  $('askName').textContent = w.name; $('askPath').textContent = w.path;
  $('askDests').innerHTML = (w.dests || []).slice(0, 4).map((d) => `<span>${d.cc ? `<i class="cc" title="${esc(V2Common.regionName(d.cc))}">${esc(d.cc)}</i>` : ''}${esc(d.host || d.ip)}${d.port && d.port !== 443 ? ':' + d.port : ''}</span>`).join('') + ((w.dests || []).length > 4 ? `<span>and ${w.dests.length - 4} more</span>` : '');
  const face = (d) => { $('askIcon').innerHTML = d && d.icon ? `<img class="app-ico" src="${d.icon}" alt="">` : `<span class="app-ico ph">${esc((w.name || '?')[0].toUpperCase())}</span>`; const s = d ? d.signer : null; $('askWho').innerHTML = !d ? 'Checking who made it…' : s ? `${icon('shieldok')}${esc(s)}` : '<span class="mid">Not signed, so nobody vouches for it</span>'; };
  face(details[w.path]); size();
  if (!details[w.path]) { details[w.path] = await api('askDetails', { path: w.path }).catch(() => ({})); if (shown === w.path) { face(details[w.path]); size(); } }
}
function size() { requestAnimationFrame(() => api('askSize', { h: Math.ceil($('ask').getBoundingClientRect().height) })); }
async function decide(action) {
  const p = shown; if (!p) return;
  list = list.filter((w) => w.path !== p); shown = list.length ? list[0].path : null;
  const m = minutes; setFor(0); draw();
  if (action === 'later') await api('guardMute', { path: p, minutes: 60 }).catch(() => {}); else await api('guardRule', { path: p, action, minutes: m }).catch(() => {});
  load();
}
for (const b of $('askFor').querySelectorAll('button')) b.onclick = () => setFor(+b.dataset.v);
$('askAllow').onclick = () => decide('allow'); $('askVpn').onclick = () => decide('vpn'); $('askBlock').onclick = () => decide('block'); $('askLater').onclick = () => decide('later');
addEventListener('resize', () => { if (shown) size(); });
addEventListener('keydown', (e) => { if (e.key === 'Escape') decide('later'); });
load();
