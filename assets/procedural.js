// Процедурные косметические фильтры uBlock Origin (`##.ad:has-text(...)`, `:upward(2)`,
// `:matches-css(...)`, `:remove()`...). Правила приходят от движка Brave в JSON;
// Rust подставляет их перед этим кодом как `const filters = [...]`.
(() => {
  if (!filters.length) return;

  const toRe = (s) => {
    const m = /^\/(.+)\/([gimsu]*)$/.exec(s);
    if (m) { try { return new RegExp(m[1], m[2]); } catch (e) { return null; } }
    return null;
  };
  const textMatcher = (arg) => {
    const re = toRe(arg);
    return re ? (t) => re.test(t) : (t) => t.includes(arg);
  };
  // `name="value"` / `"name"` / `/re/="/re/"`
  const attrMatcher = (arg) => {
    const m = /^"?(.+?)"?(?:="?(.*?)"?)?$/.exec(arg) || [];
    const nameRe = toRe(m[1] || ''), valueRe = m[2] !== undefined ? toRe(m[2]) : null;
    const nameOk = (n) => nameRe ? nameRe.test(n) : n === m[1];
    const valueOk = (v) => m[2] === undefined || (valueRe ? valueRe.test(v) : v === m[2]);
    return (el) => [...el.attributes].some(a => nameOk(a.name) && valueOk(a.value));
  };
  const cssMatcher = (arg, pseudo) => {
    const i = arg.indexOf(':');
    if (i < 0) return () => false;
    const prop = arg.slice(0, i).trim(), raw = arg.slice(i + 1).trim();
    const re = toRe(raw);
    return (el) => {
      const v = getComputedStyle(el, pseudo).getPropertyValue(prop);
      return re ? re.test(v) : v === raw;
    };
  };
  const relQuery = (el, sel) => {
    const s = sel.trim();
    if (s.startsWith('+') || s.startsWith('~')) {
      const out = [];
      for (let n = el.nextElementSibling; n; n = n.nextElementSibling) {
        if (n.matches(s.slice(1).trim())) { out.push(n); if (s[0] === '+') break; }
        else if (s[0] === '+') break;
      }
      return out;
    }
    try { return [...el.querySelectorAll(':scope ' + s)]; } catch (e) { return []; }
  };

  // Один оператор: список элементов → новый список.
  const ops = {
    'css-selector': (els, arg, first) => {
      if (first) { try { return [...document.querySelectorAll(arg)]; } catch (e) { return []; } }
      return els.flatMap(el => relQuery(el, arg));
    },
    'has-text': (els, arg) => { const t = textMatcher(arg); return els.filter(el => t(el.textContent || '')); },
    'matches-attr': (els, arg) => { const f = attrMatcher(arg); return els.filter(f); },
    'matches-css': (els, arg) => { const f = cssMatcher(arg, null); return els.filter(f); },
    'matches-css-before': (els, arg) => { const f = cssMatcher(arg, '::before'); return els.filter(f); },
    'matches-css-after': (els, arg) => { const f = cssMatcher(arg, '::after'); return els.filter(f); },
    'matches-path': (els, arg) => { const t = textMatcher(arg); return t(location.pathname + location.search) ? els : []; },
    'min-text-length': (els, arg) => els.filter(el => (el.textContent || '').length >= +arg),
    'upward': (els, arg) => els.map(el => {
      if (/^\d+$/.test(arg)) { let n = el; for (let i = 0; i < +arg && n; i++) n = n.parentElement; return n; }
      try { return el.parentElement && el.parentElement.closest(arg); } catch (e) { return null; }
    }).filter(Boolean),
    'xpath': (els, arg, first) => {
      const roots = first ? [document] : els;
      const out = [];
      for (const root of roots) {
        try {
          const r = document.evaluate(arg, root, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
          for (let i = 0; i < r.snapshotLength; i++) { const n = r.snapshotItem(i); if (n.nodeType === 1) out.push(n); }
        } catch (e) { }
      }
      return out;
    },
  };

  const select = (selector) => {
    let els = [];
    selector.forEach((op, i) => {
      const f = ops[op.type];
      els = f ? f(els, op.arg, i === 0) : [];
    });
    return [...new Set(els)];
  };

  const apply = (el, action) => {
    if (!action) { el.style.setProperty('display', 'none', 'important'); return; }
    switch (action.type) {
      case 'remove': el.remove(); break;
      case 'style': el.style.cssText += ';' + action.arg; break;
      case 'remove-attr': el.removeAttribute(action.arg); break;
      case 'remove-class': el.classList.remove(action.arg); break;
    }
  };

  const run = () => {
    for (const f of filters) {
      try { for (const el of select(f.selector)) apply(el, f.action); } catch (e) { }
    }
  };

  let timer = 0;
  const schedule = () => { if (!timer) timer = setTimeout(() => { timer = 0; run(); }, 120); };
  const start = () => {
    run();
    new MutationObserver(schedule).observe(document.documentElement, { childList: true, subtree: true });
  };
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start, { once: true });
  else start();
})();
