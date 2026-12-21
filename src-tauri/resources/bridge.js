/* webOS Lab bridge. Injected into every page of the app under test.
 * Written in ES5 on purpose: it has to run on Chromium 38 (webOS TV 3.x).
 * It provides PalmSystem / webOSSystem / PalmServiceBridge, captures console
 * output, errors and network requests, and maps keyboard keys to remote keys.
 */
(function () {
  'use strict';
  var cfg = window.__WEBOS_LAB__ || {};
  var BASE = '/__webos_lab/';
  var token = cfg.token || '';

  // ---------------------------------------------------------------- transport
  var nativeXHR = window.XMLHttpRequest;
  function post(path, body, cb) {
    var x = new nativeXHR();
    x.__labInternal = true;
    x.open('POST', BASE + path, true);
    x.setRequestHeader('Content-Type', 'text/plain');
    x.onreadystatechange = function () {
      if (x.readyState === 4 && cb) {
        var data = null;
        try { data = JSON.parse(x.responseText); } catch (e) {}
        cb(x.status, data);
      }
    };
    body.token = token;
    x.send(JSON.stringify(body));
  }

  // ---------------------------------------------------------------- logging
  var queue = [];
  var flushTimer = null;
  function safe(v) {
    if (v === undefined) return 'undefined';
    if (v === null) return 'null';
    if (v instanceof Error) return (v.name || 'Error') + ': ' + v.message + (v.stack ? '\n' + v.stack : '');
    if (typeof v === 'object') {
      try { return JSON.stringify(v); } catch (e) { return String(v); }
    }
    return String(v);
  }
  function log(level, source, message, data) {
    queue.push({ level: level, source: source, message: message, data: data || null });
    if (!flushTimer) {
      flushTimer = setTimeout(function () {
        flushTimer = null;
        var batch = queue;
        queue = [];
        post('log', { entries: batch });
      }, 120);
    }
  }
  var levels = { log: 'info', info: 'info', warn: 'warn', error: 'error', debug: 'debug' };
  var origConsole = {};
  Object.keys(levels).forEach(function (name) {
    var orig = window.console && window.console[name];
    origConsole[name] = orig;
    if (!window.console) return;
    window.console[name] = function () {
      var parts = [];
      for (var i = 0; i < arguments.length; i++) parts.push(safe(arguments[i]));
      log(levels[name], 'console', parts.join(' '));
      if (orig) { try { orig.apply(window.console, arguments); } catch (e) {} }
    };
  });
  var TEST_PATTERN = 'data:image/svg+xml,' + encodeURIComponent(
    '<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080">' +
    '<rect width="274" height="760" fill="#c0c0c0"/><rect x="274" width="274" height="760" fill="#c0c000"/>' +
    '<rect x="548" width="274" height="760" fill="#00c0c0"/><rect x="822" width="274" height="760" fill="#00c000"/>' +
    '<rect x="1096" width="274" height="760" fill="#c000c0"/><rect x="1370" width="274" height="760" fill="#c00000"/>' +
    '<rect x="1644" width="276" height="760" fill="#0000c0"/><rect y="760" width="1920" height="320" fill="#111"/>' +
    '<text x="960" y="940" fill="#fff" font-family="sans-serif" font-size="56" text-anchor="middle">TV input (webOS Lab test pattern)</text></svg>');
  window.addEventListener('error', function (ev) {
    if (ev && ev.target && ev.target !== window && (ev.target.src || ev.target.href)) {
      var src = String(ev.target.src || ev.target.href);
      var media = ev.target.tagName === 'SOURCE' ? ev.target.parentNode : ev.target;
      if (/^ext:\/\//.test(src) && media && media.tagName === 'VIDEO') {
        // HDMI and tuner inputs exist only on a TV: show colour bars instead.
        media.poster = TEST_PATTERN;
        media.style.background = '#000';
        log('warn', 'system', 'TV input ' + src + ' is not available on a PC; showing a test pattern in its place');
        return;
      }
      log('error', 'network', 'failed to load ' + src);
      return;
    }
    var where = ev.filename ? ' (' + ev.filename + ':' + ev.lineno + ':' + ev.colno + ')' : '';
    var text = ev.message || 'error';
    if (text.indexOf('Uncaught') !== 0) text = 'Uncaught ' + text;
    log('error', 'console', text + where, ev.error && ev.error.stack ? { stack: ev.error.stack } : null);
  }, true);
  window.addEventListener('unhandledrejection', function (ev) {
    log('error', 'console', 'Unhandled promise rejection: ' + safe(ev.reason));
  });

  // ---------------------------------------------------------------- network
  var proto = nativeXHR.prototype;
  var origOpen = proto.open;
  var origSend = proto.send;
  proto.open = function (method, url) {
    this.__labMethod = method;
    this.__labUrl = url;
    return origOpen.apply(this, arguments);
  };
  proto.send = function () {
    var self = this;
    if (!self.__labInternal && String(self.__labUrl || '').indexOf(BASE) === -1) {
      var started = Date.now();
      self.addEventListener('loadend', function () {
        log(self.status >= 400 || self.status === 0 ? 'warn' : 'debug', 'network',
          'XHR ' + self.__labMethod + ' ' + self.__labUrl + ' → ' + self.status + ' (' + (Date.now() - started) + ' ms)');
      });
    }
    return origSend.apply(this, arguments);
  };
  if (window.fetch) {
    var origFetch = window.fetch;
    window.fetch = function (input, init) {
      var url = typeof input === 'string' ? input : (input && input.url);
      var method = (init && init.method) || (input && input.method) || 'GET';
      var started = Date.now();
      return origFetch.apply(this, arguments).then(function (res) {
        log(res.status >= 400 ? 'warn' : 'debug', 'network', 'fetch ' + method + ' ' + url + ' → ' + res.status + ' (' + (Date.now() - started) + ' ms)');
        return res;
      }, function (err) {
        log('warn', 'network', 'fetch ' + method + ' ' + url + ' failed: ' + safe(err));
        throw err;
      });
    };
  }

  // ---------------------------------------------------------------- Luna bridge
  var bridges = {};
  var bridgeSeq = 0;
  function PalmServiceBridge() {
    this.__id = 'b' + (++bridgeSeq) + '-' + Math.floor(Math.random() * 1e6);
    this.onservicecallback = null;
    bridges[this.__id] = this;
  }
  PalmServiceBridge.prototype.call = function (uri, params) {
    var self = this;
    var parsed = params;
    if (typeof params === 'string') {
      try { parsed = JSON.parse(params || '{}'); } catch (e) { parsed = {}; }
    }
    post('luna', { bridge: self.__id, uri: uri, params: parsed || {} }, function (status, data) {
      var responses = (data && data.responses) || [{ returnValue: false, errorCode: -1, errorText: 'webOS Lab: bridge error ' + status }];
      for (var i = 0; i < responses.length; i++) deliver(self, responses[i]);
    });
  };
  PalmServiceBridge.prototype.cancel = function () {
    post('cancel', { bridge: this.__id });
    delete bridges[this.__id];
  };
  function deliver(bridge, response) {
    if (typeof bridge.onservicecallback === 'function') {
      try { bridge.onservicecallback(JSON.stringify(response)); } catch (e) {
        log('error', 'console', 'Exception in Luna callback: ' + safe(e));
      }
    }
  }
  window.PalmServiceBridge = PalmServiceBridge;

  // ---------------------------------------------------------------- PalmSystem
  var deviceInfo = JSON.stringify(cfg.deviceInfo || {});
  var launchParams = JSON.stringify(cfg.launchParams || {});
  var palm = {
    identifier: cfg.appId + ' 0',
    launchParams: launchParams,
    deviceInfo: deviceInfo,
    country: '{"country":"TUR","smartServiceCountry":"TR"}',
    locale: 'en-US',
    localeRegion: 'US',
    timeZone: 'Etc/UTC',
    isMinimal: false,
    screenOrientation: 'landscape',
    windowOrientation: 'landscape',
    highContrast: 'off',
    activityId: 1,
    phoneRegion: '',
    activate: function () { log('debug', 'system', 'PalmSystem.activate()'); },
    deactivate: function () { log('debug', 'system', 'PalmSystem.deactivate()'); },
    stageReady: function () { log('debug', 'system', 'PalmSystem.stageReady()'); },
    platformBack: function () { log('info', 'system', 'PalmSystem.platformBack(): the app would go to the background'); },
    hide: function () { log('info', 'system', 'PalmSystem.hide()'); },
    setWindowOrientation: function () {},
    keepAlive: function () {},
    setKeepAlive: function () {},
    PmLogString: function (level, msgId, kv, freeText) {
      log(level <= 3 ? 'error' : level <= 4 ? 'warn' : 'info', 'console', '[PmLog ' + msgId + '] ' + (freeText || '') + ' ' + (kv || ''));
    },
    PmLogInfoWithClock: function (msgId, perfType, perfGroup) {
      log('debug', 'console', '[PmLog ' + msgId + '] ' + perfType + ' ' + perfGroup);
    },
    getIdentifier: function () { return cfg.appId; }
  };
  palm.close = palm.platformBack;
  window.PalmSystem = palm;
  if (cfg.hasWebOSSystem) {
    window.webOSSystem = palm;
    palm.close = function () { log('info', 'system', 'webOSSystem.close(): the app would exit'); };
  }

  // ---------------------------------------------------------------- remote keys
  var KEY_BACK = 461;
  var keyMap = {
    27: KEY_BACK,   // Escape → Back
    8: KEY_BACK,    // Backspace (outside inputs) → Back
    112: 403,       // F1 → Red
    113: 404,       // F2 → Green
    114: 405,       // F3 → Yellow
    115: 406        // F4 → Blue
  };
  function isEditable(el) {
    if (!el) return false;
    var tag = (el.tagName || '').toLowerCase();
    return tag === 'input' || tag === 'textarea' || el.isContentEditable;
  }
  function dispatchKey(code, type) {
    var target = document.activeElement || document.body || document;
    var ev = document.createEvent('Event');
    ev.initEvent(type || 'keydown', true, true);
    try { Object.defineProperty(ev, 'keyCode', { get: function () { return code; } }); } catch (e) {}
    try { Object.defineProperty(ev, 'which', { get: function () { return code; } }); } catch (e) {}
    try { Object.defineProperty(ev, 'key', { get: function () { return code === KEY_BACK ? 'GoBack' : ''; } }); } catch (e) {}
    ev.__labSynthetic = true;
    var notCancelled = target.dispatchEvent(ev);
    return notCancelled;
  }
  function pressRemote(code) {
    log('debug', 'system', 'remote key ' + code);
    var notCancelled = dispatchKey(code, 'keydown');
    dispatchKey(code, 'keyup');
    if (code === KEY_BACK && notCancelled && !(cfg.appinfo && cfg.appinfo.disableBackHistoryAPI)) {
      if (window.history.length > 1) {
        window.history.back();
      } else {
        log('info', 'system', 'Back with no history: the app would exit');
      }
    }
  }
  document.addEventListener('keydown', function (ev) {
    if (ev.__labSynthetic) return;
    var mapped = keyMap[ev.keyCode];
    if (!mapped) return;
    if (ev.keyCode === 8 && isEditable(ev.target)) return;
    ev.preventDefault();
    ev.stopPropagation();
    pressRemote(mapped);
  }, true);

  // ---------------------------------------------------------------- toast
  function toast(message) {
    var el = document.createElement('div');
    el.textContent = message;
    el.setAttribute('style', 'position:fixed;left:50%;bottom:80px;transform:translateX(-50%);-webkit-transform:translateX(-50%);' +
      'background:rgba(30,30,30,.92);color:#fff;font:28px sans-serif;padding:18px 36px;border-radius:12px;z-index:2147483647;');
    (document.body || document.documentElement).appendChild(el);
    setTimeout(function () { if (el.parentNode) el.parentNode.removeChild(el); }, 3500);
  }

  // ---------------------------------------------------------------- events from the lab
  var since = cfg.since || 0;
  function poll() {
    var x = new nativeXHR();
    x.__labInternal = true;
    x.open('GET', BASE + 'poll?since=' + since + '&token=' + encodeURIComponent(token), true);
    x.onreadystatechange = function () {
      if (x.readyState !== 4) return;
      var data = null;
      try { data = JSON.parse(x.responseText); } catch (e) {}
      if (data && data.stale) return; // a newer session took over
      if (data && data.events) {
        for (var i = 0; i < data.events.length; i++) handle(data.events[i]);
        if (typeof data.last === 'number') since = data.last;
      }
      setTimeout(poll, data ? 0 : 1000);
    };
    x.send();
  }
  function handle(ev) {
    if (ev.seq && ev.seq > since) since = ev.seq;
    switch (ev.type) {
      case 'luna':
        var b = bridges[ev.bridge];
        if (b) deliver(b, ev.response);
        break;
      case 'key':
        pressRemote(ev.keyCode);
        break;
      case 'reload':
        window.location.reload();
        break;
      case 'toast':
        toast(ev.message);
        break;
      case 'relaunch':
        palm.launchParams = JSON.stringify(ev.params || {});
        var re = document.createEvent('CustomEvent');
        re.initCustomEvent('webOSRelaunch', true, true, ev.params || {});
        document.dispatchEvent(re);
        log('info', 'system', 'webOSRelaunch dispatched');
        break;
      case 'visibility':
        log('info', 'system', 'visibility change requested: ' + ev.state);
        break;
    }
  }

  document.addEventListener('DOMContentLoaded', function () {
    var ev = document.createEvent('CustomEvent');
    ev.initCustomEvent('webOSLaunch', true, true, cfg.launchParams || {});
    document.dispatchEvent(ev);
    log('info', 'system', 'page loaded: ' + window.location.pathname + ' viewport ' + window.innerWidth + 'x' + window.innerHeight + ', ' + navigator.userAgent);
  });

  poll();
})();
