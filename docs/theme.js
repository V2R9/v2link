// Apply the saved theme before first paint (no flash).
(function () {
  try {
    const t = localStorage.getItem('v2link-theme');
    if (t === 'light' || t === 'dark') document.documentElement.setAttribute('data-theme', t);
  } catch (e) { /* ignore */ }
})();
