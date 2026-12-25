// Runs last: the command palette, the map, then the app itself.
'use strict';

// ---------- command palette (Ctrl+K) ----------
const palette = { list: [], at: 0 };
function paletteItems() {
  const items = $$('.side-nav button').map((b) => ({ label: b.querySelector('span').textContent, kind: 'Page', svg: b.querySelector('svg').outerHTML, run: () => go(b.dataset.go) }));
  items.push({ label: 'Logs', kind: 'Page', svg: icon('term'), run: () => go('logs') });
  for (const [page, tab, label] of [['firewall', 'ask', 'Ask to connect'], ['firewall', 'lists', 'Blocked apps, sites and ports'], ['firewall', 'kill', 'Kill switch'], ['firewall', 'log', 'Firewall history'], ['tools', 'speed', 'Speed test'], ['tools', 'servers', 'Test all servers at once'], ['tools', 'check', 'Check-up and leak test'], ['tools', 'services', 'Which services open'], ['tools', 'site', 'Why a site does not open'], ['tools', 'ping', 'Ping and route'], ['tools', 'devices', 'Devices on my network'], ['network', 'usage', 'Data used by each app']])
    items.push({ label, kind: page === 'firewall' ? 'Firewall' : page === 'tools' ? 'Tools' : 'Activity', svg: icon(page === 'firewall' ? 'shield' : page === 'tools' ? 'tools' : 'wave'), run: () => go(page + ':' + tab) });
  items.unshift(rt.connected ? { label: 'Disconnect', kind: 'Action', svg: icon('power'), run: () => disconnect() } : { label: 'Connect', kind: 'Action', svg: icon('power'), run: () => connect() });
  for (const row of $$('.page .row')) {
    const t = row.querySelector('.row-title'), page = row.closest('.page').dataset.page; if (!t || !t.textContent.trim() || row.closest('.hidden') || ['servers', 'network', 'home'].includes(page) || row.dataset.id) continue;
    const own = row.closest('.set'); if (!own && !row.querySelector('input,select,button') && row.tagName !== 'BUTTON') continue;
    items.push({ label: t.textContent, more: (row.querySelector('.row-sub') || {}).textContent || '', kind: own ? 'Setting' : $$('.side-nav button').find((b) => b.dataset.go === page)?.querySelector('span').textContent || '', svg: (row.querySelector('.row-icon svg') || {}).outerHTML || icon('gear'), run: () => showRow(row, page) });
  }
  for (const p of state.profiles.slice(0, 300)) if (!isNotice(p)) items.push({ label: p.name, kind: 'Server', svg: icon('globe'), run: () => { selectServer(p.id); if (!rt.connected) connect(); go('home'); } });
  return items;
}
/** opens the page (and tab or settings group) a row is on, and lights it up */
function showRow(row, page) {
  const tab = row.closest('[data-tab]'), set = row.closest('.set'), more = row.closest('details');
  go(page + (tab ? ':' + tab.dataset.tab : set ? ':' + set.dataset.set : ''));
  if (more) more.open = true;
  setTimeout(() => { row.scrollIntoView({ block: 'center', behavior: FX.still() ? 'auto' : 'smooth' }); row.classList.remove('flash'); void row.offsetWidth; row.classList.add('flash'); setTimeout(() => row.classList.remove('flash'), 1700); }, 60);
}
function paletteShow() {
  const q = $('paletteInput').value.trim().toLowerCase(), words = q.split(/\s+/).filter(Boolean);
  const score = (i) => { const l = i.label.toLowerCase(), all = `${l} ${i.more || ''} ${i.kind}`.toLowerCase(); if (!words.every((w) => all.includes(w))) return -1; return (l.startsWith(q) ? 8 : l.includes(q) ? 5 : 1) + (i.kind === 'Page' || i.kind === 'Action' ? 1 : 0); };
  const found = palette.all.map((i) => ({ i, s: q ? score(i) : i.kind === 'Page' || i.kind === 'Action' ? 1 : -1 })).filter((x) => x.s >= 0).sort((a, b) => b.s - a.s).slice(0, 40).map((x) => x.i);
  palette.list = found; palette.at = 0;
  $('paletteList').innerHTML = found.length ? found.map((x, n) => `<button data-n="${n}" class="${n ? '' : 'on'}">${x.svg}<span>${esc(x.label)}</span><small>${esc(x.kind)}</small></button>`).join('') : '<p>Nothing found.</p>';
  $$('button', $('paletteList')).forEach((b) => { b.onclick = () => paletteRun(+b.dataset.n); b.onmousemove = () => paletteMark(+b.dataset.n); });
}
function paletteMark(n) { palette.at = n; $$('button', $('paletteList')).forEach((b, i) => b.classList.toggle('on', i === n)); }
function paletteRun(n) { const x = palette.list[n]; paletteClose(); if (x) x.run(); }
function paletteOpen() { palette.all = paletteItems(); $('paletteInput').value = ''; paletteShow(); $('palette').classList.add('open'); $('paletteInput').focus(); }
function paletteClose() { $('palette').classList.remove('open'); $('paletteInput').blur(); }
$('findBtn').onclick = paletteOpen;
$('palette').addEventListener('mousedown', (e) => { if (e.target === $('palette')) paletteClose(); });
$('paletteInput').addEventListener('input', paletteShow);
$('paletteInput').addEventListener('keydown', (e) => {
  if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); const n = palette.list.length; if (!n) return; paletteMark((palette.at + (e.key === 'ArrowDown' ? 1 : n - 1)) % n); $$('button', $('paletteList'))[palette.at].scrollIntoView({ block: 'nearest' }); }
  else if (e.key === 'Enter') paletteRun(palette.at); else if (e.key === 'Escape') { e.stopPropagation(); paletteClose(); }
});
document.addEventListener('keydown', (e) => { if (e.ctrlKey && !e.altKey && e.key.toLowerCase() === 'k') { e.preventDefault(); $('palette').classList.contains('open') ? paletteClose() : paletteOpen(); } });

// ---------- go ----------
worldMap = new V2Map.WorldMap($('hero'), { still: () => FX.still(), name: (cc) => regionName(cc), button: $('power') });
init().catch((e) => { console.error(e); toast(e.message, 'err'); });
