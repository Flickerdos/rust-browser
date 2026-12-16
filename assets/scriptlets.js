// Библиотека скриптлетов, совместимая по именам с uBlock Origin (+js(...) правила).
// Каждый блок начинается с заголовка "//# name: ...". Формат читает src/scriptlets.rs.
//   //# aliases: — альтернативные имена (как в uBO)
//   //# deps:    — вспомогательные функции, которые нужно подключить
//   //# kind: fn — вспомогательная функция (не вызывается правилами напрямую)
//   //# trusted  — только для доверенных списков (uBlock filters)

//# name: rb-utils.fn
//# kind: fn
function rbToRe(s, flags) {
  if (s === undefined || s === '') return /^/;
  const m = /^\/(.+)\/([gimsu]*)$/.exec(s);
  if (m) {
    try { return new RegExp(m[1], flags !== undefined ? flags : m[2]); } catch (e) { return /^\b$/; }
  }
  return new RegExp(s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), flags || '');
}
function rbParseProps(s) {
  const out = [];
  for (const cond of String(s || '').split(/\s+/)) {
    if (!cond) continue;
    let k = 'url', v = cond;
    const i = cond.indexOf(':');
    if (i > 0 && /^[a-zA-Z]+$/.test(cond.slice(0, i))) { k = cond.slice(0, i); v = cond.slice(i + 1); }
    out.push({ k, re: rbToRe(v) });
  }
  return out;
}
function rbMatchProps(needles, details) {
  return needles.every(n => {
    const v = details[n.k];
    return v !== undefined && n.re.test(String(v));
  });
}
function rbFetchDetails(args) {
  const [res, opts] = args;
  const d = res instanceof Request ? { url: res.url, method: res.method } : { url: String(res) };
  if (opts instanceof Object) for (const k of Object.keys(opts)) d[k] = opts[k];
  return d;
}
function rbExtraArgs(extra) {
  const o = {};
  for (let i = 0; i + 1 < extra.length; i += 2) o[extra[i]] = extra[i + 1];
  return o;
}
function rbPruneObject(obj, prune, needles) {
  rbPruneObject.count = 0;
  if (obj === null || typeof obj !== 'object' || prune.length === 0) return obj;
  const has = (o, parts) => {
    let cur = o;
    for (let i = 0; i < parts.length; i++) {
      const p = parts[i];
      if (cur === null || typeof cur !== 'object') return false;
      if (p === '[]' || p === '*') {
        const rest = parts.slice(i + 1);
        return Object.keys(cur).some(k => rest.length ? has(cur[k], rest) : true);
      }
      if (!(p in cur)) return false;
      cur = cur[p];
    }
    return true;
  };
  const del = (o, path) => {
    const parts = path.split('.');
    const last = parts.pop();
    let targets = [o];
    for (const p of parts) {
      const next = [];
      for (const t of targets) {
        if (t === null || typeof t !== 'object') continue;
        if (p === '[]' || p === '*') next.push(...Object.values(t));
        else if (p in t) next.push(t[p]);
      }
      targets = next;
    }
    for (const t of targets) {
      if (t === null || typeof t !== 'object') continue;
      if (last === '[]' || last === '*') {
        for (const k of Object.keys(t)) { delete t[k]; rbPruneObject.count++; }
      } else if (last in t) {
        delete t[last]; rbPruneObject.count++;
      }
    }
  };
  try {
    if (needles.length && !needles.every(p => has(obj, p.split('.')))) return obj;
    for (const p of prune) del(obj, p);
  } catch (e) { }
  return obj;
}
function rbMagic() {
  return String.fromCharCode(Date.now() % 26 + 97) + Math.floor(Math.random() * 982451653 + 982451653).toString(36);
}
function rbSilenceErrors(magic) {
  const oe = window.onerror;
  window.onerror = function (msg, ...args) {
    if (typeof msg === 'string' && msg.includes(magic)) return true;
    if (oe instanceof Function) return oe.call(this, msg, ...args);
  }.bind();
}
function rbOnReady(fn) {
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', fn, { once: true });
  else fn();
}
// Значение аргумента скриптлета: 'true', 'null', 'noopFunc', '{}', числа, json:..., иначе строка.
function rbParseValue(raw) {
  switch (raw) {
    case 'undefined': return undefined;
    case 'false': return false;
    case 'true': return true;
    case 'null': return null;
    case "''": case '""': case 'emptyStr': return '';
    case '{}': case 'emptyObj': return {};
    case '[]': case 'emptyArr': return [];
    case 'noopFunc': return function () { };
    case 'trueFunc': return function () { return true; };
    case 'falseFunc': return function () { return false; };
  }
  if (/^-?\d+(\.\d+)?$/.test(raw)) return parseFloat(raw);
  if (raw.startsWith('json:')) { try { return JSON.parse(raw.slice(5)); } catch (e) { return undefined; } }
  return raw;
}
// Владелец и имя свойства по цепочке 'a.b.c' → [window.a.b, 'c'].
function rbResolveChain(chain) {
  const parts = chain.split('.');
  const prop = parts.pop();
  let owner = window;
  for (const p of parts) {
    owner = owner == null ? undefined : owner[p];
    if (owner == null) return [null, prop];
  }
  return [owner, prop];
}
// Текст для <script> на сайтах с Trusted Types (YouTube и др.).
function rbTrustedScript(text) {
  try {
    if (window.trustedTypes && !rbTrustedScript.policy) {
      rbTrustedScript.policy = trustedTypes.createPolicy('rb-scriptlets', { createScript: s => s, createHTML: s => s });
    }
  } catch (e) { rbTrustedScript.policy = null; }
  return rbTrustedScript.policy ? rbTrustedScript.policy.createScript(text) : text;
}
function rbTrustedHTML(html) {
  rbTrustedScript('');
  return rbTrustedScript.policy ? rbTrustedScript.policy.createHTML(html) : html;
}
function rbFakeResponse(text, res) {
  const r = new Response(text, { status: res ? res.status : 200, statusText: res ? res.statusText : 'OK', headers: res ? res.headers : undefined });
  if (res) {
    try {
      Object.defineProperties(r, {
        url: { value: res.url }, type: { value: res.type }, redirected: { value: res.redirected },
      });
    } catch (e) { }
  }
  return r;
}

//# name: set-constant.js
//# aliases: set.js, trusted-set-constant.js, trusted-set.js
//# deps: rb-utils.fn
function rbSetConstant(chain = '', cValue = '') {
  if (chain === '') return;
  const NONE = {};
  const value = (() => {
    switch (cValue) {
      case 'undefined': return undefined;
      case 'false': return false;
      case 'true': return true;
      case 'null': return null;
      case "''": case 'emptyStr': return '';
      case 'noopFunc': return function () { };
      case 'trueFunc': return function () { return true; };
      case 'falseFunc': return function () { return false; };
      case 'noopCallbackFunc': return function () { return function () { }; };
      case '[]': case 'emptyArr': return [];
      case '{}': case 'emptyObj': return {};
      case 'yes': case 'no': case 'on': case 'off': return cValue;
    }
    if (/^-?\d+(\.\d+)?$/.test(cValue)) {
      const n = parseFloat(cValue);
      if (Math.abs(n) <= 0x7FFF) return n;
    }
    if (/^\{.*\}$|^\[.*\]$|^".*"$/.test(cValue)) {
      try { return JSON.parse(cValue); } catch (e) { }
    }
    return NONE;
  })();
  if (value === NONE) return;
  const trap = (owner, path) => {
    const pos = path.indexOf('.');
    if (pos === -1) {
      try {
        const desc = Object.getOwnPropertyDescriptor(owner, path);
        if (desc && desc.configurable === false) { owner[path] = value; return; }
        Object.defineProperty(owner, path, { configurable: false, enumerable: true, get: () => value, set: () => { } });
      } catch (e) { }
      return;
    }
    const prop = path.slice(0, pos);
    const rest = path.slice(pos + 1);
    let cur = owner[prop];
    if (cur instanceof Object) { trap(cur, rest); return; }
    try {
      Object.defineProperty(owner, prop, {
        configurable: true, enumerable: true,
        get: () => cur,
        set: (a) => { cur = a; if (a instanceof Object) trap(a, rest); },
      });
    } catch (e) { }
  };
  trap(window, chain);
}

//# name: abort-on-property-read.js
//# aliases: aopr.js
//# deps: rb-utils.fn
function rbAbortOnPropertyRead(chain = '') {
  if (chain === '') return;
  const magic = rbMagic();
  const abort = () => { throw new ReferenceError(magic); };
  const make = (owner, path) => {
    const pos = path.indexOf('.');
    if (pos === -1) {
      const desc = Object.getOwnPropertyDescriptor(owner, path);
      if (!desc || desc.get !== abort) {
        try { Object.defineProperty(owner, path, { get: abort, set: () => { } }); } catch (e) { }
      }
      return;
    }
    const prop = path.slice(0, pos);
    const rest = path.slice(pos + 1);
    let v = owner[prop];
    if (v) { make(v, rest); return; }
    const desc = Object.getOwnPropertyDescriptor(owner, prop);
    if (desc && desc.set !== undefined) return;
    try {
      Object.defineProperty(owner, prop, {
        get: () => v,
        set: (a) => { v = a; if (a instanceof Object) make(a, rest); },
      });
    } catch (e) { }
  };
  make(window, chain);
  rbSilenceErrors(magic);
}

//# name: abort-on-property-write.js
//# aliases: aopw.js
//# deps: rb-utils.fn
function rbAbortOnPropertyWrite(prop = '') {
  if (prop === '' || prop.includes('.')) return;
  const magic = rbMagic();
  delete window[prop];
  try {
    Object.defineProperty(window, prop, { set: () => { throw new ReferenceError(magic); } });
  } catch (e) { }
  rbSilenceErrors(magic);
}

//# name: abort-current-script.js
//# aliases: acs.js, abort-current-inline-script.js, acis.js
//# deps: rb-utils.fn
function rbAbortCurrentScript(target = '', needle = '') {
  if (target === '') return;
  const reNeedle = rbToRe(needle);
  const parts = target.split('.');
  let owner = window;
  while (parts.length > 1) {
    const p = parts.shift();
    owner = owner[p];
    if (owner === null || (typeof owner !== 'object' && typeof owner !== 'function')) return;
  }
  const prop = parts[0];
  let value = owner[prop];
  const desc = Object.getOwnPropertyDescriptor(owner, prop);
  if (desc && desc.get !== undefined) return;
  const magic = rbMagic();
  const thisScript = document.currentScript;
  const validate = () => {
    const e = document.currentScript;
    if (!(e instanceof HTMLScriptElement) || e === thisScript) return;
    if (needle !== '') {
      const text = e.src ? e.src + '\n' + e.textContent : e.textContent;
      if (!reNeedle.test(text)) return;
    }
    throw new ReferenceError(magic);
  };
  try {
    Object.defineProperty(owner, prop, {
      get() { validate(); return value; },
      set(a) { validate(); value = a; },
    });
  } catch (e) { }
  rbSilenceErrors(magic);
}

//# name: abort-on-stack-trace.js
//# aliases: aost.js
//# deps: rb-utils.fn
function rbAbortOnStackTrace(chain = '', needle = '') {
  if (chain === '') return;
  const reNeedle = rbToRe(needle);
  const magic = rbMagic();
  const check = () => {
    const stack = new Error().stack || '';
    if (needle === '' || reNeedle.test(stack)) throw new ReferenceError(magic);
  };
  const make = (owner, path) => {
    const pos = path.indexOf('.');
    if (pos === -1) {
      let v = owner[path];
      try {
        Object.defineProperty(owner, path, {
          get() { check(); return v; },
          set(a) { check(); v = a; },
        });
      } catch (e) { }
      return;
    }
    const prop = path.slice(0, pos);
    const rest = path.slice(pos + 1);
    let v = owner[prop];
    if (v instanceof Object) { make(v, rest); return; }
    try {
      Object.defineProperty(owner, prop, {
        get: () => v,
        set: (a) => { v = a; if (a instanceof Object) make(a, rest); },
      });
    } catch (e) { }
  };
  make(window, chain);
  rbSilenceErrors(magic);
}

//# name: no-setTimeout-if.js
//# aliases: nostif.js, prevent-setTimeout.js, setTimeout-defuser.js
//# deps: rb-utils.fn, rb-timers.fn
function rbNoSetTimeoutIf(needle = '', delay = '') {
  rbDefuseTimer('setTimeout', needle, delay);
}

//# name: no-setInterval-if.js
//# aliases: nosiif.js, prevent-setInterval.js, setInterval-defuser.js
//# deps: rb-utils.fn, rb-timers.fn
function rbNoSetIntervalIf(needle = '', delay = '') {
  rbDefuseTimer('setInterval', needle, delay);
}

//# name: rb-timers.fn
//# kind: fn
function rbDefuseTimer(fnName, needle, delay) {
  const notN = needle.startsWith('!');
  if (notN) needle = needle.slice(1);
  const notD = delay.startsWith('!');
  if (notD) delay = delay.slice(1);
  const d = delay !== '' ? parseInt(delay, 10) : -1;
  if (needle === '' && d === -1) return;
  const re = rbToRe(needle);
  window[fnName] = new Proxy(window[fnName], {
    apply(target, thisArg, args) {
      const a = String(args[0]);
      const b = Number(args[1]);
      const okN = needle === '' || re.test(a) !== notN;
      const okD = d === -1 || (b === d) !== notD;
      if (okN && okD) args[0] = function () { };
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: adjust-setTimeout.js
//# aliases: nano-setTimeout-booster.js, nano-stb.js
//# deps: rb-utils.fn
function rbAdjustSetTimeout(needle = '', delay = '', boost = '') {
  const re = rbToRe(needle === '*' ? '' : needle);
  const d = delay === '*' ? -1 : (delay === '' ? 1000 : parseInt(delay, 10));
  let b = parseFloat(boost);
  if (isNaN(b) || !isFinite(b)) b = 0.05;
  b = Math.min(Math.max(b, 0.001), 50);
  window.setTimeout = new Proxy(window.setTimeout, {
    apply(target, thisArg, args) {
      const [a, t] = args;
      if ((d === -1 || Number(t) === d) && re.test(String(a))) args[1] = Number(t) * b;
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: adjust-setInterval.js
//# aliases: nano-setInterval-booster.js, nano-sib.js
//# deps: rb-utils.fn
function rbAdjustSetInterval(needle = '', delay = '', boost = '') {
  const re = rbToRe(needle === '*' ? '' : needle);
  const d = delay === '*' ? -1 : (delay === '' ? 1000 : parseInt(delay, 10));
  let b = parseFloat(boost);
  if (isNaN(b) || !isFinite(b)) b = 0.05;
  b = Math.min(Math.max(b, 0.001), 50);
  window.setInterval = new Proxy(window.setInterval, {
    apply(target, thisArg, args) {
      const [a, t] = args;
      if ((d === -1 || Number(t) === d) && re.test(String(a))) args[1] = Number(t) * b;
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: no-fetch-if.js
//# aliases: prevent-fetch.js
//# deps: rb-utils.fn
function rbNoFetchIf(props = '', body = '') {
  const needles = rbParseProps(props);
  if (needles.length === 0) return;
  window.fetch = new Proxy(window.fetch, {
    apply(target, thisArg, args) {
      let details;
      try { details = rbFetchDetails(args); } catch (e) { return Reflect.apply(target, thisArg, args); }
      if (!rbMatchProps(needles, details)) return Reflect.apply(target, thisArg, args);
      const text = body === 'emptyObj' ? '{}' : body === 'emptyArr' ? '[]' : '';
      const r = rbFakeResponse(text);
      try { Object.defineProperty(r, 'url', { value: details.url }); } catch (e) { }
      return Promise.resolve(r);
    },
  });
}

//# name: no-xhr-if.js
//# aliases: prevent-xhr.js
//# deps: rb-utils.fn
function rbNoXhrIf(props = '', body = '') {
  const needles = rbParseProps(props);
  if (needles.length === 0) return;
  const XHR = window.XMLHttpRequest;
  const blocked = new WeakSet();
  window.XMLHttpRequest = class extends XHR {
    open(method, url, ...rest) {
      if (rbMatchProps(needles, { url: String(url), method: String(method) })) blocked.add(this);
      else blocked.delete(this);
      return super.open(method, url, ...rest);
    }
    send(...args) {
      if (!blocked.has(this)) return super.send(...args);
      const text = body === 'emptyObj' ? '{}' : body === 'emptyArr' ? '[]' : '';
      try {
        Object.defineProperties(this, {
          readyState: { value: 4 }, status: { value: 200 }, statusText: { value: 'OK' },
          response: { value: this.responseType === 'json' ? JSON.parse(text || 'null') : text },
          responseText: { value: text },
        });
      } catch (e) { }
      setTimeout(() => {
        for (const t of ['readystatechange', 'load', 'loadend']) this.dispatchEvent(new Event(t));
      }, 1);
    }
  };
}

//# name: json-prune.js
//# deps: rb-utils.fn
function rbJsonPrune(prunePaths = '', needlePaths = '') {
  const prune = prunePaths.split(/ +/).filter(Boolean);
  const needles = needlePaths.split(/ +/).filter(Boolean);
  if (prune.length === 0) return;
  JSON.parse = new Proxy(JSON.parse, {
    apply(target, thisArg, args) {
      return rbPruneObject(Reflect.apply(target, thisArg, args), prune, needles);
    },
  });
  Response.prototype.json = new Proxy(Response.prototype.json, {
    apply(target, thisArg, args) {
      return Reflect.apply(target, thisArg, args).then(o => rbPruneObject(o, prune, needles));
    },
  });
}

//# name: json-prune-fetch-response.js
//# deps: rb-utils.fn
function rbJsonPruneFetchResponse(prunePaths = '', needlePaths = '', ...extra) {
  const prune = prunePaths.split(/ +/).filter(Boolean);
  const needles = needlePaths.split(/ +/).filter(Boolean);
  if (prune.length === 0) return;
  const props = rbParseProps(rbExtraArgs(extra).propsToMatch);
  window.fetch = new Proxy(window.fetch, {
    apply(target, thisArg, args) {
      const p = Reflect.apply(target, thisArg, args);
      let details;
      try { details = rbFetchDetails(args); } catch (e) { return p; }
      if (props.length && !rbMatchProps(props, details)) return p;
      return p.then(res => res.clone().json().then(obj => {
        rbPruneObject(obj, prune, needles);
        if (rbPruneObject.count === 0) return res;
        return rbFakeResponse(JSON.stringify(obj), res);
      }).catch(() => res));
    },
  });
}

//# name: json-prune-xhr-response.js
//# deps: rb-utils.fn, rb-xhr.fn
function rbJsonPruneXhrResponse(prunePaths = '', needlePaths = '', ...extra) {
  const prune = prunePaths.split(/ +/).filter(Boolean);
  const needles = needlePaths.split(/ +/).filter(Boolean);
  if (prune.length === 0) return;
  const props = rbParseProps(rbExtraArgs(extra).propsToMatch);
  rbPatchXhrResponse(props, (v, isText) => {
    let obj = v;
    if (isText) { try { obj = JSON.parse(v); } catch (e) { return v; } }
    rbPruneObject(obj, prune, needles);
    if (rbPruneObject.count === 0) return v;
    return isText ? JSON.stringify(obj) : obj;
  });
}

//# name: rb-xhr.fn
//# kind: fn
function rbPatchXhrResponse(props, transform) {
  // Несколько скриптлетов могут оборачивать XHR друг поверх друга, поэтому
  // состояние хранится в WeakMap этого вызова, а не в полях объекта.
  const XHR = window.XMLHttpRequest;
  const findDesc = (name) => {
    for (let p = XHR.prototype; p; p = Object.getPrototypeOf(p)) {
      const d = Object.getOwnPropertyDescriptor(p, name);
      if (d && d.get) return d;
    }
  };
  const respDesc = findDesc('response');
  const textDesc = findDesc('responseText');
  if (!respDesc || !textDesc) return;
  const state = new WeakMap();
  const read = (xhr, desc) => {
    const v = desc.get.call(xhr);
    const st = state.get(xhr);
    if (!st || !st.match || xhr.readyState !== 4) return v;
    if (st.src === v) return st.out;
    const isText = typeof v === 'string';
    if (!isText && (v === null || typeof v !== 'object' || v instanceof ArrayBuffer || v instanceof Blob)) return v;
    st.src = v;
    try { st.out = transform(v, isText); } catch (e) { st.out = v; }
    return st.out;
  };
  window.XMLHttpRequest = class extends XHR {
    open(method, url, ...rest) {
      state.set(this, { match: !props.length || rbMatchProps(props, { url: String(url), method: String(method) }) });
      return super.open(method, url, ...rest);
    }
    get response() { return read(this, respDesc); }
    get responseText() { return read(this, textDesc); }
  };
}

//# name: trusted-replace-fetch-response.js
//# aliases: trusted-rpfr.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedReplaceFetchResponse(pattern = '', replacement = '', propsToMatch = '') {
  if (pattern === '') return;
  const re = pattern === '*' ? /^[\s\S]*$/ : rbToRe(pattern, pattern.startsWith('/') ? undefined : 'gms');
  const props = rbParseProps(propsToMatch);
  window.fetch = new Proxy(window.fetch, {
    apply(target, thisArg, args) {
      const p = Reflect.apply(target, thisArg, args);
      let details;
      try { details = rbFetchDetails(args); } catch (e) { return p; }
      if (props.length && !rbMatchProps(props, details)) return p;
      return p.then(res => res.clone().text().then(text => {
        const out = text.replace(re, replacement);
        return out === text ? res : rbFakeResponse(out, res);
      }).catch(() => res));
    },
  });
}

//# name: trusted-replace-xhr-response.js
//# aliases: trusted-rpxr.js
//# deps: rb-utils.fn, rb-xhr.fn
//# trusted
function rbTrustedReplaceXhrResponse(pattern = '', replacement = '', propsToMatch = '') {
  if (pattern === '') return;
  const re = pattern === '*' ? /^[\s\S]*$/ : rbToRe(pattern, pattern.startsWith('/') ? undefined : 'gms');
  rbPatchXhrResponse(rbParseProps(propsToMatch), (v, isText) => isText ? v.replace(re, replacement) : v);
}

//# name: remove-attr.js
//# aliases: ra.js
//# deps: rb-utils.fn
function rbRemoveAttr(rawToken = '', rawSelector = '', behavior = '') {
  if (rawToken === '') return;
  const tokens = rawToken.split(/\s*\|\s*/).filter(Boolean);
  const selector = tokens.map(a => `${rawSelector}[${CSS.escape(a)}]`).join(',');
  const run = () => {
    try { for (const n of document.querySelectorAll(selector)) for (const a of tokens) n.removeAttribute(a); } catch (e) { }
  };
  let timer;
  rbOnReady(() => {
    run();
    if (/\bcomplete\b/.test(behavior)) return;
    new MutationObserver(() => {
      if (timer !== undefined) return;
      timer = setTimeout(() => { timer = undefined; run(); }, 50);
    }).observe(document.documentElement, { attributes: true, attributeFilter: tokens, childList: true, subtree: true });
  });
}

//# name: remove-class.js
//# aliases: rc.js
//# deps: rb-utils.fn
function rbRemoveClass(rawToken = '', rawSelector = '', behavior = '') {
  if (rawToken === '') return;
  const tokens = rawToken.split(/\s*\|\s*/).filter(Boolean);
  const selector = tokens.map(c => `${rawSelector}.${CSS.escape(c)}`).join(',');
  const run = () => {
    try { for (const n of document.querySelectorAll(selector)) n.classList.remove(...tokens); } catch (e) { }
  };
  let timer;
  rbOnReady(() => {
    run();
    if (/\bcomplete\b/.test(behavior)) return;
    new MutationObserver(() => {
      if (timer !== undefined) return;
      timer = setTimeout(() => { timer = undefined; run(); }, 50);
    }).observe(document.documentElement, { attributes: true, attributeFilter: ['class'], childList: true, subtree: true });
  });
}

//# name: remove-node-text.js
//# aliases: rmnt.js
//# deps: rb-utils.fn
function rbRemoveNodeText(nodeName = '', pattern = '') {
  if (nodeName === '' || pattern === '') return;
  const reName = rbToRe(nodeName === '*' ? '' : nodeName.toUpperCase().startsWith('/') ? nodeName : '^' + nodeName.toUpperCase() + '$');
  const re = rbToRe(pattern);
  const check = (node) => {
    if (!reName.test(node.nodeName.toUpperCase())) return;
    if (re.test(node.textContent)) node.textContent = '';
  };
  new MutationObserver(muts => {
    for (const m of muts) for (const n of m.addedNodes) { check(n); }
  }).observe(document, { childList: true, subtree: true });
}

//# name: addEventListener-defuser.js
//# aliases: aeld.js, prevent-addEventListener.js
//# deps: rb-utils.fn
function rbAeld(type = '', pattern = '') {
  if (type === '' && pattern === '') return;
  const reT = rbToRe(type);
  const reP = rbToRe(pattern);
  EventTarget.prototype.addEventListener = new Proxy(EventTarget.prototype.addEventListener, {
    apply(target, thisArg, args) {
      let defuse = false;
      try {
        const h = args[1] instanceof Function ? String(args[1]) : String(args[1] && args[1].handleEvent);
        defuse = (type === '' || reT.test(String(args[0]))) && (pattern === '' || reP.test(h));
      } catch (e) { }
      if (defuse) return;
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: window.open-defuser.js
//# aliases: nowoif.js, no-window-open-if.js, prevent-window-open.js
//# deps: rb-utils.fn
function rbNoWindowOpenIf(pattern = '') {
  const not = pattern.startsWith('!');
  if (not) pattern = pattern.slice(1);
  const re = rbToRe(pattern);
  const fake = new Proxy(function () { }, {
    get: (t, k) => k === 'closed' ? false : (k === 'document' ? document.implementation.createHTMLDocument('') : fake),
    apply: () => fake,
    set: () => true,
  });
  window.open = new Proxy(window.open, {
    apply(target, thisArg, args) {
      const url = String(args[0] || '');
      if (pattern === '' || re.test(url) !== not) return fake;
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: noeval-if.js
//# aliases: prevent-eval-if.js
//# deps: rb-utils.fn
function rbNoEvalIf(needle = '') {
  const re = rbToRe(needle);
  window.eval = new Proxy(window.eval, {
    apply(target, thisArg, args) {
      if (re.test(String(args[0]))) return;
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: set-cookie.js
//# deps: rb-utils.fn
function rbSetCookie(name = '', value = '', path = '') {
  if (name === '') return;
  const ok = /^(true|false|yes|no|y|n|ok|on|off|accept|accepted|reject|rejected|allow|deny|necessary|required|hide|hidden|essential|nonessential|checked|unchecked|forbidden|forever|\d{1,5}|)$/i;
  if (!ok.test(value)) return;
  const p = path === '' || path === 'none' ? '/' : path;
  document.cookie = `${encodeURIComponent(name)}=${encodeURIComponent(value)}; path=${p}; max-age=31536000; SameSite=Lax`;
}

//# name: set-local-storage-item.js
//# aliases: set-session-storage-item.js
//# deps: rb-utils.fn
function rbSetLocalStorageItem(key = '', value = '') {
  if (key === '') return;
  const map = { undefined: undefined, false: 'false', true: 'true', null: 'null', "''": '', emptyStr: '', emptyArr: '[]', emptyObj: '{}', yes: 'yes', no: 'no', on: 'on', off: 'off' };
  let v;
  if (value in map) v = map[value];
  else if (/^\d{1,8}$/.test(value)) v = value;
  else if (value !== '$remove$') return;
  try {
    if (value === '$remove$') localStorage.removeItem(key);
    else localStorage.setItem(key, v === undefined ? 'undefined' : v);
  } catch (e) { }
}

//# name: replace-node-text.js
//# aliases: rpnt.js, trusted-replace-node-text.js, trusted-rpnt.js
//# deps: rb-utils.fn
//# trusted
function rbReplaceNodeText(nodeName = '', pattern = '', replacement = '', ...extra) {
  if (nodeName === '' || pattern === '') return;
  const ex = rbExtraArgs(extra);
  const reNode = nodeName.startsWith('/') ? rbToRe(nodeName) : new RegExp('^' + nodeName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '$', 'i');
  const rePattern = rbToRe(pattern, pattern.startsWith('/') ? undefined : 'gms');
  const reCond = ex.condition ? rbToRe(ex.condition) : null;
  const maxCount = parseInt(ex.sedCount || '0', 10) || 0;
  let count = 0;
  const handle = (node) => {
    if (!reNode.test(node.nodeName)) return;
    const before = node.textContent;
    if (!before) return;
    if (reCond) { reCond.lastIndex = 0; if (!reCond.test(before)) return; }
    rePattern.lastIndex = 0;
    const after = before.replace(rePattern, replacement);
    if (after === before) return;
    try { node.textContent = node.nodeName === 'SCRIPT' ? rbTrustedScript(after) : after; } catch (e) { return; }
    count++;
    if (maxCount && count >= maxCount) observer.disconnect();
  };
  const observer = new MutationObserver(muts => {
    for (const m of muts) for (const n of m.addedNodes) {
      handle(n);
      if (n.nodeType === 1 && n.nodeName !== 'SCRIPT') for (const c of n.childNodes) if (c.nodeType === 3) handle(c);
    }
  });
  observer.observe(document, { childList: true, subtree: true });
}

//# name: trusted-replace-argument.js
//# aliases: trusted-ra.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedReplaceArgument(propChain = '', argposRaw = '', argraw = '', ...extra) {
  if (propChain === '') return;
  const ex = rbExtraArgs(extra);
  const reCond = ex.condition ? rbToRe(ex.condition) : null;
  let replacer;
  const m = /^repl:\/(.+)\/(.*)\/([gimsu]*)$/.exec(argraw);
  if (m) {
    let re;
    try { re = new RegExp(m[1], m[3]); } catch (e) { return; }
    replacer = (v) => String(v).replace(re, m[2]);
  } else {
    const value = rbParseValue(argraw);
    replacer = () => value;
  }
  const [owner, prop] = rbResolveChain(propChain);
  if (!owner || typeof owner[prop] !== 'function') return;
  const matches = (v) => { if (!reCond) return true; reCond.lastIndex = 0; return reCond.test(String(v)); };
  owner[prop] = new Proxy(owner[prop], {
    apply(target, thisArg, args) {
      if (argposRaw === 'this') {
        if (matches(thisArg)) thisArg = replacer(thisArg);
      } else {
        let i = parseInt(argposRaw, 10);
        if (i < 0) i += args.length;
        if (i >= 0 && i <= args.length && matches(args[i])) args[i] = replacer(args[i]);
      }
      return Reflect.apply(target, thisArg, args);
    },
  });
}

//# name: trusted-replace-outbound-text.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedReplaceOutboundText(propChain = '', rawPattern = '', rawReplacement = '', ...extra) {
  if (propChain === '') return;
  const ex = rbExtraArgs(extra);
  const reCond = ex.condition ? rbToRe(ex.condition) : null;
  const re = rawPattern === '' ? null : rbToRe(rawPattern, rawPattern.startsWith('/') ? undefined : 'gms');
  const [owner, prop] = rbResolveChain(propChain);
  if (!owner || typeof owner[prop] !== 'function') return;
  owner[prop] = new Proxy(owner[prop], {
    apply(target, thisArg, args) {
      const out = Reflect.apply(target, thisArg, args);
      if (typeof out !== 'string') return out;
      if (reCond) { reCond.lastIndex = 0; if (!reCond.test(out)) return out; }
      if (!re) return rawReplacement;
      re.lastIndex = 0;
      return out.replace(re, rawReplacement);
    },
  });
}

//# name: href-sanitizer.js
//# deps: rb-utils.fn
function rbHrefSanitizer(selector = '', source = 'text') {
  if (selector === '') return;
  const valid = (u) => { try { const x = new URL(u, location.href); return /^https?:$/.test(x.protocol) ? x.href : ''; } catch (e) { return ''; } };
  const extract = (a) => {
    if (source === 'text') return valid(a.textContent.trim());
    if (source.startsWith('[') && source.endsWith(']')) return valid(a.getAttribute(source.slice(1, -1)) || '');
    if (source.startsWith('?')) { try { return valid(new URL(a.href).searchParams.get(source.slice(1)) || ''); } catch (e) { return ''; } }
    return '';
  };
  const run = () => {
    let els = [];
    try { els = document.querySelectorAll(selector); } catch (e) { return; }
    for (const a of els) {
      if (a.localName !== 'a' || a.__rbSanitized) continue;
      const href = extract(a);
      if (href && href !== a.href) { a.setAttribute('href', href); a.__rbSanitized = true; }
    }
  };
  let timer;
  rbOnReady(() => {
    run();
    new MutationObserver(() => { if (!timer) timer = setTimeout(() => { timer = undefined; run(); }, 100); })
      .observe(document.documentElement, { childList: true, subtree: true });
  });
}

//# name: remove-cookie.js
//# aliases: cookie-remover.js
//# deps: rb-utils.fn
function rbRemoveCookie(needle = '') {
  const re = rbToRe(needle);
  const kill = () => {
    for (const part of document.cookie.split(';')) {
      const name = part.split('=')[0].trim();
      if (!name || (needle !== '' && !re.test(name))) continue;
      const host = location.hostname;
      const domains = ['', host, '.' + host, '.' + host.split('.').slice(-2).join('.')];
      for (const d of domains) {
        for (const path of ['/', location.pathname]) {
          document.cookie = `${encodeURIComponent(name)}=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=${path}` + (d ? `; domain=${d}` : '');
        }
      }
    }
  };
  kill();
  window.addEventListener('beforeunload', kill);
  document.addEventListener('visibilitychange', kill);
}

//# name: trusted-set-cookie.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedSetCookie(name = '', value = '', offsetExpiresSec = '', path = '') {
  if (name === '') return;
  let v = value === '$now$' ? Date.now() : value === '$currentDate$' ? new Date().toUTCString() : value;
  let cookie = `${encodeURIComponent(name)}=${encodeURIComponent(v)}; path=${path === '' || path === 'none' ? '/' : path}`;
  const off = offsetExpiresSec === '1day' ? 86400 : offsetExpiresSec === '1year' ? 31536000 : parseInt(offsetExpiresSec, 10);
  if (off > 0) cookie += `; expires=${new Date(Date.now() + off * 1000).toUTCString()}`;
  document.cookie = cookie;
}

//# name: trusted-set-local-storage-item.js
//# aliases: trusted-set-session-storage-item.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedSetLocalStorageItem(key = '', value = '') {
  if (key === '') return;
  try {
    if (value === '$remove$') localStorage.removeItem(key);
    else localStorage.setItem(key, value === '$now$' ? String(Date.now()) : value === '$currentDate$' ? new Date().toUTCString() : value);
  } catch (e) { }
}

//# name: nowebrtc.js
function rbNoWebRTC() {
  const rtc = window.RTCPeerConnection ? 'RTCPeerConnection' : (window.webkitRTCPeerConnection ? 'webkitRTCPeerConnection' : '');
  if (!rtc) return;
  const noop = function () { };
  const Fake = function () { };
  Fake.prototype = {
    close: noop, createDataChannel: noop, createOffer: () => Promise.reject(new Error('blocked')),
    setRemoteDescription: noop, addEventListener: noop, removeEventListener: noop, toString: () => '[object RTCPeerConnection]',
  };
  window[rtc] = Fake;
}

//# name: noeval.js
//# aliases: noeval-silent.js, silent-noeval.js
function rbNoEval() {
  window.eval = new Proxy(window.eval, { apply() { return undefined; } });
}

//# name: nobab.js
//# aliases: bab-defuser.js
function rbNoBab() {
  const sigs = [['blockadblock'], ['babasbm'], [/getItem\('babn'\)/],
    ['getElementById', 'String.fromCharCode', 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789', 'charAt', 'DOMContentLoaded', 'AdBlock', 'addEventListener', 'doScroll', 'fromCharCode', '<<2|r>>4', 'sessionStorage', 'clientWidth', 'localStorage', 'Math', 'random']];
  const bad = (s) => sigs.some(sig => sig.every(p => p instanceof RegExp ? p.test(s) : s.includes(p)));
  window.eval = new Proxy(window.eval, { apply(t, th, a) { return typeof a[0] === 'string' && bad(a[0]) ? undefined : Reflect.apply(t, th, a); } });
  window.setTimeout = new Proxy(window.setTimeout, { apply(t, th, a) { if (bad(String(a[0]))) a[0] = function () { }; return Reflect.apply(t, th, a); } });
}

//# name: nofab.js
//# aliases: fuckadblock.js
function rbNoFab() {
  const noop = function () { };
  const Fab = function () { };
  Fab.prototype.check = noop;
  Fab.prototype.clearEvent = noop;
  Fab.prototype.emitEvent = noop;
  Fab.prototype.on = function (detected, cb) { if (!detected && typeof cb === 'function') cb(); return this; };
  Fab.prototype.onDetected = function () { return this; };
  Fab.prototype.onNotDetected = function (cb) { if (typeof cb === 'function') cb(); return this; };
  Fab.prototype.setOption = noop;
  Fab.prototype.options = { set: noop, get: noop };
  const fab = new Fab();
  for (const [name, val] of [['FuckAdBlock', Fab], ['BlockAdBlock', Fab], ['SniffAdBlock', Fab], ['fuckAdBlock', fab], ['blockAdBlock', fab], ['sniffAdBlock', fab]]) {
    try { Object.defineProperty(window, name, { get: () => val, set: () => { }, configurable: false }); } catch (e) { }
  }
}

//# name: no-requestAnimationFrame-if.js
//# aliases: norafif.js, prevent-requestAnimationFrame.js
//# deps: rb-utils.fn
function rbNoRafIf(needle = '') {
  const not = needle.startsWith('!');
  if (not) needle = needle.slice(1);
  const re = rbToRe(needle);
  window.requestAnimationFrame = new Proxy(window.requestAnimationFrame, {
    apply(t, th, a) {
      if (needle === '' || re.test(String(a[0])) !== not) a[0] = function () { };
      return Reflect.apply(t, th, a);
    },
  });
}

//# name: popads-dummy.js
//# aliases: popads.net.js
function rbPopadsDummy() {
  try { delete window.PopAds; delete window.popns; } catch (e) { }
  for (const name of ['PopAds', 'popns']) {
    try { Object.defineProperty(window, name, { value: {}, writable: false, configurable: false }); } catch (e) { }
  }
}

//# name: refresh-defuser.js
//# aliases: refresh-blocker.js
function rbRefreshDefuser(arg = '') {
  rbOnReady(() => {
    const meta = document.querySelector('meta[http-equiv="refresh" i][content]');
    if (!meta) return;
    const s = arg === '' ? parseFloat(meta.getAttribute('content')) : parseFloat(arg);
    const ms = Math.max(0, ((isNaN(s) ? 0 : s) - 0.25) * 1000);
    setTimeout(() => window.stop(), ms);
  });
}

//# name: disable-newtab-links.js
function rbDisableNewtabLinks() {
  document.addEventListener('click', (ev) => {
    for (let t = ev.target; t; t = t.parentNode) {
      if (t.localName === 'a' && t.hasAttribute('target')) { ev.stopPropagation(); ev.preventDefault(); break; }
    }
  }, { capture: true });
}

//# name: set-attr.js
//# deps: rb-utils.fn, rb-attr.fn
function rbSetAttr(selector = '', attr = '', value = '') {
  // Без доверия — только безопасные значения (как в uBO).
  if (!/^(|true|false|\d+|\[[\w-]+\])$/.test(value)) return;
  rbSetAttrCore(selector, attr, value);
}

//# name: trusted-set-attr.js
//# deps: rb-utils.fn, rb-attr.fn
//# trusted
function rbTrustedSetAttr(selector = '', attr = '', value = '') {
  rbSetAttrCore(selector, attr, value);
}

//# name: rb-attr.fn
//# kind: fn
function rbSetAttrCore(selector, attr, value) {
  if (selector === '' || attr === '') return;
  const run = () => {
    let els = [];
    try { els = document.querySelectorAll(selector); } catch (e) { return; }
    for (const el of els) {
      const v = /^\[[\w-]+\]$/.test(value) ? el.getAttribute(value.slice(1, -1)) : value;
      if (v !== null && el.getAttribute(attr) !== v) el.setAttribute(attr, v);
    }
  };
  let timer;
  rbOnReady(() => {
    run();
    new MutationObserver(() => { if (!timer) timer = setTimeout(() => { timer = undefined; run(); }, 50); })
      .observe(document.documentElement, { childList: true, subtree: true, attributes: true, attributeFilter: [attr] });
  });
}

//# name: prevent-innerHTML.js
//# deps: rb-utils.fn
function rbPreventInnerHTML(selector = '', pattern = '') {
  const re = rbToRe(pattern);
  const desc = Object.getOwnPropertyDescriptor(Element.prototype, 'innerHTML');
  if (!desc || !desc.set) return;
  Object.defineProperty(Element.prototype, 'innerHTML', {
    ...desc,
    set(v) {
      let hit = pattern === '' || re.test(String(v));
      if (hit && selector !== '') { try { hit = this.matches(selector); } catch (e) { hit = false; } }
      if (!hit) desc.set.call(this, v);
    },
  });
}

//# name: trusted-suppress-native-method.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedSuppressNativeMethod(methodPath = '', signature = '', how = '') {
  if (methodPath === '') return;
  const [owner, prop] = rbResolveChain(methodPath);
  if (!owner || typeof owner[prop] !== 'function') return;
  const sig = signature === '' ? [] : signature.split('|').map(s => s === '' ? null : (s.startsWith('/') ? rbToRe(s) : s));
  const magic = rbMagic();
  owner[prop] = new Proxy(owner[prop], {
    apply(target, thisArg, args) {
      const hit = sig.every((s, i) => {
        if (s === null) return true;
        const a = args[i] instanceof Element ? args[i].outerHTML : (typeof args[i] === 'function' ? String(args[i]) : String(args[i]));
        return s instanceof RegExp ? s.test(a) : a === s;
      });
      if (!hit) return Reflect.apply(target, thisArg, args);
      if (how === 'abort') throw new ReferenceError(magic);
      return undefined;
    },
  });
  rbSilenceErrors(magic);
}

//# name: trusted-override-element-method.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedOverrideElementMethod(methodPath = '', selector = '', disposition = '') {
  if (methodPath === '' || selector === '') return;
  const [owner, prop] = rbResolveChain(methodPath);
  if (!owner || typeof owner[prop] !== 'function') return;
  const magic = rbMagic();
  owner[prop] = new Proxy(owner[prop], {
    apply(target, thisArg, args) {
      let hit = false;
      try { hit = thisArg instanceof Element && thisArg.matches(selector); } catch (e) { }
      if (!hit) return Reflect.apply(target, thisArg, args);
      if (disposition === 'throw') throw new ReferenceError(magic);
      return disposition === '' ? undefined : rbParseValue(disposition);
    },
  });
  rbSilenceErrors(magic);
}

//# name: trusted-prevent-fetch.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedPreventFetch(props = '', body = '') {
  const needles = rbParseProps(props);
  if (needles.length === 0) return;
  window.fetch = new Proxy(window.fetch, {
    apply(target, thisArg, args) {
      let details;
      try { details = rbFetchDetails(args); } catch (e) { return Reflect.apply(target, thisArg, args); }
      if (!rbMatchProps(needles, details)) return Reflect.apply(target, thisArg, args);
      const text = body === 'emptyObj' ? '{}' : body === 'emptyArr' ? '[]' : body === 'emptyStr' ? '' : body;
      return Promise.resolve(rbFakeResponse(text));
    },
  });
}

//# name: trusted-prevent-xhr.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedPreventXhr(props = '', body = '') {
  const needles = rbParseProps(props);
  if (needles.length === 0) return;
  const XHR = window.XMLHttpRequest;
  const blocked = new WeakSet();
  const text = body === 'emptyObj' ? '{}' : body === 'emptyArr' ? '[]' : body === 'emptyStr' ? '' : body;
  window.XMLHttpRequest = class extends XHR {
    open(method, url, ...rest) {
      if (rbMatchProps(needles, { url: String(url), method: String(method) })) blocked.add(this); else blocked.delete(this);
      return super.open(method, url, ...rest);
    }
    send(...args) {
      if (!blocked.has(this)) return super.send(...args);
      try {
        Object.defineProperties(this, {
          readyState: { value: 4 }, status: { value: 200 }, statusText: { value: 'OK' },
          response: { value: text }, responseText: { value: text },
        });
      } catch (e) { }
      setTimeout(() => { for (const t of ['readystatechange', 'load', 'loadend']) this.dispatchEvent(new Event(t)); }, 1);
    }
  };
}

//# name: trusted-click-element.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedClickElement(selectors = '', extraMatch = '', delay = '') {
  if (selectors === '') return;
  const list = selectors.split(/\s*,\s*/).filter(Boolean);
  const pause = Math.max(parseInt(delay, 10) || 0, 0);
  const deadline = Date.now() + 10000;
  const step = () => {
    if (list.length === 0 || Date.now() > deadline) return;
    let el = null;
    try { el = document.querySelector(list[0]); } catch (e) { list.shift(); }
    if (el) { list.shift(); try { el.click(); } catch (e) { } setTimeout(step, pause || 100); }
    else setTimeout(step, 200);
  };
  rbOnReady(() => setTimeout(step, pause));
}

//# name: trusted-create-html.js
//# deps: rb-utils.fn
//# trusted
function rbTrustedCreateHtml(parentSelector = '', htmlStr = '', duration = '') {
  if (parentSelector === '' || htmlStr === '') return;
  rbOnReady(() => {
    const parent = document.querySelector(parentSelector);
    if (!parent) return;
    const tpl = document.createElement('template');
    try { tpl.innerHTML = rbTrustedHTML(htmlStr); } catch (e) { return; }
    const nodes = [...tpl.content.childNodes];
    parent.append(...nodes);
    const ms = parseInt(duration, 10);
    if (ms > 0) setTimeout(() => nodes.forEach(n => n.remove()), ms);
  });
}

//# name: xml-prune.js
//# deps: rb-utils.fn, rb-xhr.fn
function rbXmlPrune(selector = '', selectorCheck = '', urlPattern = '') {
  if (selector === '') return;
  const reUrl = rbToRe(urlPattern);
  const select = (doc, sel) => {
    if (sel.startsWith('xpath(') && sel.endsWith(')')) {
      const out = [];
      try {
        const r = doc.evaluate(sel.slice(6, -1), doc, null, XPathResult.UNORDERED_NODE_SNAPSHOT_TYPE, null);
        for (let i = 0; i < r.snapshotLength; i++) out.push(r.snapshotItem(i));
      } catch (e) { }
      return out;
    }
    try { return [...doc.querySelectorAll(sel)]; } catch (e) { return []; }
  };
  const prune = (text) => {
    if (typeof text !== 'string' || !/^\s*</.test(text)) return text;
    const doc = new DOMParser().parseFromString(text, 'text/xml');
    if (doc.querySelector('parsererror')) return text;
    if (selectorCheck !== '' && select(doc, selectorCheck).length === 0) return text;
    const nodes = select(doc, selector);
    if (nodes.length === 0) return text;
    for (const n of nodes) {
      if (n.nodeType === 2 && n.ownerElement) n.ownerElement.removeAttribute(n.nodeName);
      else if (n.parentNode) n.parentNode.removeChild(n);
    }
    return new XMLSerializer().serializeToString(doc);
  };
  window.fetch = new Proxy(window.fetch, {
    apply(target, thisArg, args) {
      const p = Reflect.apply(target, thisArg, args);
      let url = '';
      try { url = rbFetchDetails(args).url; } catch (e) { return p; }
      if (urlPattern !== '' && !reUrl.test(url)) return p;
      return p.then(res => res.clone().text().then(t => { const o = prune(t); return o === t ? res : rbFakeResponse(o, res); }).catch(() => res));
    },
  });
  rbPatchXhrResponse(urlPattern === '' ? [] : [{ k: 'url', re: reUrl }], (v, isText) => isText ? prune(v) : v);
}
