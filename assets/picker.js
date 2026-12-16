// «Заблокировать элемент»: выбор элемента мышью. Внедряется браузером по запросу пользователя;
// __RB_NONCE__ — одноразовый ключ, без которого браузер результат не примет.
(() => {
  if (window.__rbPickerActive) return;
  window.__rbPickerActive = true;
  const NONCE = '__RB_NONCE__';
  const send = (o) => { try { window.ipc.postMessage(JSON.stringify(Object.assign({ nonce: NONCE }, o))); } catch (e) { } };
  const esc = (s) => CSS.escape(s);
  const goodName = (s) => /^[A-Za-z_-][\w-]{0,60}$/.test(s) && !/\d{4,}/.test(s);

  // ---- селектор: короткий и однозначный
  function selectorFor(el) {
    if (el.id && goodName(el.id) && document.querySelectorAll('#' + esc(el.id)).length === 1) return '#' + esc(el.id);
    const parts = [];
    for (let n = el; n && n.nodeType === 1 && n !== document.documentElement && n !== document.body; n = n.parentElement) {
      if (n !== el && n.id && goodName(n.id)) { parts.unshift('#' + esc(n.id)); break; }
      let part = n.localName;
      const cls = [...n.classList].filter(goodName).slice(0, 2);
      if (cls.length) part += '.' + cls.map(esc).join('.');
      const parent = n.parentElement;
      if (parent) {
        const sameType = [...parent.children].filter(c => c.localName === n.localName);
        let same = [];
        try { same = [...parent.children].filter(c => c.matches(part)); } catch (e) { }
        if (same.length > 1) part += `:nth-of-type(${sameType.indexOf(n) + 1})`;
      }
      parts.unshift(part);
      const sel = parts.join(' > ');
      try { if (document.querySelectorAll(sel).length === 1) return sel; } catch (e) { }
      if (parts.length >= 6) break;
    }
    return parts.join(' > ');
  }

  // ---- интерфейс в закрытом shadow DOM (страница его не видит и не стилизует)
  const host = document.createElement('rb-picker');
  host.style.cssText = 'all:initial;position:fixed;inset:0;z-index:2147483647;pointer-events:none;';
  const root = host.attachShadow({ mode: 'closed' });
  root.innerHTML = `<style>
    .hl{position:fixed;pointer-events:none;background:rgba(124,108,255,.25);outline:2px solid #7c6cff;border-radius:3px;transition:all .06s}
    .panel{position:fixed;left:50%;bottom:16px;transform:translateX(-50%);pointer-events:auto;display:flex;flex-direction:column;gap:8px;
      width:min(640px,calc(100vw - 32px));padding:12px 14px;border-radius:12px;background:#2b2a33;color:#fbfbfe;border:1px solid #45444f;
      box-shadow:0 10px 30px rgba(0,0,0,.45);font:13px "Segoe UI",sans-serif}
    .hint{color:#a8a8b3} input{height:32px;border-radius:8px;border:1px solid #45444f;background:#1c1b22;color:#fbfbfe;padding:0 10px;font:12.5px Consolas,monospace;outline:none}
    input:focus{border-color:#7c6cff} .row{display:flex;gap:8px;align-items:center} .row .c{flex:1;color:#a8a8b3}
    button{height:32px;padding:0 14px;border-radius:8px;border:1px solid #45444f;background:#3a3944;color:#fbfbfe;font:13px "Segoe UI",sans-serif;cursor:default}
    button:hover{filter:brightness(1.15)} button.p{background:#7c6cff;border-color:transparent;font-weight:600} button:disabled{opacity:.4}
  </style>
  <div class="hl" id="hl"></div>
  <div class="panel">
    <div class="hint" id="hint">Наведите на рекламу и щёлкните по ней. Esc — отмена.</div>
    <input id="sel" spellcheck="false" placeholder="Селектор элемента">
    <div class="row"><span class="c" id="count"></span>
      <button id="up" disabled>Выше</button><button id="cancel">Отмена</button><button class="p" id="ok" disabled>Скрыть навсегда</button></div>
  </div>`;
  (document.body || document.documentElement).appendChild(host);
  const $ = (id) => root.getElementById(id);
  let hovered = null, picked = null;

  const box = (el) => {
    const hl = $('hl');
    if (!el) { hl.style.display = 'none'; return; }
    const r = el.getBoundingClientRect();
    Object.assign(hl.style, { display: 'block', left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' });
  };
  const refresh = () => {
    const sel = $('sel').value.trim();
    let n = 0;
    try { n = sel ? document.querySelectorAll(sel).length : 0; } catch (e) { n = -1; }
    $('count').textContent = n < 0 ? 'Неверный селектор' : `Будет скрыто элементов: ${n}`;
    $('ok').disabled = n <= 0;
  };
  const pick = (el) => {
    picked = el;
    $('sel').value = selectorFor(el);
    $('up').disabled = !el.parentElement || el.parentElement === document.body;
    $('hint').textContent = 'Проверьте выбор: «Выше» — взять родительский блок.';
    box(el);
    refresh();
  };
  const finish = (msg) => {
    window.removeEventListener('mousemove', onMove, true);
    for (const t of ['click', 'mousedown', 'mouseup', 'pointerdown', 'pointerup']) window.removeEventListener(t, block, true);
    window.removeEventListener('keydown', onKey, true);
    host.remove();
    window.__rbPickerActive = false;
    send(msg);
  };
  const isOurs = (e) => e.composedPath().includes(host);
  const onMove = (e) => {
    if (picked || isOurs(e)) return;
    const el = document.elementFromPoint(e.clientX, e.clientY);
    if (el && el !== hovered && el !== host) { hovered = el; box(el); }
  };
  const block = (e) => {
    if (isOurs(e)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.type === 'click' && hovered) pick(hovered);
  };
  const onKey = (e) => { if (e.key === 'Escape') { e.preventDefault(); finish({ cmd: 'pickerCancel' }); } };
  window.addEventListener('mousemove', onMove, true);
  for (const t of ['click', 'mousedown', 'mouseup', 'pointerdown', 'pointerup']) window.addEventListener(t, block, true);
  window.addEventListener('keydown', onKey, true);
  $('sel').addEventListener('input', refresh);
  $('up').onclick = () => { if (picked && picked.parentElement) pick(picked.parentElement); };
  $('cancel').onclick = () => finish({ cmd: 'pickerCancel' });
  $('ok').onclick = () => finish({ cmd: 'pickerResult', selector: $('sel').value.trim() });
})();
