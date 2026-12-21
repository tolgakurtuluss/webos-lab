// webOS Lab: runs the JavaScript services bundled with an app in Node.js.
// It stands in for the TV's service runtime and gives the services a
// `webos-service` module whose calls go through webOS Lab's simulated Luna bus.
//
// Environment: WEBOS_LAB_URL, WEBOS_LAB_TOKEN, WEBOS_LAB_SERVICES (JSON list of
// {id, dir}). Prints "WEBOS_LAB_HOST_PORT <port>" once it listens.
'use strict';
var http = require('http');
var path = require('path');
var fs = require('fs');
var Module = require('module');

var LAB = process.env.WEBOS_LAB_URL;
var TOKEN = process.env.WEBOS_LAB_TOKEN;
var SERVICES = JSON.parse(process.env.WEBOS_LAB_SERVICES || '[]');

function post(route, body, cb) {
  var data = JSON.stringify(body);
  var u = new URL(LAB + '/__webos_lab/' + route);
  var req = http.request({ method: 'POST', hostname: u.hostname, port: u.port, path: u.pathname,
    headers: { 'Content-Type': 'text/plain', 'Content-Length': Buffer.byteLength(data) } }, function (res) {
    var chunks = [];
    res.on('data', function (c) { chunks.push(c); });
    res.on('end', function () {
      var json = null;
      try { json = JSON.parse(Buffer.concat(chunks).toString('utf8')); } catch (e) { /* empty */ }
      if (cb) cb(null, json);
    });
  });
  req.on('error', function (e) { if (cb) cb(e); });
  req.end(data);
}

// ------------------------------------------------------------ webos-service
var registry = {};     // serviceId -> { method -> {handler, cancel} }
var open = {};         // bridge -> message (for cancel)
var callSeq = 0;

function Message(serviceId, method, payload, bridge) {
  this.payload = payload || {};
  this.method = method;
  this.category = '/';
  this.isSubscription = !!(payload && payload.subscribe);
  this.uniqueToken = bridge;
  this.sender = 'webos-lab';
  this.senderId = 'webos-lab';
  this._bridge = bridge;
  this._service = serviceId;
}
Message.prototype.respond = function (response) {
  var r = response && typeof response === 'object' ? response : { returnValue: true };
  if (r.returnValue === undefined) r.returnValue = true;
  post('service-response', { token: TOKEN, bridge: this._bridge, service: this._service, method: this.method, response: r });
};
Message.prototype.cancel = function () {};

function Subscription(uri, params) {
  this._handlers = {};
  var self = this;
  setImmediate(function () {
    callLuna(uri, params, function (r) { self.emit('response', { payload: r }); });
  });
}
Subscription.prototype.on = function (ev, fn) { (this._handlers[ev] = this._handlers[ev] || []).push(fn); return this; };
Subscription.prototype.addListener = Subscription.prototype.on;
Subscription.prototype.emit = function (ev, arg) { (this._handlers[ev] || []).forEach(function (fn) { try { fn(arg); } catch (e) { console.error(e); } }); };
Subscription.prototype.cancel = function () {};

function callLuna(uri, params, cb) {
  post('luna', { token: TOKEN, bridge: 'service-' + (++callSeq), uri: uri, params: params || {}, fromService: true }, function (err, json) {
    var responses = (json && json.responses) || [{ returnValue: false, errorText: err ? err.message : 'no answer' }];
    responses.forEach(function (r) { cb(r); });
  });
}

function makeServiceModule() {
  function Service(busId) {
    if (!(this instanceof Service)) return new Service(busId);
    this.busId = busId;
    registry[busId] = registry[busId] || {};
    var self = this;
    this.activityManager = {
      create: function (name, cb) { if (cb) setImmediate(function () { cb({ name: name, id: 1 }); }); return { name: name }; },
      complete: function (a, cb) { if (cb) setImmediate(cb); },
      adopt: function (a, cb) { if (cb) setImmediate(cb); },
      idleTimeout: 5
    };
    this.register = function (method, handler, cancel) {
      var name = String(method).replace(/^\//, '');
      registry[busId][name] = { handler: handler, cancel: cancel };
      return { on: function (ev, fn) { if (ev === 'request') registry[busId][name].handler = fn; else if (ev === 'cancel') registry[busId][name].cancel = fn; return this; } };
    };
    this.call = function (uri, params, cb) {
      callLuna(uri, params, function (r) { if (cb) cb({ payload: r }); });
    };
    this.subscribe = function (uri, params) { return new Subscription(uri, params); };
    void self;
  }
  return Service;
}

// ------------------------------------------------------------ guard
// On a TV these services run in a jail. Here they would run with your own
// rights on your computer, so starting programs and signalling processes is
// blocked unless WEBOS_LAB_ALLOW_EXEC=1. Blocked calls fail like a missing
// program would, and each one is logged.
var cp = require('child_process');
var EventEmitter = require('events');
var allowExec = process.env.WEBOS_LAB_ALLOW_EXEC === '1';
function describe(args) {
  return Array.prototype.slice.call(args).filter(function (a) { return typeof a === 'string' || Array.isArray(a); })
    .map(function (a) { return Array.isArray(a) ? a.join(' ') : a; }).join(' ').slice(0, 300);
}
function blockedError(what) {
  var e = new Error('webOS Lab blocked starting a program: ' + what);
  e.code = 'EACCES';
  return e;
}
function report(what) {
  console.log('[webos-lab] blocked: the service tried to run "' + what + '" (set WEBOS_LAB_ALLOW_EXEC=1 to allow; native ARM programs cannot run on a PC anyway)');
}
function fakeChild(err) {
  var c = new EventEmitter();
  c.pid = undefined;
  c.stdout = new EventEmitter(); c.stderr = new EventEmitter();
  c.stdin = { write: function () {}, end: function () {} };
  c.kill = function () { return false; };
  c.unref = function () {};
  setImmediate(function () { if (c.listenerCount('error')) c.emit('error', err); c.emit('exit', -1); c.emit('close', -1); });
  return c;
}
if (!allowExec) {
  ['exec', 'execFile'].forEach(function (name) {
    cp[name] = function () {
      var what = describe(arguments); report(what);
      var cb = arguments[arguments.length - 1];
      var err = blockedError(what);
      if (typeof cb === 'function') setImmediate(function () { cb(err, '', ''); });
      return fakeChild(err);
    };
  });
  ['spawn', 'fork'].forEach(function (name) {
    cp[name] = function () { var what = describe(arguments); report(what); return fakeChild(blockedError(what)); };
  });
  ['execSync', 'execFileSync', 'spawnSync'].forEach(function (name) {
    cp[name] = function () { var what = describe(arguments); report(what); throw blockedError(what); };
  });
  var realKill = process.kill;
  process.kill = function (pid, sig) {
    if (sig === 0) return realKill.call(process, pid, 0);
    console.log('[webos-lab] blocked: the service tried to signal process ' + pid);
    var e = new Error('kill ESRCH'); e.code = 'ESRCH'; throw e;
  };
}

var serviceModule = makeServiceModule();
var origLoad = Module._load;
Module._load = function (request, parent, isMain) {
  if (request === 'webos-service' || request === 'palmbus') return serviceModule;
  return origLoad.apply(this, arguments);
};

// ------------------------------------------------------------ load services
var loaded = [];
SERVICES.forEach(function (s) {
  var main = 'index.js';
  try {
    var pkg = JSON.parse(fs.readFileSync(path.join(s.dir, 'package.json'), 'utf8'));
    if (pkg.main) main = pkg.main;
  } catch (e) { /* no package.json */ }
  var file = path.resolve(s.dir, main);
  if (!fs.existsSync(file) && fs.existsSync(file + '.js')) file += '.js';
  try {
    require(file);
    loaded.push(s.id);
    console.log('[webos-lab] started service ' + s.id + ' (' + path.relative(s.dir, file) + ')');
  } catch (e) {
    console.error('[webos-lab] service ' + s.id + ' failed to start: ' + (e && e.stack || e));
  }
});

process.on('uncaughtException', function (e) { console.error('[webos-lab] uncaught exception in service: ' + (e && e.stack || e)); });
process.on('unhandledRejection', function (e) { console.error('[webos-lab] unhandled rejection in service: ' + (e && e.stack || e)); });

// ------------------------------------------------------------ host server
var server = http.createServer(function (req, res) {
  var chunks = [];
  req.on('data', function (c) { chunks.push(c); });
  req.on('end', function () {
    var body = {};
    try { body = JSON.parse(Buffer.concat(chunks).toString('utf8') || '{}'); } catch (e) { /* empty */ }
    var reply = { ok: true };
    if (req.url === '/call') {
      var svc = registry[body.service] || {};
      var entry = svc[body.method];
      if (!entry || !entry.handler) {
        reply = { ok: false, error: 'Unknown method "' + body.method + '" for category "/"' };
      } else {
        var msg = new Message(body.service, body.method, body.payload, body.bridge);
        if (msg.isSubscription) open[body.bridge] = { msg: msg, entry: entry };
        try { entry.handler(msg); } catch (e) {
          console.error('[webos-lab] ' + body.service + '/' + body.method + ' threw: ' + (e && e.stack || e));
          reply = { ok: false, error: 'service threw: ' + (e && e.message || e) };
        }
      }
    } else if (req.url === '/cancel') {
      var o = open[body.bridge];
      delete open[body.bridge];
      if (o && o.entry.cancel) { try { o.entry.cancel(o.msg); } catch (e) { console.error(e); } }
    } else if (req.url === '/methods') {
      var list = {};
      Object.keys(registry).forEach(function (k) { list[k] = Object.keys(registry[k]); });
      reply = { services: list };
    }
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify(reply));
  });
});
server.listen(0, '127.0.0.1', function () {
  console.log('WEBOS_LAB_HOST_PORT ' + server.address().port);
});
