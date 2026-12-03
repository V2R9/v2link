// V2Link translations. The UI is written in English; this file swaps every English text on screen (text, placeholders,
// tooltips) for the chosen language, including text the app changes later. Sentences with values use {0}, {1}, …
// Languages live in lang-*.js: V2I18n.add('fa', { 'English text': 'ترجمه', … }).
(function (root) {
  'use strict';
  const LANGS = { en: 'English' }; // add a language here and load its lang-xx.js
  const RTL = new Set(['fa']);
  const KEY = 'v2link-lang';

  function detect() {
    const n = String((root.navigator && (navigator.languages && navigator.languages[0])) || (root.navigator && navigator.language) || 'en').toLowerCase();
    const base = n.split('-')[0];
    return LANGS[base] ? base : 'en';
  }
  let choice = 'auto';
  try { choice = localStorage.getItem(KEY) || 'auto'; } catch (e) { /* ignore */ }
  const lang = choice !== 'auto' && LANGS[choice] ? choice : detect();

  const exact = new Map();     // English → translation
  const patterns = [];         // [regex, translation, order of {n} in the English text]
  const norm = (s) => s.replace(/\s+/g, ' ').trim();
  const esc = (s) => s.replace(/[.*+?^$()|[\]\\]/g, '\\$&');

  function add(code, dict) {
    if (code !== lang) return;
    for (const [en, tr] of Object.entries(dict)) {
      if (!tr) continue;
      if (/\{\d\}/.test(en)) {
        const order = [];
        const src = esc(norm(en)).replace(/\{(\d)\}/g, (_, d) => { order.push(d); return '([\\s\\S]+?)'; });
        patterns.push([new RegExp('^' + src + '$'), tr, order, norm(en).replace(/\{\d\}/g, '').length]);
      } else exact.set(norm(en), tr);
    }
    patterns.sort((x, y) => y[3] - x[3]); // most specific (longest fixed text) first
  }

  // translate one string; keeps surrounding spaces
  function t(s) {
    if (lang === 'en' || s == null) return s;
    const str = String(s);
    const k = norm(str);
    if (!k || !/[A-Za-z]/.test(k)) return str;
    let out = exact.get(k);
    if (out == null) {
      for (const [re, tr, order] of patterns) {
        const m = k.match(re);
        if (m) { out = tr.replace(/\{(\d)\}/g, (_, d) => { const i = order.indexOf(d); return i >= 0 ? t(m[i + 1]) : ''; }); break; }
      }
    }
    if (out == null) return str;
    const lead = str.match(/^\s*/)[0], trail = str.match(/\s*$/)[0];
    return lead + out + trail;
  }
  // formatted: t('Using {0} · {1} ms', name, ms)
  const tf = (en, ...v) => t(en.replace(/\{(\d)\}/g, (_, d) => v[d]));

  const ATTRS = ['placeholder', 'title', 'aria-label', 'label'];
  const SKIP = 'script,style,textarea,pre,code,.mono,.no-i18n,input';
  function translateNode(n) {
    if (n.nodeType === 3) {
      const p = n.parentElement;
      if (!p || p.closest(SKIP)) return;
      const v = t(n.nodeValue);
      if (v !== n.nodeValue) n.nodeValue = v;
    } else if (n.nodeType === 1) {
      if (n.matches && n.matches('script,style')) return;
      for (const a of ATTRS) if (n.hasAttribute && n.hasAttribute(a)) { const v = n.getAttribute(a), w = t(v); if (w !== v) n.setAttribute(a, w); }
      if (n.querySelectorAll) n.querySelectorAll(ATTRS.map((a) => `[${a}]`).join(',')).forEach((e) => ATTRS.forEach((a) => { if (e.hasAttribute(a)) { const v = e.getAttribute(a), w = t(v); if (w !== v) e.setAttribute(a, w); } }));
      const w = document.createTreeWalker(n, NodeFilter.SHOW_TEXT);
      let x; while ((x = w.nextNode())) translateNode(x);
    }
  }

  function start() {
    document.documentElement.lang = lang;
    document.documentElement.dir = RTL.has(lang) ? 'rtl' : 'ltr';
    if (lang === 'en') return;
    translateNode(document.body);
    new MutationObserver((list) => {
      for (const m of list) {
        if (m.type === 'characterData') translateNode(m.target);
        else if (m.type === 'attributes') translateNode(m.target.nodeType === 1 ? m.target : m.target.parentNode);
        else m.addedNodes.forEach(translateNode);
      }
    }).observe(document.body, { subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ATTRS });
  }

  function setLang(code) {
    try { if (code === 'auto') localStorage.removeItem(KEY); else localStorage.setItem(KEY, code); } catch (e) { /* ignore */ }
  }

  root.V2I18n = { LANGS, lang, choice, rtl: RTL.has(lang), add, t, tf, start, setLang, detect };
})(typeof self !== 'undefined' ? self : globalThis);
