// The map on the Home page. The way your traffic takes runs through the power button: from your country, through V2Link, to the
// country the VPN comes out in. The map itself is a still picture, drawn again only when it moves; the moving part is a thin
// layer above it that rests whenever nothing flows, so an open window costs next to nothing.
(function (root) {
  'use strict';
  // roughly the middle of each country: latitude, longitude
  const AT = {};
  'AD42.5,1.5 AE24,54 AF34,66 AG17,-62 AL41,20 AM40,45 AO-12,18 AR-35,-65 AT47.6,14 AU-26,134 AZ40.3,47.7 BA44,18 BB13,-59.5 BD24,90 BE50.7,4.6 BF12.5,-1.7 BG42.7,25.4 BH26,50.5 BI-3.4,30 BJ9.5,2.3 BN4.5,114.7 BO-17,-65 BR-11,-52 BS24,-76 BT27.5,90.4 BW-22,24 BY53.5,28 BZ17,-88.7 CA55,-100 CD-3,23.5 CF6.6,20.5 CG-1,15.5 CH46.8,8.2 CI7.6,-5.6 CL-33,-71 CM5.5,12.5 CN35,103 CO4,-73 CR10,-84 CU21.8,-79 CV15,-24 CY35,33.2 CZ49.8,15.5 DE51,10.3 DJ11.6,42.6 DK56,9.5 DO18.9,-70.5 DZ28.5,2.6 EC-1.4,-78.6 EE58.7,25.5 EG27,30 ER15.2,39 ES40.2,-3.6 ET9,39.6 FI63,26 FJ-17.8,178 FR46.6,2.5 GA-.6,11.8 GB53,-1.6 GE42.2,43.5 GH7.9,-1.2 GI36.1,-5.3 GL70,-41 GM13.4,-15.5 GN10.4,-10.9 GQ1.7,10.5 GR39,22 GT15.7,-90.3 GW12,-15 GY5,-59 HK22.3,114.2 HN14.8,-86.6 HR45.3,16 HT19,-72.5 HU47.2,19.4 ID-4,117 IE53.2,-8 IL31.4,35 IN22.5,79 IQ33,43.7 IR32.5,54 IS65,-18.6 IT42.8,12.6 JM18.1,-77.3 JO31.2,36.6 JP36.5,138 KE.5,37.9 KG41.5,74.6 KH12.7,105 KM-11.9,43.9 KP40.2,127.2 KR36.4,127.8 KW29.3,47.6 KZ48,67 LA18.5,103.8 LB33.9,35.9 LI47.2,9.5 LK7.6,80.7 LR6.4,-9.3 LS-29.6,28.2 LT55.3,23.9 LU49.8,6.1 LV56.9,24.9 LY27,18 MA31.9,-6.3 MC43.7,7.4 MD47.2,28.5 ME42.8,19.2 MG-19.4,46.7 MK41.6,21.7 ML17.3,-3.5 MM21,96.5 MN46.8,103 MO22.2,113.5 MR20.3,-10.4 MT35.9,14.4 MU-20.3,57.6 MV3.7,73.5 MW-13.2,34.3 MX24,-102.5 MY4.1,102.5 MZ-17.3,35.5 NA-22.1,17.2 NE17.4,9.4 NG9.6,8.1 NI12.8,-85 NL52.2,5.6 NO61.5,9 NP28.3,84 NZ-41.8,172 OM20.6,56 PA8.5,-80 PE-9.2,-74.4 PG-6.5,145 PH12,122.9 PK30,69.4 PL52.1,19.4 PR18.2,-66.5 PS31.9,35.2 PT39.6,-8 PY-23.3,-58.4 QA25.3,51.2 RO45.9,25 RS44.2,20.8 RU56,44 RW-2,29.9 SA24,44.6 SC-4.7,55.5 SD16,30 SE60.5,16 SG1.35,103.8 SI46.1,14.8 SK48.7,19.5 SL8.6,-11.8 SM43.9,12.5 SN14.4,-14.5 SO4.8,45.7 SR4.1,-55.9 SS7.3,30.2 SV13.7,-88.9 SY35,38.5 SZ-26.6,31.5 TD15.4,18.6 TG8.5,1 TH15.1,101 TJ38.5,71 TL-8.8,125.8 TM39.1,59.4 TN34.1,9.6 TR39,35.2 TT10.5,-61.3 TW23.8,121 TZ-6.3,34.8 UA49,31.4 UG1.3,32.4 US39.5,-98 UY-32.8,-56 UZ41.8,63 VA41.9,12.5 VE7.1,-66.2 VN16.6,106.3 XK42.6,20.9 YE15.9,47.6 ZA-29,25 ZM-13.5,27.8 ZW-19,29.9'
    .split(' ').forEach((x) => { const [a, b] = x.slice(2).split(','); AT[x.slice(0, 2)] = [+a, +b]; });
  const R = Math.PI / 180, miller = (lat) => -1.25 * Math.log(Math.tan(Math.PI / 4 + .4 * lat * R)) / R, spot = (cc) => { const p = AT[cc]; return p ? [p[1], miller(p[0])] : null; };

  // ---------- the outlines ----------
  let W = null;
  function world() {
    if (W) return W;
    const s = atob(root.V2MapData.arcs), arcs = [], Q = 40; let i = 0;
    const next = () => { let r = 0, k = 0, b; do { b = s.charCodeAt(i++); r |= (b & 127) << k; k += 7; } while (b > 127); return r & 1 ? -((r + 1) >> 1) : r >> 1; };
    while (i < s.length) { const h = next(), n = h < 0 ? -h : h >> 1, a = new Float32Array(n * 2); let x = 0, y = 0; for (let k = 0; k < n; k++) { x += next(); y += next(); a[k * 2] = x / Q; a[k * 2 + 1] = y / Q; } arcs.push({ a, kind: h < 0 ? 'inner' : h & 1 ? 'border' : 'coast' }); }
    // Russia, Fiji and Antarctica cross the date line: go on past 180° there, not back across the whole map (every shape is drawn three times, a full turn apart)
    const add = (p, a, back, start, at) => { const n = a.length / 2; for (let k = start ? 0 : 1; k < n; k++) { const j = back ? n - 1 - k : k, y = a[j * 2 + 1]; let x = a[j * 2] + at.turn; if (k || !start) { while (x - at.x > 180) { x -= 360; at.turn -= 360; } while (x - at.x < -180) { x += 360; at.turn += 360; } p.lineTo(x, y); } else { at.first = x; p.moveTo(x, y); } at.x = x; if (at.box) { const b = at.box; b[0] = Math.min(b[0], x); b[2] = Math.max(b[2], x); b[1] = Math.min(b[1], y); b[3] = Math.max(b[3], y); } } };
    const land = new Path2D(), border = new Path2D(), coast = new Path2D(), by = new Map();
    for (const t of root.V2MapData.shape.split(';')) {
      const cc = t.slice(0, 2), p = new Path2D(), box = [1e9, 1e9, -1e9, -1e9];
      for (const poly of t.slice(2).split('|')) for (const ring of poly.split('/')) { const at = { turn: 0, x: 0, first: 0, box }; ring.split(',').forEach((v, k) => { const back = v[0] === '-'; add(p, arcs[+(back ? v.slice(1) : v)].a, back, !k, at); }); if (Math.abs(at.x - at.first) > 180) { p.lineTo(at.x, 200); p.lineTo(at.first, 200); } p.closePath(); } // around a pole: closed below the picture
      land.addPath(p); if (cc !== '--') by.set(cc, { cc, p, box });
    }
    for (const x of arcs) if (x.kind !== 'inner') { add(x.kind === 'border' ? border : coast, x.a, false, true, { turn: 0, x: 0 }); }
    return (W = { land, border, coast, by });
  }

  const ease = (t) => (t < .5 ? 4 * t * t * t : 1 - Math.pow(-2 * t + 2, 3) / 2), lerp = (a, b, t) => a + (b - a) * t;
  function rgb(c) { const m = /^#([0-9a-f]{6})$/i.exec(c.trim()); if (m) { const n = parseInt(m[1], 16); return [n >> 16, n >> 8 & 255, n & 255]; } const k = c.match(/[\d.]+/g); return k ? k.slice(0, 3).map(Number) : [200, 200, 200]; }

  class WorldMap {
    /** box: the hero element · o: { still(): nothing may move, name(cc), button: the power button } */
    constructor(box, o) {
      this.box = box; this.o = o; const cv = (c) => { const x = document.createElement('canvas'); x.className = c; x.setAttribute('aria-hidden', 'true'); box.prepend(x); return x; }; this.top = cv('map-flow'); this.back = cv('map-back');
      this.g = this.back.getContext('2d'); this.f = this.top.getContext('2d'); this.state = 'off'; this.from = this.to = null; this.others = []; this.flow = [0, 0]; this.view = null; this.lit = 0; this.dots = []; this.owe = [0, 0]; this.t = 0; this.wave = -1; this.hover = null;
      const tag = (c) => { const x = document.createElement('div'); x.className = 'map-tag ' + c; box.append(x); return x; }; this.tagA = tag('home'); this.tagB = tag('server'); this.tip = document.createElement('div'); this.tip.className = 'map-tip'; box.append(this.tip);
      this.colors(); new ResizeObserver(() => { this.size(); }).observe(box); new IntersectionObserver((e) => { this.seen = e[e.length - 1].isIntersecting; this.run(); }).observe(box); this.seen = true;
      document.addEventListener('visibilitychange', () => this.run()); for (const n of ['focus', 'blur']) root.addEventListener(n, () => this.run());
      box.addEventListener('pointermove', (e) => { if (e.target.closest('button, .segmented')) return this.point(null); const r = box.getBoundingClientRect(); this.mx = e.clientX - r.left; this.my = e.clientY - r.top; if (!this.hq) this.hq = setTimeout(() => { this.hq = 0; this.point(this.at(this.mx, this.my)); }, 40); });
      box.addEventListener('pointerleave', () => { clearTimeout(this.hq); this.hq = 0; this.point(null); }); this.size();
    }
    colors() { const s = getComputedStyle(document.documentElement), v = (n) => rgb(s.getPropertyValue(n) || '#888888'); this.col = { ink: v('--label'), dim: v('--label-2'), on: v('--green'), down: v('--down'), up: v('--up'), warn: v('--orange'), card: v('--card') }; this.dark = document.documentElement.dataset.theme !== 'light'; this.stale = true; this.run(); }
    size() {
      const w = this.box.clientWidth, h = this.box.clientHeight, d = Math.min(2, root.devicePixelRatio || 1); if (!w || !h || (w === this.w && h === this.h && d === this.d)) return; this.w = w; this.h = h; this.d = d;
      for (const c of [this.back, this.top]) { c.width = Math.round(w * d); c.height = Math.round(h * d); } const b = this.o.button.getBoundingClientRect(), r = this.box.getBoundingClientRect(); this.bx = b.left - r.left + b.width / 2; this.by = b.top - r.top + b.height / 2; this.br = b.width / 2 + 12;
      // a canvas with a new size is empty. It is filled right here, before the window shows this frame; a frame later the map would blink with every step
      this.view = this.frame(); this.trip = null; this.stale = true; this.labels(); if (this.seen && !document.hidden) { this.paint(); this.draw(0); } this.run();
    }

    // ---------- what to show ----------
    /** state: off | busy | on · from, to: country codes · others: [{ cc, kind: vpn|direct, n }] · flow: [down, up] in bytes per second · ping */
    set(x) {
      const was = this.state, key = `${this.from}>${this.to}`;
      if (x.flow) { this.flow = x.flow; if (Object.keys(x).length === 1) { this.run(); return; } }
      if (x.state) this.state = x.state; if ('from' in x) this.from = AT[x.from] ? x.from : null; if ('to' in x) this.to = AT[x.to] ? x.to : null; if ('ping' in x) this.ping = x.ping;
      if (x.others) { const k = x.others.map((o) => o.cc + o.kind + o.n).join(); if (k !== this.ok) { this.ok = k; this.others = x.others.filter((o) => AT[o.cc]); this.stale = true; } }
      if (this.state !== was) { this.stale = true; if (this.state === 'on') { this.wave = 0; this.dots = []; } }
      if (this.w && (`${this.from}>${this.to}` !== key || !this.view)) this.move(this.frame());
      this.labels(); this.run();
    }
    /** the view in which both countries lie on opposite sides of the button, clear of the texts in the corners */
    frame() {
      const { w, h, bx, by } = this, a = this.from && spot(this.from); let b = this.to && spot(this.to); const least = w / 360 * 1.02;
      if (!a) return { x: 25, y: miller(28), s: Math.max(least, w / 200) };
      if (!b || this.to === this.from) { const s = Math.max(least, Math.min(9, w / 95)); if (!b) return { x: a[0] + w * .25 / s, y: a[1] + h * .04 / s, s }; b = [a[0] + 7, a[1] - 2]; const z = Math.min(40, w * .25 / 3.5); return { x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2, s: z }; }
      if (b[0] - a[0] > 180) b = [b[0] - 360, b[1]]; else if (b[0] - a[0] < -180) b = [b[0] + 360, b[1]]; // the short way round
      const dx = Math.abs(b[0] - a[0]) / 2, dy = Math.abs(b[1] - a[1]) / 2, up = Math.max(64, Math.min(by - 96, h - 84 - by)), s = Math.max(least, Math.min(58, w * .3 / Math.max(.5, dx), up / Math.max(.3, dy))), mid = { x: (a[0] + b[0]) / 2, y: (a[1] + b[1]) / 2, s };
      // one above the other, or right next to each other: they would hide behind the button, so both go to the right of it and the way makes a loop through it
      return dx * s < this.br + 30 ? { ...mid, x: mid.x - w * .26 / s } : mid;
    }
    move(to) { if (this.o.still() || !this.view || document.hidden) { this.view = to; this.trip = null; } else this.trip = { a: { ...this.view }, b: to, at: performance.now(), ms: 1000 }; this.stale = true; }
    /** map position → place in the picture */
    px(p, v = this.view) { let x = p[0]; while (x - v.x > 180) x -= 360; while (x - v.x < -180) x += 360; return [this.bx + (x - v.x) * v.s, this.by + (p[1] - v.y) * v.s]; }

    // ---------- the still picture ----------
    paint() {
      const { g, w, h, d, view: v, col } = this, M = world(), c = (k, a) => `rgba(${k.join()},${a})`, D = this.dark, moving = !!this.trip, on = this.state === 'on'; g.setTransform(d, 0, 0, d, 0, 0); g.globalCompositeOperation = 'source-over'; g.shadowBlur = 0; g.clearRect(0, 0, w, h);
      const each = (fn) => { for (const o of [-360, 0, 360]) { const x0 = this.bx + (o - 200 - v.x) * v.s; if (x0 > w || x0 + 400 * v.s < 0) continue; g.setTransform(d * v.s, 0, 0, d * v.s, d * (this.bx + (o - v.x) * v.s), d * (this.by - v.y * v.s)); fn(1 / v.s); } g.setTransform(d, 0, 0, d, 0, 0); };
      // a faint grid, like a chart
      const step = v.s > 14 ? 5 : v.s > 6 ? 10 : 20; g.strokeStyle = c(col.ink, D ? .028 : .045); g.lineWidth = 1; g.beginPath(); for (let l = Math.ceil((v.x - this.bx / v.s) / step) * step; l < v.x + (w - this.bx) / v.s; l += step) { const x = Math.round(this.bx + (l - v.x) * v.s) + .5; g.moveTo(x, 0); g.lineTo(x, h); } for (let l = -80; l <= 80; l += step) { const y = Math.round(this.by + (miller(l) - v.y) * v.s) + .5; if (y > 0 && y < h) { g.moveTo(0, y); g.lineTo(w, y); } } g.stroke();
      each((u) => { g.fillStyle = c(col.ink, D ? .042 : .05); g.fill(M.land, 'evenodd'); g.lineJoin = 'round'; g.lineWidth = .7 * u; g.strokeStyle = c(col.ink, D ? .1 : .13); g.stroke(M.border); g.lineWidth = .9 * u; g.strokeStyle = c(col.ink, D ? .2 : .26); g.stroke(M.coast); });
      const shape = (cc, fill, line, glow, width) => { const m = M.by.get(cc); if (!m) return; each((u) => { g.save(); if (glow && !moving) { g.shadowColor = glow; g.shadowBlur = 22 * d; } g.fillStyle = fill; g.fill(m.p, 'evenodd'); g.lineWidth = width * u; g.strokeStyle = line; g.stroke(m.p); g.restore(); }); };
      for (const o of this.others) if (o.cc !== this.to && o.cc !== this.from) shape(o.cc, c(o.kind === 'vpn' ? col.on : col.ink, D ? .07 : .08), c(o.kind === 'vpn' ? col.on : col.ink, .28), null, .9);
      if (this.hover && this.hover !== this.to && this.hover !== this.from) shape(this.hover, c(col.ink, .09), c(col.ink, .5), null, 1);
      if (this.from) shape(this.from, c(col.ink, D ? .1 : .1), c(col.ink, .72), c(col.ink, D ? .4 : .2), 1.2);
      if (this.to && this.to !== this.from) on ? shape(this.to, c(col.on, D ? .2 : .18), c(col.on, .95), c(col.on, .7), 1.4) : shape(this.to, c(col.dim, .1), c(col.dim, .6), null, 1.1);
      // where the traffic goes on to, from the server or from here
      const hubA = this.from && this.px(spot(this.from)), hubB = this.to && on && this.px(spot(this.to)); if (!moving) for (const o of this.others.slice(0, 9)) { const e = this.px(spot(o.cc)), hub = o.kind === 'vpn' && hubB ? hubB : hubA; if (!hub || Math.hypot(e[0] - hub[0], e[1] - hub[1]) < 26) continue; const mx = (hub[0] + e[0]) / 2, my = (hub[1] + e[1]) / 2 - Math.min(60, Math.hypot(e[0] - hub[0], e[1] - hub[1]) * .18), k = o.kind === 'vpn' ? col.on : col.dim; g.strokeStyle = c(k, .19); g.lineWidth = 1; g.beginPath(); g.moveTo(...hub); g.quadraticCurveTo(mx, my, ...e); g.stroke(); g.fillStyle = c(k, .75); g.beginPath(); g.arc(e[0], e[1], 2.2, 0, 7); g.fill(); }
      // the edges fade into the card
      g.globalCompositeOperation = 'destination-in'; const e = g.createRadialGradient(this.bx, this.by, Math.min(w, h) * .3, this.bx, this.by, w * .62); e.addColorStop(0, '#000'); e.addColorStop(.62, 'rgba(0,0,0,.85)'); e.addColorStop(1, 'rgba(0,0,0,.12)'); g.fillStyle = e; g.fillRect(0, 0, w, h); g.globalCompositeOperation = 'source-over'; this.stale = false;
    }

    // ---------- the way, and what moves on it ----------
    way() {
      const c = [this.bx, this.by], a = this.from && this.px(spot(this.from)); let b = this.to && this.px(spot(this.to)); if (!a) return null; if (this.to === this.from) b = [c[0] * 2 - a[0], c[1] * 2 - a[1]];
      const open = !b; if (open) b = [c[0] + this.w * .3, c[1] - this.h * .04];
      const bend = (p, q) => { const L = Math.hypot(q[0] - p[0], q[1] - p[1]), k = Math.min(52, L * .2); return [(p[0] + q[0]) / 2, (p[1] + q[1]) / 2 - k]; }, h1 = bend(a, c), h2 = bend(c, b), pts = [], half = (p, h, q) => { for (let i = 0; i < 40; i++) { const t = i / 40, u = 1 - t; pts.push([u * u * p[0] + 2 * u * t * h[0] + t * t * q[0], u * u * p[1] + 2 * u * t * h[1] + t * t * q[1]]); } };
      half(a, h1, c); half(c, h2, b); pts.push(b); return { a, b, c, h1, h2, pts, open };
    }
    draw(dt) {
      const { f, d, w, h, col } = this, still = this.o.still(), on = this.state === 'on', busy = this.state === 'busy'; f.setTransform(d, 0, 0, d, 0, 0); f.clearRect(0, 0, w, h); const P = (this.path = this.way()); if (!P) return; this.t += dt;
      const goal = on ? 1 : busy ? .5 : 0, c = (k, a) => `rgba(${k.join()},${a})`; this.lit = still ? goal : goal > this.lit ? Math.min(goal, this.lit + dt * (busy ? .9 : 1.25)) : Math.max(goal, this.lit - dt * 2.4);
      const trace = () => { f.beginPath(); f.moveTo(...P.a); f.quadraticCurveTo(...P.h1, ...P.c); if (!P.open) f.quadraticCurveTo(...P.h2, ...P.b); };
      f.lineCap = 'round'; if (this.lit < 1 || P.open) { f.setLineDash([2, 7]); f.strokeStyle = c(col.dim, .7); f.lineWidth = 1.6; trace(); if (P.open) { f.stroke(); f.beginPath(); f.moveTo(...P.c); f.quadraticCurveTo(...P.h2, ...P.b); const o = f.createLinearGradient(...P.c, ...P.b); o.addColorStop(0, c(col.dim, .6)); o.addColorStop(1, c(col.dim, 0)); f.strokeStyle = o; } f.stroke(); f.setLineDash([]); }
      if (this.lit > .01) { // the part that carries, drawn from here to there while connecting
        const n = Math.max(1, Math.round((P.pts.length - 1) * this.lit)), e = P.pts[n], gr = f.createLinearGradient(...P.a, ...P.b); gr.addColorStop(0, c(col.ink, .95)); gr.addColorStop(.45, c(col.on, 1)); gr.addColorStop(1, c(col.on, 1));
        for (const [lw, al] of [[9, .1], [5, .2], [2.2, 1]]) { f.globalAlpha = al; f.strokeStyle = gr; f.lineWidth = lw; f.beginPath(); P.pts.slice(0, n + 1).forEach((p, i) => (i ? f.lineTo(p[0], p[1]) : f.moveTo(p[0], p[1]))); f.stroke(); } f.globalAlpha = 1; if (this.lit < 1) this.ball(e, col.on, 3.4);
      }
      if (on && this.lit === 1 && this.flows()) this.pulses(P, dt); else this.dots = [];
      this.ball(P.a, col.ink, 3.6); this.ring(P.a, col.ink, 8, .5); if (!P.open) { this.ball(P.b, on && this.lit === 1 ? col.on : col.dim, 4); this.ring(P.b, on ? col.on : col.dim, 9, .55); }
      if (this.wave >= 0 && this.lit === 1) { this.wave += dt * .9; if (this.wave > 1 || still) this.wave = -1; else for (const k of [0, .25]) { const t = this.wave - k; if (t > 0) this.ring(P.b, col.on, 9 + t * 62, (1 - t) * .7); } }
    }
    ball(p, k, r) { const f = this.f; f.fillStyle = `rgba(${k.join()},.22)`; f.beginPath(); f.arc(p[0], p[1], r * 2.1, 0, 7); f.fill(); f.fillStyle = `rgb(${k.join()})`; f.beginPath(); f.arc(p[0], p[1], r, 0, 7); f.fill(); }
    ring(p, k, r, a) { const f = this.f; f.strokeStyle = `rgba(${k.join()},${Math.max(0, a)})`; f.lineWidth = 1.2; f.beginPath(); f.arc(p[0], p[1], r, 0, 7); f.stroke(); }
    /** the more traffic, the more of them: downloads run towards you, uploads away */
    pulses(P, dt) {
      this.flow.forEach((b, i) => { this.owe[i] += (b > 6000 ? Math.min(5, .45 + Math.log2(1 + b / 9000) * .55) : 0) * dt; while (this.owe[i] >= 1) { this.owe[i]--; if (this.dots.length < 14) this.dots.push({ i, at: 0, v: .42 + Math.random() * .16 }); } });
      const f = this.f, n = P.pts.length - 1, at = (t) => { const x = Math.max(0, Math.min(n, t * n)), i = Math.min(n - 1, Math.floor(x)), u = x - i, p = P.pts[i], q = P.pts[i + 1]; return [p[0] + (q[0] - p[0]) * u, p[1] + (q[1] - p[1]) * u]; };
      this.dots = this.dots.filter((q) => (q.at += dt * q.v) < 1);
      for (const q of this.dots) { const k = q.i ? this.col.up : this.col.down, pos = (t) => at(q.i ? t : 1 - t), fade = Math.min(1, q.at * 8, (1 - q.at) * 8); f.lineWidth = 3.4; for (let e = 0; e < 5; e++) { const t = q.at - e * .015; if (t < .003) break; f.strokeStyle = `rgba(${k.join()},${fade * (1 - e / 5)})`; f.beginPath(); f.moveTo(...pos(t)); f.lineTo(...pos(Math.max(0, t - .011))); f.stroke(); } const p = pos(q.at); f.fillStyle = `rgba(${this.dark ? '255,255,255' : k.join()},${fade * .95})`; f.beginPath(); f.arc(p[0], p[1], 1.9, 0, 7); f.fill(); }
    }

    // ---------- texts ----------
    labels() {
      const nm = (cc) => this.o.name(cc) || cc, on = this.state === 'on', put = (el, cc, name, sub) => { el.classList.toggle('show', !!cc && !this.trip); el.dataset.cc = cc || ''; if (cc && el.dataset.k !== name + sub) { el.dataset.k = name + sub; el.replaceChildren(Object.assign(document.createElement('b'), { textContent: name }), Object.assign(document.createElement('span'), { textContent: sub })); } };
      put(this.tagA, this.from, this.from ? nm(this.from) : '', 'you'); put(this.tagB, this.to !== this.from ? this.to : null, this.to ? nm(this.to) : '', on ? (this.ping > 0 ? this.ping + ' ms' : 'VPN') : 'VPN server'); this.tagB.classList.toggle('on', on); if (!this.view) return;
// beside the point, on the side away from the button, so it never covers the way or the texts below
      for (const [el, cc] of [[this.tagA, this.from], [this.tagB, this.to]]) { if (!cc) continue; const [x, y] = this.px(spot(cc)), left = x < this.bx, w = el.offsetWidth || 90, want = left ? x - w - 17 : x + 17, X = Math.max(8, Math.min(this.w - w - 8, want)), tight = X !== want; el.style.transform = `translate(${Math.round(tight ? Math.max(8, Math.min(this.w - w - 8, x - w / 2)) : X)}px, ${Math.round(Math.max(8, Math.min(this.h - 92, tight ? y + 17 : y - 13)))}px)`; }
    }
    at(x, y) { if (!this.view || this.trip || Math.hypot(x - this.bx, y - this.by) < this.br) return null; const v = this.view; let X = v.x + (x - this.bx) / v.s; const Y = v.y + (y - this.by) / v.s; while (X > 180) X -= 360; while (X < -180) X += 360; const g = this.g; g.save(); g.setTransform(1, 0, 0, 1, 0, 0); let hit = null; for (const m of world().by.values()) { if (Y < m.box[1] || Y > m.box[3]) continue; if ([X, X + 360, X - 360].some((x) => x >= m.box[0] && x <= m.box[2] && g.isPointInPath(m.p, x, Y, 'evenodd'))) { hit = m.cc; break; } } g.restore(); return hit; }
    point(cc) {
      if (cc !== this.hover) { this.hover = cc; this.stale = true; this.run(); } this.tip.classList.toggle('show', !!cc); if (!cc) return;
      const o = this.others.filter((z) => z.cc === cc), n = o.reduce((a, z) => a + z.n, 0), what = cc === this.to && this.state === 'on' ? 'the VPN comes out here' : cc === this.from ? 'you are here' : n ? `${n} connection${n === 1 ? '' : 's'} right now` : 'no connections'; this.tip.replaceChildren(Object.assign(document.createElement('b'), { textContent: this.o.name(cc) || cc }), Object.assign(document.createElement('span'), { textContent: what }));
      const r = this.tip.offsetWidth; this.tip.style.transform = `translate(${Math.round(Math.max(8, Math.min(this.w - r - 8, this.mx + 14)))}px, ${Math.round(Math.max(8, this.my - 44))}px)`;
    }

    // ---------- only as many pictures as needed ----------
    /** traffic worth showing, while the window is being used. In view but not in use, the map stands still */
    flows() { return this.state === 'on' && !this.o.still() && document.hasFocus() && (this.flow[0] > 6000 || this.flow[1] > 6000 || this.dots.length > 0); }
    run() {
      if (!this.w || !this.seen || document.hidden || this.raf) return; let last = performance.now();
      // the timer comes first: asking for a frame each time would make 165 of them a second on a fast screen
      const next = (ms) => { this.raf = setTimeout(() => { this.raf = requestAnimationFrame(step); }, ms); };
      const step = (now) => {
        this.raf = 0; if (!this.seen || document.hidden) return; const dt = Math.min(.12, Math.max(0, now - last) / 1000); last = now;
        if (this.trip) { const T = this.trip, t = Math.min(1, (now - T.at) / T.ms), e = ease(t); this.view = { x: lerp(T.a.x, T.b.x, e), y: lerp(T.a.y, T.b.y, e), s: Math.exp(lerp(Math.log(T.a.s), Math.log(T.b.s), e)) }; if (t === 1) { this.trip = null; this.labels(); } this.stale = true; }
        if (this.stale) this.paint(); this.draw(dt);
        if (this.trip || this.stale || this.wave >= 0 || this.lit !== (this.state === 'on' ? 1 : this.state === 'busy' ? .5 : 0)) next(14); else if (this.flows()) next(46);
      };
      this.raf = requestAnimationFrame((n) => { last = n - 40; step(n); });
    }
  }
  root.V2Map = { WorldMap, knows: (cc) => !!AT[cc] };
})(typeof self !== 'undefined' ? self : globalThis);
