// Theme, accent and motion before the first paint, so the window never flashes the wrong colours.
(function () {
  const r = document.documentElement, get = (k) => { try { return localStorage.getItem(k); } catch (e) { return null; } };
  const t = get('v2link-theme'), dark = t === 'dark' || (t !== 'light' && matchMedia('(prefers-color-scheme: dark)').matches);
  r.setAttribute('data-theme', dark ? 'dark' : 'light');
  const a = get('v2link-accent'), m = get('v2link-motion');
  if (a && a !== 'silver') r.setAttribute('data-accent', a);
  if (m && m !== 'auto') r.setAttribute('data-motion', m);
})();
