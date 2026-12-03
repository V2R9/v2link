'use strict';
const $ = (id) => document.getElementById(id);
const { DEFAULT_SETTINGS } = V2Common;
let settings = { ...DEFAULT_SETTINGS };
let timer = null;


async function load() {
  settings = { ...DEFAULT_SETTINGS, ...((await chrome.storage.local.get('settings')).settings || {}) };
  render();
}

function render() {
  document.querySelectorAll('.choice').forEach((c) => c.classList.toggle('active', c.dataset.mode === settings.mode));
  $('stepBuiltin').classList.toggle('hidden', settings.mode !== 'builtin');
  $('stepExternal').classList.toggle('hidden', settings.mode !== 'external');
  if (document.activeElement !== $('port')) $('port').value = settings.port;
  clearInterval(timer);
  if (settings.mode === 'builtin') { check(); timer = setInterval(check, 4000); }
}

async function save(patch) {
  settings = { ...settings, ...patch };
  await chrome.storage.local.set({ settings });
  render();
}

async function check() {
  const r = await chrome.runtime.sendMessage({ type: 'hostPing' });
  const ok = r?.ok && r.xray;
  $('status').classList.toggle('ok', !!ok);
  const ver = String(r?.version || 'Xray').split('(')[0].trim();
  $('statusText').textContent = ok
    ? (r.desktop ? `V2Link for Windows found · ${ver}` : `Engine found · ${ver}`)
    : r?.ok ? 'V2Link for Windows found. Open it once so it can install Xray.' : 'Waiting for V2Link for Windows… Open it once after downloading.';
  if (ok) clearInterval(timer);
}

document.querySelectorAll('.choice').forEach((c) => c.addEventListener('click', () => save({ mode: c.dataset.mode })));
$('recheck').onclick = check;
$('getApp').onclick = () => chrome.tabs.create({ url: V2Common.SITE_URL + '#download' });
$('savePort').onclick = async () => {
  const v = parseInt($('port').value, 10);
  if (!(v > 0 && v < 65536)) { $('portMsg').style.color = 'var(--red)'; $('portMsg').textContent = 'Invalid port'; return; }
  await save({ port: v });
  $('portMsg').style.color = 'var(--green)'; $('portMsg').textContent = 'Saved';
};

load();
