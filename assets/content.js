// Внедряется в каждую страницу ДО её скриптов. Перед ним Rust подставляет
// `window.__rbCfg = {...}` с настройками. Работает только в главном фрейме.
(() => {
  if (window.top !== window || window.__rbInjected) return;
  window.__rbInjected = true;
  const cfg = window.__rbCfg || {};
  const send = (o) => { try { window.ipc.postMessage(JSON.stringify(o)); } catch (_) { } };
  // Свои страницы rb:// — только сообщаем иконку вкладки.
  if (location.origin === 'https://rb.localhost') {
    document.addEventListener('DOMContentLoaded', () => {
      const l = document.querySelector('link[rel~="icon"]');
      if (l) send({ cmd: 'favicon', href: l.href });
    });
    return;
  }

  // ---------- 1. Косметика: общие правила скрытия по классам/id ----------
  const seenC = new Set(), seenI = new Set();
  let first = true;
  function collect() {
    if (!cfg.adblock) return;
    const classes = [], ids = [];
    const els = document.querySelectorAll('[class],[id]');
    for (let i = 0; i < els.length && i < 6000; i++) {
      const el = els[i];
      if (el.id && !seenI.has(el.id)) { seenI.add(el.id); ids.push(el.id); }
      for (const c of el.classList) if (!seenC.has(c)) { seenC.add(c); classes.push(c); }
    }
    if (classes.length || ids.length || first) {
      first = false;
      send({ cmd: 'cosmetic', url: location.href, classes: classes.slice(0, 3000), ids: ids.slice(0, 2000) });
    }
  }
  window.__rbApplyCss = (css) => {
    if (!css) return;
    const st = document.createElement('style');
    st.textContent = css;
    (document.head || document.documentElement).appendChild(st);
  };

  // ---------- 2. Фавиконка ----------
  let lastIcon = null;
  function favicon() {
    const link = document.querySelector('link[rel~="icon"][href], link[rel="shortcut icon"][href], link[rel="apple-touch-icon"][href]');
    let href = link ? link.href : (location.protocol.startsWith('http') ? location.origin + '/favicon.ico' : '');
    if (href.length > 4096) href = '';
    if (href !== lastIcon) { lastIcon = href; send({ cmd: 'favicon', href }); }
  }

  // ---------- 3. Cookie-баннеры ----------
  const REJECT = [/^(reject|decline|deny|refuse)( all| optional)?( cookies)?$/i, /only (necessary|essential|required)/i,
    /necessary cookies only/i, /^continue without accepting$/i, /^отклонить( все)?$/i, /^отказаться$/i, /только необходимые/i,
    /^alle ablehnen$/i, /^ablehnen$/i, /^tout refuser$/i, /^rechazar( todo)?$/i, /^rifiuta( tutto)?$/i];
  const CMP = ['#onetrust-banner-sdk', '#onetrust-consent-sdk', '#CybotCookiebotDialog', '#CybotCookiebotDialogBodyUnderlay',
    '.fc-consent-root', '#qc-cmp2-container', '#usercentrics-root', '.cc-window', '.cookie-banner', '#cookie-banner',
    '#cookieConsent', '.cookie-consent', '#cookie-notice', '.cookie-notice', '#gdpr-consent', '.gdpr-banner',
    '[id*="cookie-law"]', '#truste-consent-track', '.truste_box_overlay', 'tp-yt-paper-dialog.ytd-consent-bump-v2-lightbox'];
  let cookieDone = false;
  function cookies() {
    if (!cfg.cookieBanners || cookieDone) return;
    for (const b of document.querySelectorAll('button, [role="button"], a.button, input[type="button"], input[type="submit"]')) {
      const t = (b.innerText || b.value || b.getAttribute('aria-label') || '').trim();
      if (t.length < 40 && REJECT.some(r => r.test(t)) && b.offsetParent !== null) { b.click(); cookieDone = true; return; }
    }
    let hidden = false;
    for (const sel of CMP) document.querySelectorAll(sel).forEach(el => { el.style.setProperty('display', 'none', 'important'); hidden = true; });
    if (hidden) {
      document.documentElement.style.removeProperty('overflow');
      if (document.body) document.body.style.removeProperty('overflow');
      cookieDone = true;
    }
  }

  // ---------- 4. YouTube: страховка поверх скриптлетов ----------
  const isYT = /(^|\.)youtube\.com$/.test(location.hostname);
  function youtube() {
    if (!isYT || !cfg.adblock) return;
    const skip = document.querySelector('.ytp-ad-skip-button, .ytp-ad-skip-button-modern, .ytp-skip-ad-button, button[id^="skip-button"]');
    if (skip) skip.click();
    const player = document.querySelector('.html5-video-player');
    const video = player && player.querySelector('video');
    if (video && player.classList.contains('ad-showing')) {
      video.muted = true;
      if (isFinite(video.duration) && video.duration > 0) video.currentTime = Math.max(0, video.duration - 0.1);
    }
    document.querySelectorAll('ytd-ad-slot-renderer, ytd-in-feed-ad-layout-renderer, ytd-promoted-sparkles-web-renderer, #player-ads, ytd-banner-promo-renderer, ytd-statement-banner-renderer, ytd-display-ad-renderer')
      .forEach(el => {
        // Прячем всю карточку ленты, иначе на месте рекламы остаётся пустой чёрный блок.
        const card = el.closest('ytd-rich-item-renderer, ytd-rich-section-renderer') || el;
        card.style.setProperty('display', 'none', 'important');
      });
  }

  // Горячие клавиши (Ctrl+T, Ctrl+W…) ловит сам движок WebView2 — страница их не передаёт
  // и не может подделать.

  // ---------- 6. Пароли: автозаполнение и предложение сохранить ----------
  // Пароли знает только браузер. Страница сообщает «здесь форма входа» и отправленные
  // логин/пароль; браузер сам решает, что подставить (только для этого же сайта).
  const visible = (el) => !!(el.offsetWidth || el.offsetHeight || el.getClientRects().length);
  const pwFields = () => [...document.querySelectorAll('input[type="password"]')].filter(visible);
  const userFieldFor = (pw) => {
    const scope = pw.form || document;
    let cand = null;
    for (const i of scope.querySelectorAll('input')) {
      if (i === pw) break;
      if (visible(i) && /^(text|email|tel|)$/i.test(i.type) && !i.readOnly) cand = i;
    }
    return cand || document.querySelector('input[autocomplete="username"], input[type="email"]');
  };
  // Подстановка пароля. Пароль сюда передаёт браузер ТОЛЬКО после клика пользователя
  // по кнопке-ключу в адресной строке. Функция закрепляется до запуска скриптов сайта
  // (writable/configurable: false) и пользуется «родными» методами, сохранёнными заранее, —
  // сайт не может подменить её или setter поля, чтобы перехватить пароль по пути.
  const nativeSetValue = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  const nativeDispatch = EventTarget.prototype.dispatchEvent;
  const NativeEvent = Event;
  const setValue = (el, v) => {
    nativeSetValue.call(el, v);
    nativeDispatch.call(el, new NativeEvent('input', { bubbles: true }));
    nativeDispatch.call(el, new NativeEvent('change', { bubbles: true }));
  };
  Object.defineProperty(window, '__rbFill', {
    configurable: false, enumerable: false, writable: false,
    value: (username, password) => {
      const pw = pwFields()[0];
      if (pw) {
        const u = userFieldFor(pw);
        if (u && username && !u.value) setValue(u, username);
        setValue(pw, password);
        return;
      }
      // Двухшаговый вход (сначала логин, потом пароль): заполняем только логин.
      const u = document.querySelector('input[autocomplete="username"], input[type="email"], input[name*="login" i], input[name*="user" i]');
      if (u && username && !u.value) setValue(u, username);
    },
  });

  let asked = false;
  function passwords() {
    if (!cfg.passwords) return;
    const pws = pwFields();
    const userOnly = !pws.length && document.querySelector('input[autocomplete="username"], input[type="email"]');
    if ((pws.length || userOnly) && !asked) { asked = true; send({ cmd: 'pwQuery' }); }
  }
  if (cfg.passwords) {
    // Черновик: при обычной отправке формы страница сразу уходит, и сообщение,
    // отправленное в этот момент, теряется. Поэтому браузер заранее получает
    // введённые логин/пароль, а «вход выполнен» определяет по переходу вкладки.
    let draftTimer;
    document.addEventListener('input', (e) => {
      if (!(e.target instanceof HTMLInputElement)) return;
      clearTimeout(draftTimer);
      draftTimer = setTimeout(() => {
        const pw = pwFields().find(p => p.value);
        if (!pw) return;
        const all = [...document.querySelectorAll('input[type="password"]')].filter(p => p.value);
        const u = userFieldFor(pw);
        send({ cmd: 'pwDraft', username: (u && u.value) || sessionStorage.getItem('__rbLastLogin') || '', password: all.length > 1 ? all[all.length - 1].value : pw.value });
      }, 250);
    }, true);
    // Отправка формы входа → предложить сохранить.
    let lastSent = '';
    const capture = () => {
      const pw = pwFields().find(p => p.value) || [...document.querySelectorAll('input[type="password"]')].find(p => p.value);
      if (!pw) return;
      // Форма регистрации/смены пароля: два поля с паролем — берём последнее (новый пароль).
      const all = [...document.querySelectorAll('input[type="password"]')].filter(p => p.value);
      const password = all.length > 1 ? all[all.length - 1].value : pw.value;
      const u = userFieldFor(pw);
      const username = (u && u.value) || sessionStorage.getItem('__rbLastLogin') || '';
      const key = username + '\n' + password;
      if (key === lastSent) return;
      lastSent = key;
      send({ cmd: 'pwSubmit', username, password });
    };
    document.addEventListener('submit', capture, true);
    document.addEventListener('click', (e) => {
      const b = e.target.closest && e.target.closest('button, input[type="submit"], [role="button"]');
      if (b && pwFields().length) setTimeout(capture, 0);
    }, true);
    document.addEventListener('keydown', (e) => {
      if (e.key === 'Enter' && e.target instanceof HTMLInputElement && e.target.type === 'password') setTimeout(capture, 0);
      // Запоминаем логин на первом шаге двухшагового входа.
      if (e.key === 'Enter' && e.target instanceof HTMLInputElement && /^(text|email)$/.test(e.target.type) && e.target.value) {
        try { sessionStorage.setItem('__rbLastLogin', e.target.value); } catch (_) { }
      }
    }, true);
  }

  // ---------- 7. Защита от слежки и цифровых отпечатков (как в Firefox) ----------
  // Скрипт выполняется ДО скриптов сайта, поэтому подмены видны странице с первой строки.
  const fp = cfg.fp === 'strict' ? 2 : cfg.fp === 'standard' ? 1 : 0;
  const tpStrict = cfg.tp === 'strict';
  const spoof = (obj, key, getter) => {
    try {
      const d = Object.getOwnPropertyDescriptor(obj, key);
      if (!d || !d.configurable) return;
      Object.defineProperty(obj, key, { configurable: true, enumerable: d.enumerable, get: getter });
    } catch (_) { }
  };
  const patch = (proto, name, make) => {
    try {
      const orig = proto[name];
      if (typeof orig !== 'function') return;
      const wrapped = make(orig);
      Object.defineProperty(wrapped, 'name', { value: orig.name });
      Object.defineProperty(wrapped, 'length', { value: orig.length });
      Object.defineProperty(wrapped, 'toString', { value: orig.toString.bind(orig) });
      proto[name] = wrapped;
    } catch (_) { }
  };

  if (fp) {
    // Детерминированный шум для документа: повторные чтения согласованы между собой,
    // но отпечаток холста/звука у каждого документа свой.
    let seed = (Date.now() ^ (Math.random() * 0xffffffff)) >>> 0 || 0x9e3779b9;
    const rnd = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed; };
    const noiseU8 = (data, count) => {
      const pixels = (data.length / 4) | 0;
      if (!pixels) return;
      const n = Math.min(pixels, count);
      for (let k = 0; k < n; k++) {
        const o = ((rnd() % pixels) * 4) | 0;
        if (data[o + 3] === 0) continue;
        const d = (rnd() % 3) - 1;
        data[o] = Math.max(0, Math.min(255, data[o] + d));
        data[o + 1] = Math.max(0, Math.min(255, data[o + 1] + (((rnd() % 3) - 1) | 0)));
        data[o + 2] = Math.max(0, Math.min(255, data[o + 2] + (((rnd() % 3) - 1) | 0)));
      }
    };

    // Canvas: шум в getImageData / toDataURL / toBlob (визуально незаметно, ±1 уровня).
    try {
      const C = HTMLCanvasElement.prototype;
      const nativeGet = CanvasRenderingContext2D.prototype.getImageData;
      const nativeToDataURL = C.toDataURL;
      const nativeToBlob = C.toBlob;
      const nativeDraw = CanvasRenderingContext2D.prototype.drawImage;
      patch(CanvasRenderingContext2D.prototype, 'getImageData', (orig) => function (x, y, w, h, ...rest) {
        const img = orig.call(this, x, y, w, h, ...rest);
        try { noiseU8(img.data, Math.min(600, (w * h) | 0)); } catch (_) { }
        return img;
      });
      const copyWithNoise = (canvas) => {
        if (!canvas.width || !canvas.height || canvas.width * canvas.height > 16e6) return null;
        const c = document.createElement('canvas');
        c.width = canvas.width; c.height = canvas.height;
        const ctx = c.getContext('2d');
        nativeDraw.call(ctx, canvas, 0, 0);
        const img = nativeGet.call(ctx, 0, 0, c.width, c.height);
        noiseU8(img.data, Math.min(600, c.width * c.height));
        ctx.putImageData(img, 0, 0);
        return c;
      };
      patch(C, 'toDataURL', (orig) => function (...args) {
        try { const c = copyWithNoise(this); if (c) return orig.apply(c, args); } catch (_) { }
        return orig.apply(this, args);
      });
      patch(C, 'toBlob', (orig) => function (cb, ...args) {
        try {
          const c = copyWithNoise(this);
          if (c) return orig.call(c, cb, ...args);
        } catch (_) { }
        return orig.call(this, cb, ...args);
      });
    } catch (_) { }

    // WebGL: единые вендор и рендерер вместо реальной видеокарты.
    try {
      const spoofGL = (proto) => patch(proto, 'getParameter', (orig) => function (p) {
        if (p === 37445) return 'RustBrowser';
        if (p === 37446) return fp === 2 ? 'RustBrowser WebGL (generic)' : 'RustBrowser WebGL';
        return orig.call(this, p);
      });
      spoofGL(WebGLRenderingContext.prototype);
      if (typeof WebGL2RenderingContext !== 'undefined') spoofGL(WebGL2RenderingContext.prototype);
    } catch (_) { }

    // Оборудование: округляем до типового значения, чтобы не выдавать машину.
    try {
      const cores = fp === 2 ? 2 : 4;
      const mem = fp === 2 ? 2 : 4;
      spoof(Navigator.prototype, 'hardwareConcurrency', function () { return cores; });
      spoof(Navigator.prototype, 'deviceMemory', function () { return mem; });
    } catch (_) { }
    // WebRTC: не отдаём локальные IP (стандартная защита Chromium уже скрывает хост,
    // strict дополнительно запрещает enumerateDevices без разрешения).
    if (fp === 2) {
      try {
        if (navigator.mediaDevices && navigator.mediaDevices.enumerateDevices) {
          const origEnum = navigator.mediaDevices.enumerateDevices.bind(navigator.mediaDevices);
          navigator.mediaDevices.enumerateDevices = () => origEnum().then(list => list.map(d => ({
            deviceId: '', groupId: '', kind: d.kind, label: '',
          })));
        }
      } catch (_) { }
    }
    // Аудио: шум в данных анализатора и OfflineAudioContext (аудио-отпечаток).
    try {
      const jitter = (arr) => {
        if (!arr || !arr.length) return;
        for (let i = 0; i < arr.length; i += Math.max(1, (arr.length / 64) | 0)) {
          const d = ((rnd() & 0xffff) / 0xffff - 0.5) * 1e-4;
          if (typeof arr[i] === 'number') arr[i] += d;
        }
      };
      const A = (typeof AnalyserNode !== 'undefined') ? AnalyserNode.prototype : null;
      if (A) {
        patch(A, 'getFloatFrequencyData', (orig) => function (arr) { orig.call(this, arr); try { jitter(arr); } catch (_) { } });
        patch(A, 'getByteFrequencyData', (orig) => function (arr) {
          orig.call(this, arr);
          try { for (let i = 0; i < arr.length; i += Math.max(1, (arr.length / 48) | 0)) arr[i] = Math.max(0, Math.min(255, arr[i] + ((rnd() % 3) - 1))); } catch (_) { }
        });
      }
      if (typeof AudioBuffer !== 'undefined') {
        patch(AudioBuffer.prototype, 'getChannelData', (orig) => function (ch) {
          const data = orig.call(this, ch);
          try { if (data && data.length > 128) { const step = Math.max(1, (data.length / 200) | 0); for (let i = 0; i < data.length; i += step) data[i] += ((rnd() & 0xffff) / 0xffff - 0.5) * 1e-5; } } catch (_) { }
          return data;
        });
      }
    } catch (_) { }
  }

  // Сигнал «не отслеживать» виден странице так же, как и в заголовках (DNT/Sec-GPC).
  if (cfg.dnt) {
    spoof(Navigator.prototype, 'doNotTrack', () => '1');
    spoof(Navigator.prototype, 'globalPrivacyControl', () => true);
  }

  // Строгая защита от слежки: чистим трекинговые параметры из адреса (как очистка ссылок).
  if (tpStrict && location.protocol.startsWith('http')) {
    try {
      const u = new URL(location.href);
      const TRACK = /^(utm_[a-z0-9_]*|fbclid|gclid|dclid|gbraid|wbraid|yclid|msclkid|mc_eid|mc_cid|igshid|_openstat|rb_clickid|ref_src|vero_id|oly_enc_id|oly_anon_id)$/i;
      let changed = false;
      for (const k of [...u.searchParams.keys()]) {
        if (TRACK.test(k)) { u.searchParams.delete(k); changed = true; }
      }
      if (changed) history.replaceState(history.state, '', u.toString());
    } catch (_) { }
  }

  // ---------- запуск ----------
  const tick = () => { collect(); cookies(); favicon(); passwords(); };
  function onReady() {
    tick();
    setTimeout(tick, 1500);
    setTimeout(tick, 4000);
    let pending = false;
    new MutationObserver(() => {
      if (pending || document.hidden) return;
      pending = true;
      setTimeout(() => { pending = false; collect(); youtube(); cookies(); favicon(); passwords(); }, 1000);
    }).observe(document.documentElement, { childList: true, subtree: true });
    if (isYT) setInterval(() => { if (!document.hidden) youtube(); }, 400);
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', onReady);
  else onReady();
})();
