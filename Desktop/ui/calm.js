// V2Link Desktop: lists and tables that change in place. A row keeps its element for as long as it exists and only what is
// different gets written. So nothing flickers, the place you scrolled to stays, and a click lands on the row you aimed at.
'use strict';

// ---------- the hand on the mouse ----------
const hand = { at: -1e9, el: null, down: false };
addEventListener('pointermove', (e) => { hand.at = performance.now(); hand.el = e.target; }, { passive: true, capture: true });
addEventListener('pointerdown', (e) => { hand.at = performance.now(); hand.el = e.target; hand.down = true; }, { passive: true, capture: true });
for (const n of ['pointerup', 'pointercancel']) addEventListener(n, () => { hand.at = performance.now(); hand.down = false; }, { passive: true, capture: true });
document.documentElement.addEventListener('mouseleave', () => { hand.el = null; });
addEventListener('blur', () => { hand.el = null; hand.down = false; });

/** True while somebody works in this list: the mouse moves over it, text is selected, or the menu of a row is open. */
function inUse(box) {
  if (hand.row && box.contains(hand.row) && !$('menu').classList.contains('hidden')) return true;
  const s = getSelection(); if (s && !s.isCollapsed && box.contains(s.anchorNode)) return true;
  return !!hand.el && box.contains(hand.el) && (hand.down || performance.now() - hand.at < 2500);
}

// ---------- new HTML into an element that stays ----------
const _tpl = document.createElement('template');
function morph(el, html) { if (el._h === html) return; el._h = html; _tpl.innerHTML = html; morphKids(el, _tpl.content); }
function morphKids(a, b) {
  let x = a.firstChild;
  for (let n = b.firstChild; n;) {
    const next = n.nextSibling;
    if (x && x.nodeName === n.nodeName) { if (n.nodeType === 1) { morphAttrs(x, n); morphKids(x, n); } else if (x.data !== n.data) x.data = n.data; x = x.nextSibling; } else a.insertBefore(n, x);
    n = next;
  }
  while (x) { const y = x.nextSibling; x.remove(); x = y; }
}
function morphAttrs(a, b) {
  for (const { name, value } of [...b.attributes]) if (a.getAttribute(name) !== value) a.setAttribute(name, value);
  for (const { name } of [...a.attributes]) if (!b.hasAttribute(name)) a.removeAttribute(name);
  if (a.type === 'checkbox') a.checked = b.hasAttribute('checked');
}

// ---------- order ----------
/** Puts the rows into this order with few moves. What is in view glides to its new place; with scroll, the first row in full view (below the titles) stays where it is. */
function arrange(box, els, scroll, still) {
  const kept = new Set(els), from = scroll ? scroll.scrollTop : 0, high = scroll ? scroll.clientHeight : 1e9, head = scroll && box.previousElementSibling ? box.previousElementSibling.offsetHeight : 0, seen = new Map(); let anchor = null, anchorAt = 0;
  for (const r of box.children) { const y = r.offsetTop; if (scroll && y + r.offsetHeight < from) continue; if (scroll && y > from + high) break; if (!kept.has(r)) continue; if (from > 0 && !anchor && y >= from + head - 1) { anchor = r; anchorAt = y; } seen.set(r, y - from); }
  let at = box.firstElementChild, changed = false;
  while (at) { const n = at.nextElementSibling; if (!kept.has(at)) { at.remove(); changed = true; } at = n; }
  at = box.firstElementChild;
  for (const el of els) {
    if (el === at) { at = at.nextElementSibling; continue; } changed = true;
    if (at && at.nextElementSibling === el) { const late = at; at = el.nextElementSibling; late.remove(); continue; } // one row moves down: it comes back at its turn
    box.insertBefore(el, at);
  }
  if (!changed) return false;
  if (anchor) { const d = anchor.offsetTop - anchorAt; if (d) scroll.scrollTop += d; }
  if (still || FX.still() || document.hidden) return true;
  const now = scroll ? scroll.scrollTop : 0; let n = 0;
  for (const r of els) {
    const y = r.offsetTop - now; if (scroll && y < -80) continue; if (y > (scroll ? high : 4000) || ++n > 60) break; const was = seen.get(r);
    if (was == null) r.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 260, easing: 'ease-out' });
    else if (Math.abs(was - y) > 1) r.animate([{ transform: `translateY(${was - y}px)` }, { transform: 'none' }], { duration: 280, easing: 'cubic-bezier(.3,.8,.2,1)' });
  }
  return true;
}

// ---------- a plain list ----------
/** key(item) names a row, html(item) is one element. opt: { empty: HTML for no items, hold: keep the order while the list is in use } */
function calmList(box, items, key, html, opt = {}) {
  if (!items.length) { if (box._none !== opt.empty) { box.innerHTML = opt.empty || ''; box._none = opt.empty; box._rows = null; } return; }
  let rows = box._rows, first = false; if (!rows) { box.textContent = ''; box._none = undefined; rows = box._rows = new Map(); first = true; }
  const els = [], names = new Set(), held = opt.hold !== false && !first && inUse(box);
  for (const x of items) {
    const k = key(x), h = html(x); if (names.has(k)) continue; names.add(k); let el = rows.get(k);
    if (el && el._h === h) { els.push(el); continue; }
    _tpl.innerHTML = h; const n = _tpl.content.firstElementChild; if (el) { morphAttrs(el, n); morphKids(el, n); } else { if (held) continue; el = n; rows.set(k, el); }
    el._h = h; els.push(el);
  }
  if (held) return; // changes of place wait until the hand is away
  for (const k of [...rows.keys()]) if (!names.has(k)) rows.delete(k);
  arrange(box, els, null, first);
}

// ---------- a table ----------
/**
 * cols: [{ k: name, t: title, w: width, cls, sort: (x) => value, text: sorts A to Z first, html: (x) => HTML }]
 * opt: { view: another one starts afresh, key: (x) => name of a row, sort: { k, asc } | null, order: (a, b) => usual order, every: ms between changes of place,
 *        linger: ms a row that is over stays (pale), cls: (x) => class, empty: text, now: change places right away, onSort, onMenu, onSwitch }
 */
function calmTable(table, cols, items, opt) {
  const now = performance.now(), sig = opt.view + '|' + cols.map((c) => c.k).join(); let T = table._t; const fresh = !T || T.sig !== sig;
  if (fresh) {
    table.innerHTML = `<thead><tr>${cols.map((c) => `<th class="${c.cls || ''}"${c.w ? ` style="width:${c.w}"` : ''}${c.sort ? ` data-sort="${c.k}"` : ''}>${c.t}</th>`).join('')}</tr></thead><tbody></tbody>`;
    if (T) T.none.remove(); T = table._t = { sig, rows: new Map(), at: -1e9, n: 0, body: table.tBodies[0], wrap: table.parentElement, none: document.createElement('div') }; T.none.className = 'empty-row'; table.after(T.none); T.wrap.scrollTop = 0;
    if (!table._on) {
      table._on = true; const row = (e) => { const tr = e.target.closest('tbody tr'); return tr && table._t.rows.get(tr.dataset.k); };
      table.addEventListener('click', (e) => { const h = e.target.closest('th[data-sort]'); if (h) { table._opt.onSort(h.dataset.sort); return; } const b = e.target.closest('[data-more]'), r = b && row(e); if (r) { const p = b.getBoundingClientRect(); hand.row = r.el; table._opt.onMenu(r.x, e.clientX || p.left, e.clientY || p.bottom, r.el); } });
      table.addEventListener('contextmenu', (e) => { const r = row(e); if (!r) return; e.preventDefault(); hand.row = r.el; table._opt.onMenu(r.x, e.clientX, e.clientY, r.el); });
      table.addEventListener('change', (e) => { const r = row(e); if (r && table._opt.onSwitch) table._opt.onSwitch(r.x, e.target.checked, e.target); });
    }
  }
  table._opt = opt; T.cols = cols;
  const s = opt.sort && cols.find((c) => c.k === opt.sort.k && c.sort) ? opt.sort : null, mark = s ? s.k + s.asc : ''; for (const th of table.tHead.rows[0].cells) { const on = !!s && th.dataset.sort === s.k; th.classList.toggle('sorted', on); th.classList.toggle('asc', on && s.asc); }
  const quick = fresh || opt.now || T.mark !== mark; T.mark = mark;
  const want = new Map(); for (const x of items) { const k = opt.key(x); if (!want.has(k)) want.set(k, x); }
  const fill = (r, x) => { r.x = x; const cells = r.el.cells; for (let i = 0; i < cols.length; i++) morph(cells[i], cols[i].html(x)); const c = (opt.cls ? opt.cls(x) : '') + (r.gone ? ' gone' : ''); if (r.el.className !== c) r.el.className = c; };
  for (const [k, r] of T.rows) { const x = want.get(k); if (x) { r.gone = 0; fill(r, x); } else if (!r.gone) { r.gone = now; r.el.classList.add('gone'); } }
  // Rows come, go and change places together, not one by one, and never under a hand that is working here
  if (!quick && (inUse(T.wrap) || now - T.at < (opt.every || 0) - 60)) { T.waiting = [...want.keys()].filter((k) => !T.rows.has(k)).length; return T.rows.size; }
  for (const [k, r] of T.rows) if (r.gone && (quick || now - r.gone >= (opt.linger || 0))) T.rows.delete(k);
  const g = s && cols.find((c) => c.k === s.k).sort, by = (a, b) => { let d = 0; if (g) { const x = g(a.x), y = g(b.x); d = typeof x === 'number' && typeof y === 'number' ? x - y : String(x ?? '').localeCompare(String(y ?? ''), undefined, { numeric: true, sensitivity: 'base' }); if (!s.asc) d = -d; } return d || (opt.order ? opt.order(a.x, b.x) : 0) || a.n - b.n; };
  for (const [k, x] of want) if (!T.rows.has(k)) { const el = document.createElement('tr'); el.dataset.k = k; for (const c of cols) el.insertCell().className = c.cls || ''; const r = { el, n: ++T.n, gone: 0 }; T.rows.set(k, r); fill(r, x); }
  if (arrange(T.body, [...T.rows.values()].sort(by).map((r) => r.el), T.wrap, quick)) T.at = now; T.waiting = 0;
  T.none.textContent = opt.empty || ''; T.none.classList.toggle('hidden', T.rows.size > 0); table.tHead.classList.toggle('hidden', !T.rows.size);
  return T.rows.size;
}
/** The next click on a column: its natural direction, the other one, then the usual order again. */
function nextSort(sort, cols, k) { const c = cols.find((x) => x.k === k), first = !!c.text; return !sort || sort.k !== k ? { k, asc: first } : sort.asc === first ? { k, asc: !first } : null; }
