// Icons, and the short tags index.html uses for list rows. Runs before app.js, so every id exists when that binds its handlers.
//   <x-switch id i t s>   a switch      <x-input id i t s type min max ph wide>   a field
//   <x-select id i t s>   a list        <x-link id i t s v danger go>             a row you can click
//   <x-act id i t s b>    text + button <x-row i t s>…</x-row>                    text + anything
//   i = icon, t = title, s = second line (sid = its id), dep = only shown while that setting is on
'use strict';
(function (root) {
  const P = {
    home: '<path d="M4 11.2 12 4.5l8 6.7V19a1 1 0 0 1-1 1h-4.6v-5.2H9.6V20H5a1 1 0 0 1-1-1v-7.800Z"/>',
    globe: '<circle cx="12" cy="12" r="8.500"/><path d="M3.500 12h17M12 3.500a13 13 0 0 1 0 17M12 3.500a13 13 0 0 0 0 17"/>',
    route: '<circle cx="6" cy="18" r="2.200"/><circle cx="18" cy="6" r="2.200"/><path d="M8.200 18H15a3.500 3.500 0 0 0 0-7H9a3.500 3.500 0 0 1 0-7h6.800" transform="translate(0 2)"/>',
    dns: '<rect x="3.500" y="4.500" width="17" height="6" rx="2"/><rect x="3.500" y="13.500" width="17" height="6" rx="2"/><path d="M7 7.500h.01M7 16.500h.01M11 7.500h5M11 16.500h5"/>',
    shield: '<path d="M12 3.200 5 6v5.200c0 4.500 3 8 7 9.600 4-1.600 7-5.100 7-9.600V6l-7-2.800Z"/>',
    shieldok: '<path d="M12 3.200 5 6v5.200c0 4.500 3 8 7 9.600 4-1.600 7-5.100 7-9.600V6l-7-2.800Z"/><path d="m9 12 2.200 2.200L15.200 10"/>',
    wave: '<path d="M3 12h4l2.600-7 4.600 14 2.600-7H21"/>',
    pad: '<path d="M7.500 7h9a5 5 0 0 1 4.900 4l.6 3.400a2.700 2.700 0 0 1-4.800 2.100L15.500 14.500h-7l-1.700 2a2.700 2.700 0 0 1-4.800-2.100L2.600 11a5 5 0 0 1 4.900-4Z"/><path d="M8 9.500v3M6.500 11h3M15.500 10h.01M17.500 12h.01"/>',
    party: '<circle cx="12" cy="5.500" r="2.500"/><circle cx="5" cy="17.500" r="2.500"/><circle cx="19" cy="17.500" r="2.500"/><path d="M10.700 7.700 6.300 15.300M13.300 7.700l4.400 7.600M7.500 17.500h9"/>',
    gauge: '<path d="M4 18a9 9 0 1 1 16 0"/><path d="m12 14 4-5"/><circle cx="12" cy="14.500" r="1.300"/>',
    tools: '<path d="M14.500 6.500a4 4 0 0 1 5-1l-2.700 2.700 1 1.900 1.900.3 1.300-1.300a4 4 0 0 1-5.600 4.200L8 20.700a2 2 0 0 1-2.800-2.800l7.500-7.400a4 4 0 0 1 1.800-4Z"/>',
    gear: '<path d="M4 7h9M17 7h3M4 17h3M11 17h9"/><circle cx="15" cy="7" r="2.200"/><circle cx="9" cy="17" r="2.200"/>',
    search: '<circle cx="11" cy="11" r="6.500"/><path d="m20 20-4.200-4.200"/>',
    plus: '<path d="M12 5v14M5 12h14"/>', check: '<path d="m5 12.500 4.500 4.500L19 7.500"/>', x: '<path d="M18 6 6 18M6 6l12 12"/>', chev: '<path d="m9 6 6 6-6 6"/>',
    power: '<path d="M12 3.500v8"/><path d="M6.600 7a7.500 7.500 0 1 0 10.800 0"/>', bolt: '<path d="M13 2.500 5 13.500h6l-1 8 8.500-11.500h-6l.5-7.500Z"/>',
    pause: '<path d="M9 5.500v13M15 5.500v13"/>', play: '<path d="M8 5.500v13l10.500-6.500L8 5.500Z"/>', refresh: '<path d="M20.500 11.500A8.500 8.500 0 0 0 5.300 6.800L3.500 9M3.500 12.500a8.500 8.500 0 0 0 15.200 4.700l1.800-2.200"/><path d="M3.500 4.500V9H8M20.500 19.500V15H16"/>',
    lock: '<rect x="5" y="10.500" width="14" height="10" rx="2.500"/><path d="M8.200 10.500V7.300a3.800 3.800 0 0 1 7.600 0v3.200"/>', ban: '<circle cx="12" cy="12" r="8.500"/><path d="m6 6 12 12"/>',
    bell: '<path d="M6 10a6 6 0 0 1 12 0c0 5 2 6 2 6.500H4c0-.5 2-1.500 2-6.500Z"/><path d="M10 19.500a2.200 2.200 0 0 0 4 0"/>', ask: '<path d="M12 3.200 5 6v5.200c0 4.500 3 8 7 9.600 4-1.600 7-5.100 7-9.600V6l-7-2.800Z"/><path d="M9.800 9.700a2.300 2.300 0 1 1 3.300 2.100c-.8.4-1.100.8-1.100 1.500M12 16.200h.01"/>',
    eye: '<path d="M2.500 12S6 5.500 12 5.500 21.500 12 21.500 12 18 18.500 12 18.500 2.500 12 2.500 12Z"/><circle cx="12" cy="12" r="2.800"/>', copy: '<rect x="9" y="9" width="11" height="11" rx="2.500"/><path d="M5.500 15A1.500 1.500 0 0 1 4 13.500V6a2 2 0 0 1 2-2h7.500A1.500 1.500 0 0 1 15 5.500"/>',
    folder: '<path d="M3.500 7a2 2 0 0 1 2-2h3.700l2 2.200h7.300a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2V7Z"/>', trash: '<path d="M4.500 7h15M10 11v5.500M14 11v5.500M6.200 7l.8 11.200A2 2 0 0 0 9 20h6a2 2 0 0 0 2-1.800L17.800 7M9 7V4.500h6V7"/>',
    down: '<path d="M12 4v11M7 10.500l5 5 5-5M5 20h14"/>', up: '<path d="M12 16V5M7 9.500l5-5 5 5M5 20h14"/>', link: '<path d="M10 14a4 4 0 0 0 5.700 0l3-3A4 4 0 0 0 13 5.300l-1 1"/><path d="M14 10a4 4 0 0 0-5.700 0l-3 3a4 4 0 0 0 5.700 5.700l1-1"/>',
    monitor: '<rect x="3.500" y="4.500" width="17" height="12" rx="2"/><path d="M8.500 20h7M12 16.500V20"/>', keys: '<rect x="2.500" y="6.500" width="19" height="11" rx="2.500"/><path d="M6.500 10.200h.01M10 10.200h.01M14 10.200h.01M17.500 10.200h.01M8 14h8"/>', browser: '<rect x="3.500" y="4.500" width="17" height="15" rx="2.500"/><path d="M3.500 9h17M6.500 6.800h.01M9 6.800h.01"/>',
    wifi: '<path d="M4.500 12a11 11 0 0 1 15 0M7.800 15.300a6.300 6.300 0 0 1 8.400 0M12 19h.01M2 8.500a15 15 0 0 1 20 0"/>', send: '<path d="m20.500 4-17 6.800 6.300 2.700M20.500 4l-6.700 16.500-4-7M20.500 4 9.800 13.500"/>', star: '<path d="m12 4 2.500 5.100 5.600.8-4 4 1 5.600-5.100-2.700-5 2.700.9-5.600-4-4 5.600-.8L12 4Z"/>',
    clock: '<circle cx="12" cy="12" r="8.500"/><path d="M12 7.500V12l3 2"/>', cut: '<path d="M4 7h4M10 7h4M16 7h4M4 12h6M12 12h8M4 17h3M9 17h11"/>', fire: '<path d="M12 3.500c1.800 3 5 5 5 9a5 5 0 0 1-10 0c0-1.800.9-3 2-4 0 1.800.9 2.800 2 2.800 0-2.800-1-4.800 1-7.800Z"/>', stack: '<path d="m12 3.500 8.500 4.500-8.500 4.500L3.500 8 12 3.500Z"/><path d="m3.500 12 8.500 4.500 8.500-4.500M3.500 16l8.500 4.500 8.500-4.500"/>',
    mic: '<rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.500 11.500a6.500 6.500 0 0 0 13 0M12 18v3"/>', chip: '<rect x="6" y="6" width="12" height="12" rx="2.500"/><path d="M10 10h4v4h-4zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3"/>', brush: '<path d="M12 3.500a8.500 8.500 0 1 0 0 17c1.500 0 2-1 1.500-2.200-.6-1.600.3-2.800 2-2.800H18a2.800 2.800 0 0 0 2.500-3C20.500 7.500 16.700 3.500 12 3.500Z"/><path d="M7.500 12h.01M9.500 8h.01M14.500 8h.01"/>',
    box: '<path d="M4 8.500 12 4l8 4.500v7L12 20l-8-4.500v-7Z"/><path d="m4 8.500 8 4.500 8-4.500M12 13v7"/>', info: '<circle cx="12" cy="12" r="8.500"/><path d="M12 11v5M12 8h.01"/>', term: '<rect x="3.500" y="4.500" width="17" height="15" rx="2.500"/><path d="m7.500 9.500 2.500 2.500-2.500 2.500M12.500 15h4"/>', users: '<circle cx="9" cy="8.500" r="3.200"/><path d="M3 19.500a6 6 0 0 1 12 0M15.500 5.700a3.200 3.200 0 0 1 0 5.600M17.500 14.200a6 6 0 0 1 3.500 5.300"/>',
    chat: '<path d="M4 6.500a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-6l-4.500 3.500v-3.500H6a2 2 0 0 1-2-2v-8Z"/>', clip: '<path d="m19 11.500-7.300 7.200a4.500 4.500 0 0 1-6.400-6.300l7.600-7.500a3 3 0 0 1 4.200 4.200l-7.500 7.500a1.500 1.500 0 0 1-2.100-2.100l6.900-6.900"/>', qr: '<path d="M4 4h6v6H4zM14 4h6v6h-6zM4 14h6v6H4zM14 14h2.500v2.500H14zM18 18h2v2h-2zM18 14h2M14 18v2"/>', more: '<circle cx="5.500" cy="12" r=".9"/><circle cx="12" cy="12" r=".9"/><circle cx="18.500" cy="12" r=".9"/>',
    mouse: '<rect x="7" y="3.500" width="10" height="17" rx="5"/><path d="M12 7v3"/>', rec: '<circle cx="12" cy="12" r="8.500"/><circle cx="12" cy="12" r="3.200"/>', plug: '<path d="M9 3.500v5M15 3.500v5M6.500 8.500h11V12a5.500 5.500 0 0 1-11 0V8.500ZM12 17.500v3"/>', window: '<path d="M4 5.500 11 4.500v7H4v-6ZM13 4.200l7-1v8.300h-7V4.200ZM4 13.500h7v7l-7-1v-6ZM13 13.500h7v8.300l-7-1v-7.300Z" transform="translate(0 -.6)"/>', undo: '<path d="M8.500 5 4 9.500 8.500 14"/><path d="M4 9.500h10a5.500 5.500 0 0 1 0 11h-3"/>', radar: '<circle cx="12" cy="12" r="8.500"/><circle cx="12" cy="12" r="4"/><path d="M12 12 18 6"/>', steps: '<path d="M5 19V9M10 19V5M15 19v-7M20 19v-4"/>', user: '<circle cx="12" cy="8.500" r="3.800"/><path d="M4.500 20a7.500 7.500 0 0 1 15 0"/>', print: '<path d="M7 9V4h10v5M7 17H5.500A1.500 1.500 0 0 1 4 15.500v-5A1.500 1.500 0 0 1 5.500 9h13a1.500 1.500 0 0 1 1.500 1.500v5a1.500 1.500 0 0 1-1.500 1.500H17"/><path d="M7 14h10v6H7z"/>',
    double: '<circle cx="5" cy="12" r="2"/><circle cx="12" cy="12" r="2"/><circle cx="19" cy="12" r="2"/><path d="M7 12h3M14 12h3"/>', moon: '<path d="M19.500 14.500A8 8 0 0 1 9.500 4.500a8 8 0 1 0 10 10Z"/>',
  };
  const icon = (n, cls) => `<svg viewBox="0 0 24 24"${cls ? ` class="${cls}"` : ''} aria-hidden="true">${P[n] || ''}</svg>`;

  function expand(el) {
    const a = (n) => el.getAttribute(n) || '', has = (n) => el.hasAttribute(n), kind = el.tagName.toLowerCase();
    const cls = 'row' + (has('in') ? ' sub-row' : '') + (!a('i') && !has('in') ? ' plain' : '') + (has('danger') ? ' danger' : '') + (a('class') ? ' ' + a('class') : '');
    const dep = a('dep') ? ` data-dep="${a('dep')}"` : '', key = a('find') ? ` data-find="${a('find')}"` : '', iid = a('iid') ? ` id="${a('iid')}"` : '';
    const text = (a('i') ? `<span class="row-icon"${iid}>${icon(a('i'))}</span>` : '')
      + `<span class="row-main"><span class="row-title">${a('t')}</span>${a('s') || a('sid') ? `<span class="row-sub"${a('sid') ? ` id="${a('sid')}"` : ''}>${a('s')}</span>` : ''}</span>`;
    const id = a('id') ? ` id="${a('id')}"` : '', inside = el.innerHTML;
    if (kind === 'x-switch') return `<label class="${cls}"${dep}${key}>${text}<span class="switch"><input type="checkbox"${id}${a('cls') ? ` class="${a('cls')}"` : ''}><i></i></span></label>`;
    if (kind === 'x-input') return `<div class="${cls}"${dep}${key}>${text}<input type="${a('type') || 'text'}" class="inline-input${has('wide') ? ' wide' : ''}"${id}${a('min') ? ` min="${a('min')}"` : ''}${a('max') ? ` max="${a('max')}"` : ''} placeholder="${a('ph')}" spellcheck="false"></div>`;
    if (kind === 'x-select') return `<div class="${cls}"${dep}${key}>${text}<select class="inline-select${a('cls') ? ' ' + a('cls') : ''}"${id}>${inside}</select></div>`;
    if (kind === 'x-act') return `<div class="${cls}"${dep}${key}>${text}<button class="btn tinted${a('cls') ? ' ' + a('cls') : ''}"${id}>${a('b')}</button></div>`;
    if (kind === 'x-link') return `<button class="${cls} link"${id}${a('go') ? ` data-go="${a('go')}"` : ''}${key}>${text}${a('v') || a('vid') ? `<span class="row-value"${a('vid') ? ` id="${a('vid')}"` : ''}>${a('v')}</span>` : ''}</button>`;
    return `<div class="${cls}"${id}${dep}${key}>${text}${inside}</div>`;
  }
  root.UiIcons = P; root.icon = icon;
  root.expandLayout = (doc) => {
    for (const el of [...doc.querySelectorAll('x-switch,x-input,x-select,x-act,x-link,x-row')]) el.outerHTML = expand(el);
    for (const el of [...doc.querySelectorAll('x-i')]) el.outerHTML = icon(el.getAttribute('n'), el.className);
  };
})(window);
expandLayout(document);
