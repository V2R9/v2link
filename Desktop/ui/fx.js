// Movement and drawing: sliding markers, counting numbers, live charts, the speed dial, the command palette.
// Everything rests when the window is hidden, when animations are off, or while a game runs. Nothing here moves all the time:
// a chart is drawn once for every new value, and only the map shows traffic in motion, while the window is being used.
'use strict';
const FX = {
  game: false,
  /** true when nothing should move */
  still() { return document.documentElement.dataset.motion === 'off' || FX.game || (matchMedia('(prefers-reduced-motion: reduce)').matches && document.documentElement.dataset.motion !== 'full'); },
  _c: new Map(),
  /** a colour of the current theme; kept until the theme changes */
  color(name) { let v = FX._c.get(name); if (!v) FX._c.set(name, v = getComputedStyle(document.documentElement).getPropertyValue(name).trim()); return v; },
  themed() { FX._c.clear(); },
};

// ---------- the marker that slides under the chosen segment or page ----------
const segWatch = new ResizeObserver((list) => { for (const e of list) slideThumb(e.target, true); });
function slideThumb(el, still) {
  let t = el.querySelector(':scope > i.thumb');
  if (!t) { t = document.createElement('i'); t.className = 'thumb'; el.prepend(t); segWatch.observe(el); }
  const b = el.querySelector(':scope > button.active');
  t.style.opacity = b ? 1 : 0;
  if (!b || !b.offsetWidth) return;
  if (still || !el.classList.contains('slid')) { el.classList.add('still'); requestAnimationFrame(() => requestAnimationFrame(() => el.classList.remove('still'))); }
  el.style.setProperty('--x', b.offsetLeft + 'px'); el.style.setProperty('--w', b.offsetWidth + 'px'); el.classList.add('slid');
}
function markNav() {
  const b = document.querySelector('.side-nav button.active'), m = document.getElementById('sideMark');
  if (!m) return;
  m.style.opacity = b ? 1 : 0;
  if (b) m.style.setProperty('--y', b.offsetTop + 'px');
}
new ResizeObserver(markNav).observe(document.getElementById('sideNav'));

// ---------- a window that comes back ----------
// Windows then hands the focus to the first button of the page, with a ring around it. Only somebody who moves with the Tab key wants to see that.
let usesTab = false; addEventListener('keydown', (e) => { if (e.key === 'Tab') usesTab = true; }, true); addEventListener('pointerdown', () => { usesTab = false; }, true);
addEventListener('focus', () => { for (const ms of [0, 60, 250]) setTimeout(() => { const a = document.activeElement; if (!usesTab && a && a !== document.body && !a.matches('input, textarea, select, [contenteditable]') && a.matches(':focus-visible')) a.blur(); }, ms); });

// ---------- numbers that count to their new value ----------
const tweens = new Map();
function countTo(el, value, format) {
  const now = tweens.get(el) || { v: 0 };
  clearTimeout(now.t);
  if (FX.still() || document.hidden || !el.offsetWidth || Math.abs(now.v - value) < 1e-9) { el.textContent = format(value); tweens.set(el, { v: value }); return; }
  const from = now.v, t0 = performance.now(), run = { v: from };
  const step = () => { const k = Math.min(1, (performance.now() - t0) / 640), e = 1 - Math.pow(1 - k, 3); run.v = from + (value - from) * e; el.textContent = format(k === 1 ? value : run.v); if (k < 1) run.t = setTimeout(step, 90); };
  tweens.set(el, run); step();
}

// ---------- live line chart ----------
// One scale for every line, 2 px lines, a light wash under the first one, hairline grid, and the values under the pointer.
class LiveChart {
  constructor(canvas, o) {
    this.c = canvas; this.g = canvas.getContext('2d'); this.o = { size: 90, floor: 1, every: 1000, format: String, ...o }; this.data = []; this.max = this.o.floor;
    this.tip = document.createElement('div'); this.tip.className = 'chart-tip hidden'; canvas.parentElement.appendChild(this.tip);
    canvas.parentElement.addEventListener('pointermove', (e) => { this.px = e.clientX - canvas.getBoundingClientRect().left; this.draw(); });
    canvas.parentElement.addEventListener('pointerleave', () => { this.px = null; this.tip.classList.add('hidden'); this.draw(); });
    new ResizeObserver(() => this.draw()).observe(canvas);
    document.addEventListener('visibilitychange', () => this.draw());
  }
  clear() { this.data = []; this.max = this.o.floor; this.draw(); }
  /** times: for how many steps the value stands (looked at less often while nobody can see the chart) */
  push(row, times = 1) { for (let i = 0; i < Math.min(times, this.o.size); i++) { this.data.push(row); if (this.data.length > this.o.size + 2) this.data.shift(); } this.draw(); }
  draw() {
    if (document.hidden) return; const c = this.c, w = c.offsetWidth, h = c.offsetHeight; if (!w || !h) return;
    const d = Math.min(2, devicePixelRatio || 1), g = this.g, { size, format } = this.o, rows = this.data;
    if (c.width !== Math.round(w * d) || c.height !== Math.round(h * d)) { c.width = Math.round(w * d); c.height = Math.round(h * d); }
    g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, w, h);
    const lines = this.o.lines, top = Math.max(this.o.floor, ...rows.map((r) => Math.max(...r.map((v) => v || 0)))) * 1.12;
    this.max += (top - this.max) * (FX.still() ? 1 : .5); if (this.max < top * .8) this.max = top * .8;
    const base = h - 1, y = (v) => base - (v / this.max) * (h - 18), dx = w / (size - 1), x = (i) => w - (rows.length - 1 - i) * dx;
    g.strokeStyle = FX.color('--sep'); g.lineWidth = 1; g.beginPath(); for (let i = 0; i < 4; i++) { const v = Math.round(18 + (h - 19) / 3 * i) - .5; g.moveTo(0, v); g.lineTo(w, v); } g.stroke();
    g.fillStyle = FX.color('--label-2'); g.font = `11px ${FX.color('--font')}`; g.textBaseline = 'alphabetic'; g.fillText(format(this.max / 1.12), 0, 11);
    if (rows.length > 1) lines.forEach((l, k) => {
      const col = FX.color(l.color), wash = () => { const s = g.createLinearGradient(0, 18, 0, base); s.addColorStop(0, col + '26'); s.addColorStop(1, col + '03'); return s; }, parts = []; g.beginPath(); let pen = false;
      rows.forEach((r, i) => {
        const v = r[k]; if (v == null) { pen = false; return; }
        const X = x(i), Y = y(v); if (!pen) { g.moveTo(X, Y); parts.push([i, i]); pen = true; } else { const p = rows[i - 1][k], mx = (x(i - 1) + X) / 2; g.bezierCurveTo(mx, y(p), mx, Y, X, Y); parts[parts.length - 1][1] = i; }
      });
      g.strokeStyle = col; g.lineWidth = 2; g.lineJoin = g.lineCap = 'round'; g.stroke();
      if (!k) for (const [from, to] of parts) { g.beginPath(); g.moveTo(x(from), base); g.lineTo(x(from), y(rows[from][0])); for (let i = from + 1; i <= to; i++) { const mx = (x(i - 1) + x(i)) / 2; g.bezierCurveTo(mx, y(rows[i - 1][0]), mx, y(rows[i][0]), x(i), y(rows[i][0])); } g.lineTo(x(to), base); g.closePath(); g.fillStyle = wash(); g.fill(); }
      if (this.o.lost && !k) { g.fillStyle = FX.color('--red'); rows.forEach((r, i) => { if (r[0] == null) g.fillRect(x(i) - 1.5, base - 9, 3, 9); }); }
    });
    if (this.px != null && rows.length) {
      const i = Math.max(0, Math.min(rows.length - 1, Math.round(rows.length - 1 - (w - this.px) / dx))), X = Math.max(0, x(i)), row = rows[i];
      g.strokeStyle = FX.color('--line-2'); g.lineWidth = 1; g.beginPath(); g.moveTo(Math.round(X) + .5, 16); g.lineTo(Math.round(X) + .5, base); g.stroke();
      lines.forEach((l, k) => { if (row[k] == null) return; g.fillStyle = FX.color('--card'); g.beginPath(); g.arc(X, y(row[k]), 6, 0, 7); g.fill(); g.fillStyle = FX.color(l.color); g.beginPath(); g.arc(X, y(row[k]), 4, 0, 7); g.fill(); });
      this.tip.replaceChildren(...lines.map((l, k) => { const p = document.createElement('p'), s = document.createElement('i'), b = document.createElement('b'), n = document.createElement('span'); s.style.background = `var(${l.color})`; b.textContent = row[k] == null ? 'lost' : format(row[k]); n.textContent = l.name; p.append(s, b, n); return p; }), Object.assign(document.createElement('small'), { textContent: this.o.ago ? this.o.ago(rows.length - 1 - i) : `${rows.length - 1 - i} s ago` }));
      this.tip.classList.remove('hidden'); const tw = this.tip.offsetWidth; this.tip.style.left = (X + 14 + tw > w ? X - tw - 14 : X + 14) + 'px';
    }
  }
}

// ---------- speed dial (logarithmic: 1, 5, 10, 50, 100, 500 Mbps) ----------
class Dial {
  constructor(canvas) { this.c = canvas; this.g = canvas.getContext('2d'); this.v = 0; this.to = 0; new ResizeObserver(() => this.draw()).observe(canvas); }
  static at(mbps) { return Math.max(0, Math.min(1, Math.log10(1 + mbps) / Math.log10(1001))); }
  set(mbps) { this.to = Dial.at(mbps || 0); if (this.raf) return; const f = () => { this.v += (this.to - this.v) * (FX.still() ? 1 : .12); this.draw(); this.raf = Math.abs(this.to - this.v) > .0008 && this.c.offsetWidth ? requestAnimationFrame(f) : 0; }; this.raf = requestAnimationFrame(f); }
  draw() {
    const c = this.c, w = c.offsetWidth, h = c.offsetHeight; if (!w || !h) return;
    const d = Math.min(2, devicePixelRatio || 1), g = this.g; if (c.width !== Math.round(w * d) || c.height !== Math.round(h * d)) { c.width = Math.round(w * d); c.height = Math.round(h * d); }
    g.setTransform(d, 0, 0, d, 0, 0); g.clearRect(0, 0, w, h);
    const r = Math.min(w / 2 - 34, h * .56), cx = w / 2, cy = h * .69, A = Math.PI * .87, S = Math.PI * 1.26;
    g.lineCap = 'round'; g.lineWidth = 9; g.strokeStyle = FX.color('--fill-2'); g.beginPath(); g.arc(cx, cy, r, A, A + S); g.stroke();
    if (this.v > .004) { g.strokeStyle = FX.color('--accent'); g.beginPath(); g.arc(cx, cy, r, A, A + S * this.v); g.stroke(); }
    g.font = `11px ${FX.color('--font')}`; g.textAlign = 'center'; g.textBaseline = 'middle'; g.fillStyle = FX.color('--label-2');
    for (const m of [0, 1, 5, 10, 50, 100, 500, 1000]) { const a = A + S * Dial.at(m); g.fillText(m, cx + Math.cos(a) * (r + 19), cy + Math.sin(a) * (r + 19)); }
  }
}
