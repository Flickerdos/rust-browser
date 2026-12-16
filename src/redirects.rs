//! «Пустышки» для правил `$redirect` (как web_accessible_resources в uBlock Origin).
//!
//! Правило `||imasdk.googleapis.com/js/sdkloader/ima3.js$script,redirect=google-ima.js`
//! не просто блокирует рекламный SDK, а подменяет его безвредной заглушкой: страница думает,
//! что SDK загрузился и рекламы нет, и плеер сразу показывает видео, а не зависает.

use adblock::resources::{MimeType, PermissionMask, Resource, ResourceType};
use base64::{Engine as _, engine::general_purpose::STANDARD};

const GIF_1X1: &str = "R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";
const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=";

/// ~0,1 с тишины: 4 кадра MPEG-1 Layer III (128 кбит/с, 44,1 кГц) без звуковых данных.
fn silent_mp3() -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..4 {
        out.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
        out.extend(std::iter::repeat_n(0u8, 417 - 4));
    }
    out
}

const IMA_JS: &str = r#"(function () {
  'use strict';
  if (window.google && window.google.ima && window.google.ima.__rb) return;
  const VERSION = '3.0.0';
  const noop = function () { };
  class Emitter {
    constructor() { this._l = new Map(); }
    addEventListener(types, fn, capture, scope) {
      for (const t of [].concat(types)) {
        if (!this._l.has(t)) this._l.set(t, []);
        this._l.get(t).push(scope ? fn.bind(scope) : fn);
      }
    }
    removeEventListener(t, fn) { const a = this._l.get(t); if (a) { const i = a.indexOf(fn); if (i >= 0) a.splice(i, 1); } }
    _emit(t, ev) { for (const f of (this._l.get(t) || []).slice()) { try { f(ev); } catch (e) { setTimeout(() => { throw e; }); } } }
  }
  class AdError {
    constructor(message, code, type) { this.message = message; this.errorCode = code; this.type = type; }
    getErrorCode() { return this.errorCode; } getVastErrorCode() { return this.errorCode; }
    getInnerError() { return null; } getMessage() { return this.message; } getType() { return this.type; }
    toString() { return 'AdError ' + this.errorCode + ': ' + this.message; }
  }
  AdError.ErrorCode = { VAST_EMPTY_RESPONSE: 1009, UNKNOWN_ERROR: 900, ADS_REQUEST_NETWORK_ERROR: 1012, FAILED_TO_REQUEST_ADS: 1005 };
  AdError.Type = { AD_LOAD: 'adLoadError', AD_PLAY: 'adPlayError' };
  class AdErrorEvent {
    constructor(error, ctx) { this.error = error; this.ctx = ctx; this.type = 'adError'; }
    getError() { return this.error; } getUserRequestContext() { return this.ctx || {}; }
  }
  AdErrorEvent.Type = { AD_ERROR: 'adError' };
  class AdEvent {
    constructor(type) { this.type = type; }
    getAd() { return null; } getAdData() { return {}; }
  }
  AdEvent.Type = {
    AD_BREAK_READY: 'adBreakReady', AD_BUFFERING: 'adBuffering', AD_CAN_PLAY: 'adCanPlay', AD_METADATA: 'adMetadata',
    AD_PROGRESS: 'adProgress', ALL_ADS_COMPLETED: 'allAdsCompleted', CLICK: 'click', COMPLETE: 'complete',
    CONTENT_PAUSE_REQUESTED: 'contentPauseRequested', CONTENT_RESUME_REQUESTED: 'contentResumeRequested',
    DURATION_CHANGE: 'durationChange', FIRST_QUARTILE: 'firstQuartile', IMPRESSION: 'impression', INTERACTION: 'interaction',
    LINEAR_CHANGED: 'linearChanged', LOADED: 'loaded', LOG: 'log', MIDPOINT: 'midpoint', PAUSED: 'pause', RESUMED: 'resume',
    SKIPPABLE_STATE_CHANGED: 'skippableStateChanged', SKIPPED: 'skip', STARTED: 'start', THIRD_QUARTILE: 'thirdQuartile',
    USER_CLOSE: 'userClose', VIDEO_CLICKED: 'videoClicked', VIDEO_ICON_CLICKED: 'videoIconClicked', VOLUME_CHANGED: 'volumeChange', VOLUME_MUTED: 'mute',
  };
  class AdsManager extends Emitter {
    constructor() { super(); this.volume = 1; }
    collapse() { } configureAdsManager() { } destroy() { } discardAdBreak() { } expand() { } focus() { }
    getAdSkippableState() { return false; } getCuePoints() { return [0]; } getCurrentAd() { return null; }
    getCurrentAdCuePoints() { return []; } getRemainingTime() { return 0; } getVolume() { return this.volume; }
    init() { } isCustomClickTrackingUsed() { return false; } isCustomPlaybackUsed() { return false; }
    pause() { } requestNextAdBreak() { } resize() { } resume() { } setVolume(v) { this.volume = v; } skip() { } stop() { }
    updateAdsRenderingSettings() { }
    start() {
      setTimeout(() => {
        this._emit('contentResumeRequested', new AdEvent('contentResumeRequested'));
        this._emit('allAdsCompleted', new AdEvent('allAdsCompleted'));
      }, 0);
    }
  }
  class AdsManagerLoadedEvent {
    constructor(ctx) { this.type = 'adsManagerLoaded'; this.ctx = ctx; }
    getAdsManager() { return new AdsManager(); } getUserRequestContext() { return this.ctx || {}; }
  }
  AdsManagerLoadedEvent.Type = { ADS_MANAGER_LOADED: 'adsManagerLoaded' };
  const settings = new Proxy({}, { get: (t, k) => (typeof k === 'string' && /^(get|is)/.test(k)) ? () => undefined : noop });
  class AdsLoader extends Emitter {
    contentComplete() { } destroy() { } getSettings() { return settings; } getVersion() { return VERSION; }
    requestAds(req, ctx) {
      // «Рекламы нет» — плеер сразу переходит к видео.
      setTimeout(() => this._emit('adError', new AdErrorEvent(new AdError('No ads', 1009, 'adLoadError'), ctx)), 0);
    }
  }
  class AdDisplayContainer { destroy() { } initialize() { } }
  class AdsRequest { constructor() { this.adTagUrl = ''; } setAdWillAutoPlay() { } setAdWillPlayMuted() { } setContinuousPlayback() { } }
  class AdsRenderingSettings { }
  class ImaSdkSettings { }
  ImaSdkSettings.CompanionBackfillMode = { ALWAYS: 'always', ON_MASTER_AD: 'on_master_ad' };
  ImaSdkSettings.VpaidMode = { DISABLED: 0, ENABLED: 1, INSECURE: 2 };
  window.google = window.google || {};
  window.google.ima = {
    AdDisplayContainer, AdError, AdErrorEvent, AdEvent, AdsLoader, AdsManager, AdsManagerLoadedEvent,
    AdsRenderingSettings, AdsRequest, CompanionAdSelectionSettings: class { }, ImaSdkSettings,
    OmidAccessMode: { DOMAIN: 'domain', FULL: 'full', LIMITED: 'limited' }, OmidVerificationVendor: {},
    UiElements: { AD_ATTRIBUTION: 'adAttribution', COUNTDOWN: 'countdown' }, UniversalAdIdInfo: class { },
    ViewMode: { FULLSCREEN: 'fullscreen', NORMAL: 'normal' }, settings, VERSION, __rb: true,
  };
})();"#;

const GPT_JS: &str = r#"(function () {
  'use strict';
  const noop = function () { }, self = function () { return this; }, nul = () => null, arr = () => [], str = () => '';
  const Passback = function () { }; Passback.prototype = { display: noop, get: nul, set: self, setClickUrl: self, setTagForChildDirectedTreatment: self, setTargeting: self, updateTargetingFromMap: self };
  const pubads = {
    addEventListener: self, clear: noop, clearCategoryExclusions: self, clearTagForChildDirectedTreatment: self, clearTargeting: self,
    collapseEmptyDivs: noop, defineOutOfPagePassback: () => new Passback(), definePassback: () => new Passback(), disableInitialLoad: noop,
    display: noop, enableAsyncRendering: noop, enableLazyLoad: noop, enableSingleRequest: noop, enableSyncRendering: noop, enableVideoAds: noop,
    get: nul, getAttributeKeys: arr, getTargeting: arr, getTargetingKeys: arr, getSlots: arr, isInitialLoadDisabled: () => true,
    refresh: noop, removeEventListener: noop, set: self, setCategoryExclusion: self, setCentering: noop, setCookieOptions: self,
    setForceSafeFrame: self, setLocation: self, setPrivacySettings: self, setPublisherProvidedId: self, setRequestNonPersonalizedAds: self,
    setSafeFrameConfig: self, setTagForChildDirectedTreatment: self, setTargeting: self, setVideoContent: self, updateCorrelator: noop,
  };
  const Slot = function () { };
  Slot.prototype = {
    addService: self, clearCategoryExclusions: self, clearTargeting: self, defineSizeMapping: self, get: nul, getAdUnitPath: str,
    getAttributeKeys: arr, getCategoryExclusions: arr, getDomId: str, getResponseInformation: nul, getSlotElementId: str,
    getSlotId: self, getTargeting: arr, getTargetingKeys: arr, set: self, setCategoryExclusion: self, setClickUrl: self,
    setCollapseEmptyDiv: self, setConfig: self, setTargeting: self, updateTargetingFromMap: self,
  };
  const SizeMapping = function () { this.addSize = self; this.build = nul; };
  const gpt = window.googletag || {};
  const queued = gpt.cmd || [];
  gpt.apiReady = true;
  gpt.cmd = [];
  gpt.cmd.push = function (fn) { try { fn(); } catch (e) { } return 1; };
  gpt.companionAds = () => ({ addEventListener: self, enableSyncLoading: noop, setRefreshUnfilledSlots: noop });
  gpt.content = () => ({ addEventListener: self, setContent: noop });
  gpt.defineOutOfPageSlot = () => new Slot(); gpt.defineSlot = () => new Slot(); gpt.destroySlots = noop;
  gpt.disablePublisherConsole = noop; gpt.display = noop; gpt.enableServices = noop; gpt.getVersion = str;
  gpt.pubads = () => pubads; gpt.pubadsReady = true; gpt.setAdIframeTitle = noop; gpt.setConfig = noop;
  gpt.sizeMapping = () => new SizeMapping();
  window.googletag = gpt;
  while (queued.length) gpt.cmd.push(queued.shift());
})();"#;

/// Общая часть заглушек Google Analytics / Tag Manager: выполнить колбэки из dataLayer,
/// иначе сайты, ждущие «отправки события», не переходят дальше (кнопки, формы).
const DATALAYER_JS: &str = r#"
  const dl = window.dataLayer;
  if (dl instanceof Object) {
    if (dl.hide instanceof Object && typeof dl.hide.end === 'function') { dl.hide.end(); dl.hide.end = () => { }; }
    const cb = (item) => {
      if (!(item instanceof Object) || typeof item.eventCallback !== 'function') return;
      setTimeout(item.eventCallback, 1);
      item.eventCallback = () => { };
    };
    if (typeof dl.push === 'function') dl.push = new Proxy(dl.push, { apply(t, th, a) { cb(a[0]); return Reflect.apply(t, th, a); } });
    if (Array.isArray(dl)) for (const item of dl.slice()) cb(item);
  }
"#;

fn ga_js() -> String {
    format!(
        r#"(function () {{
  'use strict';
  const noop = function () {{ }};
  const Tracker = function () {{ }};
  Tracker.prototype.get = noop; Tracker.prototype.set = noop; Tracker.prototype.send = noop;
  const name = window.GoogleAnalyticsObject || 'ga';
  const queue = window[name];
  const ga = function (...args) {{
    if (args.length === 0) return;
    const last = args[args.length - 1];
    let fn;
    if (last instanceof Object && typeof last.hitCallback === 'function') fn = last.hitCallback;
    else if (typeof last === 'function') fn = () => last(ga.create());
    else {{ const i = args.indexOf('hitCallback'); if (i !== -1 && typeof args[i + 1] === 'function') fn = args[i + 1]; }}
    if (typeof fn === 'function') {{ try {{ fn(); }} catch (e) {{ }} }}
  }};
  ga.create = () => new Tracker(); ga.getByName = () => new Tracker(); ga.getAll = () => [new Tracker()];
  ga.remove = noop; ga.loaded = true;
  window[name] = ga;
  {DATALAYER_JS}
  if (typeof queue === 'function' && Array.isArray(queue.q)) {{ const q = queue.q.slice(); queue.q.length = 0; for (const e of q) ga(...e); }}
}})();"#
    )
}

fn gtm_js() -> String {
    format!("(function () {{\n  'use strict';\n  window.ga = window.ga || function () {{ }};\n{DATALAYER_JS}\n}})();")
}

const ADSBYGOOGLE_JS: &str = r#"(function () {
  'use strict';
  window.adsbygoogle = { loaded: true, push: function () { } };
  const css = 'height:1px!important;max-height:1px!important;max-width:1px!important;width:1px!important;';
  const slots = document.querySelectorAll('.adsbygoogle');
  for (let i = 0; i < slots.length; i++) {
    const id = 'aswift_' + i;
    if (document.querySelector('iframe#' + id)) continue;
    const f = document.createElement('iframe'); f.id = id; f.style = css;
    const c = document.createElement('iframe'); c.id = 'google_ads_frame' + i;
    f.appendChild(c); slots[i].appendChild(f);
  }
})();"#;

const APSTAG_JS: &str = r#"(function () {
  'use strict';
  const noop = function () { };
  const queue = (window.apstag && window.apstag._Q) || [];
  const apstag = {
    _getSlotIdToNameMapping: noop, _Q: queue, debug: noop, deleteId: noop,
    fetchBids: function (cfg, cb) { if (typeof cb === 'function') cb([]); },
    init: noop, punt: noop, renderImp: noop, renewId: noop, setDisplayBids: noop,
    targetingKeys: () => [], thirdPartyData: {}, updateId: noop,
  };
  window.apstagLOADED = true;
  window.apstag = apstag;
  for (const [cmd, args] of queue) if (typeof apstag[cmd] === 'function') apstag[cmd](...args);
})();"#;

const FINGERPRINT2_JS: &str = r#"(function () {
  'use strict';
  let id = '';
  for (let i = 0; i < 8; i++) id += ((Math.random() * 0x10000 + 0x1000) | 0).toString(16).slice(-4);
  const fp = function () { };
  fp.get = function (opts, cb) { if (!cb) cb = opts; setTimeout(() => { if (typeof cb === 'function') cb(id, []); }, 1); };
  fp.prototype = { get: fp.get };
  window.Fingerprint2 = fp;
})();"#;

const FAB_JS: &str = r#"(function () {
  'use strict';
  const noop = function () { };
  const Fab = function () { };
  Fab.prototype.check = noop; Fab.prototype.clearEvent = noop; Fab.prototype.emitEvent = noop; Fab.prototype.setOption = noop;
  Fab.prototype.on = function (d, cb) { if (!d && typeof cb === 'function') cb(); return this; };
  Fab.prototype.onDetected = function () { return this; };
  Fab.prototype.onNotDetected = function (cb) { if (typeof cb === 'function') cb(); return this; };
  Fab.prototype.options = { set: noop, get: noop };
  const fab = new Fab();
  for (const [k, v] of [['FuckAdBlock', Fab], ['BlockAdBlock', Fab], ['fuckAdBlock', fab], ['blockAdBlock', fab]]) {
    try { Object.defineProperty(window, k, { get: () => v, set: noop }); } catch (e) { }
  }
})();"#;

const BAB2_JS: &str = r#"(function () {
  'use strict';
  const bad = (s) => /blockadblock|babasbm|getItem\('babn'\)/i.test(s);
  window.eval = new Proxy(window.eval, { apply(t, th, a) { return typeof a[0] === 'string' && bad(a[0]) ? undefined : Reflect.apply(t, th, a); } });
  window.setTimeout = new Proxy(window.setTimeout, { apply(t, th, a) { if (bad(String(a[0]))) a[0] = function () { }; return Reflect.apply(t, th, a); } });
})();"#;

fn res(name: &str, aliases: &[&str], kind: MimeType, content_b64: String) -> Resource {
    Resource {
        name: name.to_string(),
        aliases: aliases.iter().map(|s| s.to_string()).collect(),
        kind: ResourceType::Mime(kind),
        content: content_b64,
        dependencies: vec![],
        permission: PermissionMask::default(),
    }
}

fn text(s: &str) -> String {
    STANDARD.encode(s)
}

pub fn resources() -> Vec<Resource> {
    use MimeType::*;
    vec![
        res("noop.js", &["noopjs", "abp-resource:blank-js"], ApplicationJavascript, text("(function(){})();")),
        res("noop.txt", &["nooptext", "empty"], TextPlain, text("")),
        res("noop.html", &["noopframe"], TextHtml, text("<!DOCTYPE html><html><head></head><body></body></html>")),
        res("noop.css", &["noopcss"], TextCss, text("")),
        res("noop.json", &["noopjson"], ApplicationJson, text("{}")),
        res("1x1.gif", &["1x1-transparent.gif", "abp-resource:1x1-transparent-gif"], ImageGif, GIF_1X1.into()),
        res("2x2.png", &["2x2-transparent.png", "abp-resource:2x2-transparent-png"], ImagePng, PNG_1X1.into()),
        res("3x2.png", &["3x2-transparent.png", "abp-resource:3x2-transparent-png"], ImagePng, PNG_1X1.into()),
        res("32x32.png", &["32x32-transparent.png", "abp-resource:32x32-transparent-png"], ImagePng, PNG_1X1.into()),
        res("noop-0.1s.mp3", &["noopmp3-0.1s", "abp-resource:blank-mp3"], AudioMp3, STANDARD.encode(silent_mp3())),
        res("noop-vast2.0.xml", &["noopvast-2.0"], TextXml, text(r#"<?xml version="1.0" encoding="UTF-8"?><VAST version="2.0"></VAST>"#)),
        res("noop-vast3.0.xml", &["noopvast-3.0"], TextXml, text(r#"<?xml version="1.0" encoding="UTF-8"?><VAST version="3.0"></VAST>"#)),
        res("noop-vast4.0.xml", &["noopvast-4.0"], TextXml, text(r#"<?xml version="1.0" encoding="UTF-8"?><VAST version="4.0"></VAST>"#)),
        res("noop-vmap1.0.xml", &["noopvmap-1.0"], TextXml, text(r#"<?xml version="1.0" encoding="UTF-8"?><vmap:VMAP xmlns:vmap="http://www.iab.net/videosuite/vmap" version="1.0"></vmap:VMAP>"#)),
        res("google-ima.js", &["google-ima3"], ApplicationJavascript, text(IMA_JS)),
        res("googletagservices_gpt.js", &["googletagservices.com/gpt.js", "googletagservices-gpt"], ApplicationJavascript, text(GPT_JS)),
        res("google-analytics_analytics.js", &["google-analytics.com/analytics.js", "googleanalytics_analytics.js", "google-analytics.com/ga.js", "google-analytics_ga.js"], ApplicationJavascript, text(&ga_js())),
        res("googletagmanager_gtm.js", &["googletagmanager.com/gtm.js", "googletagmanager-gtm"], ApplicationJavascript, text(&gtm_js())),
        res("googlesyndication_adsbygoogle.js", &["googlesyndication.com/adsbygoogle.js", "googlesyndication-adsbygoogle"], ApplicationJavascript, text(ADSBYGOOGLE_JS)),
        res("amazon_apstag.js", &["amazon-apstag"], ApplicationJavascript, text(APSTAG_JS)),
        res("fingerprint2.js", &[], ApplicationJavascript, text(FINGERPRINT2_JS)),
        res("prebid-ads.js", &[], ApplicationJavascript, text("(function(){window.canRunAds=true;window.isAdBlockActive=false;})();")),
        res("fuckadblock.js-3.2.0", &["fuckadblock.js-3.2.0.js"], ApplicationJavascript, text(FAB_JS)),
        res("nobab2.js", &[], ApplicationJavascript, text(BAB2_JS)),
    ]
}

/// Все встроенные «заглушки» JS — для проверки синтаксиса в тестах.
#[cfg(test)]
pub fn scripts_for_test() -> Vec<(&'static str, String)> {
    vec![
        ("google-ima.js", IMA_JS.to_string()),
        ("gpt", GPT_JS.to_string()),
        ("ga", ga_js()),
        ("gtm", gtm_js()),
        ("adsbygoogle", ADSBYGOOGLE_JS.to_string()),
        ("apstag", APSTAG_JS.to_string()),
        ("fingerprint2", FINGERPRINT2_JS.to_string()),
        ("fab", FAB_JS.to_string()),
        ("bab2", BAB2_JS.to_string()),
    ]
}
