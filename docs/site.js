// Website helpers: every link to the repository, the latest release and the stores, in one place.
(function () {
  'use strict';
  const REPO = 'https://github.com/V2R9/v2link';
  const LATEST = REPO + '/releases/latest/download/';
  // Fill in once V2Link is listed, e.g. 'https://chromewebstore.google.com/detail/v2link/<id>'
  const CHROME_STORE = '';
  const links = {
    exe: LATEST + 'V2Link.exe',
    sha: LATEST + 'V2Link.exe.sha256',
    chrome: CHROME_STORE,
    releases: REPO + '/releases',
    repo: REPO,
    issues: REPO + '/issues',
    license: REPO + '/blob/main/LICENSE',
  };
  document.querySelectorAll('[data-link]').forEach((a) => { const u = links[a.dataset.link]; if (u) a.href = u; });

  // store buttons: "Add to Chrome" when listed, otherwise a quiet "coming soon" label
  document.querySelectorAll('[data-store]').forEach((a) => {
    if (CHROME_STORE) { a.textContent = 'Add to Chrome — it’s free'; return; }
    a.classList.remove('filled'); a.classList.add('gray');
    a.removeAttribute('href'); a.setAttribute('aria-disabled', 'true'); a.style.cursor = 'default';
  });

  const y = document.getElementById('year');
  if (y) y.textContent = new Date().getFullYear();
})();
