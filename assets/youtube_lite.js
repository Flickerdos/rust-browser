// YouTube Lite — внедряется на youtube.com ДО скриптов страницы.
// Перед файлом Rust подставляет `const cfg = {...}` с настройками.
// Главное: заставить YouTube выбрать H.264 (аппаратное декодирование, меньше
// памяти в GPU-процессе) вместо AV1/VP9, ограничить качество и fps, убрать
// фоновые «украшения», которые постоянно рисуют и держат память.
(() => {
  if (window.__rbYtLite) return;
  window.__rbYtLite = true;

  const QUALITY = { max: ['highres', 0], '2160': ['hd2160', 2160], '1440': ['hd1440', 1440], '1080': ['hd1080', 1080], '720': ['hd720', 720], '480': ['large', 480], '360': ['medium', 360] };
  const [qLabel, maxH] = QUALITY[cfg.maxQuality] || [null, 0];

  // ---------- 1. Кодеки, fps и разрешение: YouTube спрашивает браузер, что тот умеет ----------
  // codec: 'hw'   — только кодеки, которые видеокарта декодирует аппаратно (лучшее качество при минимуме памяти);
  //        'h264' — всегда H.264 (до 1080p, самый дешёвый);  'auto' — как решит YouTube.
  const familyOf = (t) => /av01|\bav1\b/i.test(t) ? 'av1' : /vp0?9/i.test(t) ? 'vp9' : /vp8/i.test(t) ? 'vp8' : null;
  const hwOk = new Map();
  const mc = navigator.mediaCapabilities;
  const origDecodingInfo = mc && mc.decodingInfo ? mc.decodingInfo.bind(mc) : null;
  if (cfg.codec === 'hw' && origDecodingInfo) {
    // Заранее узнаём, какие кодеки декодируются аппаратно (powerEfficient = есть аппаратный декодер).
    const probes = { av1: 'video/mp4; codecs="av01.0.12M.08"', vp9: 'video/webm; codecs="vp09.00.51.08"', vp8: 'video/webm; codecs="vp8"' };
    for (const [fam, contentType] of Object.entries(probes)) {
      origDecodingInfo({ type: 'media-source', video: { contentType, width: 3840, height: 2160, bitrate: 20000000, framerate: 30 } })
        .then(r => hwOk.set(fam, !!(r.supported && r.powerEfficient)))
        .catch(() => { });
    }
  }
  const rejectType = (type) => {
    if (typeof type !== 'string') return false;
    const fam = familyOf(type);
    if (cfg.codec === 'h264' && fam) return true;
    if (cfg.codec === 'hw' && fam && hwOk.get(fam) === false) return true;
    if (cfg.no60fps) { const m = /framerate=(\d+)/i.exec(type); if (m && +m[1] > 30) return true; }
    if (maxH) {
      const h = /height=(\d+)/i.exec(type); if (h && +h[1] > maxH) return true;
      const w = /width=(\d+)/i.exec(type); if (w && +w[1] > Math.ceil(maxH * 16 / 9) + 16) return true;
    }
    return false;
  };
  const wrapStatic = (obj, name, rejected) => {
    if (!obj || typeof obj[name] !== 'function') return;
    obj[name] = new Proxy(obj[name], { apply(t, th, a) { return rejectType(a[0]) ? rejected : Reflect.apply(t, th, a); } });
  };
  wrapStatic(window.MediaSource, 'isTypeSupported', false);
  wrapStatic(window.ManagedMediaSource, 'isTypeSupported', false);
  wrapStatic(window.HTMLMediaElement && HTMLMediaElement.prototype, 'canPlayType', '');

  if (origDecodingInfo) {
    const no = (config) => ({ supported: false, smooth: false, powerEfficient: false, configuration: config });
    mc.decodingInfo = (config) => {
      const v = config && config.video;
      if (v) {
        const bad = rejectType(v.contentType)
          || (cfg.no60fps && v.framerate > 30)
          || (maxH && v.height > maxH);
        if (bad) return Promise.resolve(no(config));
      }
      return origDecodingInfo(config).then(r => {
        // Программное декодирование AV1/VP9 съедает много памяти и CPU — отказываемся от него.
        if (cfg.codec === 'hw' && v && familyOf(v.contentType) && r.supported && !r.powerEfficient) return no(config);
        return r;
      });
    };
  }

  // ---------- 2. Стили: амбиент-подсветка, превью при наведении, Shorts ----------
  const css = [];
  if (cfg.noAmbient) css.push('#cinematics, #cinematics-container, #cinematic-container, .ytp-cinematic-container { display: none !important; }');
  if (cfg.noPreviews) css.push('#video-preview, ytd-video-preview, #mouseover-overlay, ytd-moving-thumbnail-renderer, #inline-preview-player { display: none !important; }');
  if (cfg.hideShorts) css.push([
    'ytd-reel-shelf-renderer', 'ytd-rich-shelf-renderer[is-shorts]', 'ytd-rich-section-renderer:has(ytd-rich-shelf-renderer[is-shorts])',
    'grid-shelf-view-model:has(ytm-shorts-lockup-view-model)', 'ytd-guide-entry-renderer:has(a[title="Shorts"])',
    'ytd-mini-guide-entry-renderer[aria-label="Shorts"]', 'ytd-video-renderer:has(a[href^="/shorts/"])',
  ].join(',\n') + ' { display: none !important; }');
  if (css.length) {
    const st = document.createElement('style');
    st.textContent = css.join('\n');
    const add = () => { const p = document.head || document.documentElement; if (p) { p.appendChild(st); return true; } return false; };
    if (!add()) { const mo = new MutationObserver(() => { if (add()) mo.disconnect(); }); mo.observe(document, { childList: true, subtree: true }); }
  }

  // ---------- 3. Ограничение качества через API плеера + остановка превью ----------
  const applyQuality = () => {
    if (!qLabel || lowered) return; // в свёрнутом окне качество намеренно снижено
    const p = document.getElementById('movie_player');
    if (!p || typeof p.setPlaybackQualityRange !== 'function') return;
    try {
      const levels = (p.getAvailableQualityLevels && p.getAvailableQualityLevels()) || [];
      // Берём лучшее доступное качество, не выше лимита ('max' — самое высокое).
      const order = ['highres', 'hd2880', 'hd2160', 'hd1440', 'hd1080', 'hd720', 'large', 'medium', 'small', 'tiny'];
      const allowed = order.slice(order.indexOf(qLabel));
      const best = levels.find(l => allowed.includes(l));
      if (!best) return;
      if (p.getPlaybackQuality && p.getPlaybackQuality() === best) return;
      p.setPlaybackQualityRange(best, best);
    } catch (e) { }
  };
  const stopPreviews = () => {
    if (!cfg.noPreviews) return;
    document.querySelectorAll('#video-preview video, ytd-video-preview video, #inline-preview-player video').forEach(v => {
      if (!v.paused) v.pause();
    });
  };
  // Качество при сворачивании окна намеренно НЕ меняется: переключение качества
  // сбрасывает буфер YouTube, и звук замолкает на несколько секунд (проверено замером).
  // Невидимое видео Chromium и так не отрисовывает.
  const lowered = false;
  // ---------- 4. Запоминать громкость и «без звука» ----------
  // Сам YouTube помнит это только в пределах сеанса; храним в localStorage (он сохраняется).
  const VOL_KEY = 'rb-yt-volume';
  let hookedPlayer = null;
  const hookVolume = () => {
    if (!cfg.rememberVolume) return;
    const p = document.getElementById('movie_player');
    if (!p || p === hookedPlayer || typeof p.addEventListener !== 'function' || typeof p.isMuted !== 'function') return;
    hookedPlayer = p;
    try {
      const saved = JSON.parse(localStorage.getItem(VOL_KEY) || 'null');
      if (saved) {
        if (typeof saved.volume === 'number') p.setVolume(saved.volume);
        if (saved.muted) p.mute(); else p.unMute();
      }
    } catch (e) { }
    p.addEventListener('onVolumeChange', (e) => {
      try { if (e && typeof e.volume === 'number') localStorage.setItem(VOL_KEY, JSON.stringify({ volume: e.volume, muted: !!e.muted })); } catch (_) { }
    });
  };

  if (cfg.rememberVolume) {
    const started = Date.now();
    const fast = setInterval(() => { hookVolume(); if (hookedPlayer || Date.now() - started > 30000) clearInterval(fast); }, 100);
  }

  const tick = () => { hookVolume(); if (!document.hidden) { applyQuality(); stopPreviews(); } };
  document.addEventListener('yt-navigate-finish', () => setTimeout(tick, 300));
  document.addEventListener('loadeddata', () => setTimeout(applyQuality, 50), true);
  setInterval(tick, 2000);
})();
