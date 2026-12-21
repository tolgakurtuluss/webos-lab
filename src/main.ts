import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open, save } from "@tauri-apps/plugin-dialog";
import { scanFiles, summarise, type FileResult, type VersionSummary } from "./compat";

// ------------------------------------------------------------------ types
interface WebosVersion {
  id: string; label: string; modelYears: string; engine: string; chromium: number | null;
  compatChrome: number; esLevel: string; platformVersion: string; acg: string; notes: string;
}
interface DeviceProfile { id: string; label: string; description: string }
interface Meta {
  versions: WebosVersion[]; deviceProfiles: DeviceProfile[]; os: string; arch: string;
  dataDir: string; serverPort: number; appVersion: string;
}
interface LintItem { level: string; message: string; fromVersion: string | null }
interface AppEntry { id: string; title: string; version: string; appType: string; main: string; dir: string; appinfo: any; lint: LintItem[] }
interface ElfReport { path: string; arch: string; bits: number; kind: string; interpreter: string | null; needed: string[]; likelyBundled: string[]; warnings: string[] }
interface PackageInfo {
  source: string; control: Record<string, string>; root: string; apps: AppEntry[];
  services: { id: string; dir: string; kind: string }[]; binaries: ElfReport[]; fileCount: number; totalBytes: number;
}
interface EngineStatus {
  versionId: string; chromium: number | null; supported: boolean; reason: string | null;
  platform: string | null; executable: string | null; custom: boolean; warnings: string[];
}
interface LogEntry {
  id: number; ts: number; level: string; source: string; message: string;
  version: string; profile: string; appId: string; data?: any;
}
type Decision = "allow" | "deny" | "missing";
interface Rule { pattern: string; retail: Decision; devmode: Decision; root: Decision; note: string }

// ------------------------------------------------------------------ state
const st = {
  meta: null as Meta | null,
  pkg: null as PackageInfo | null,
  appId: "",
  versionId: "5",
  profile: "devmode",
  running: false,
  logs: [] as LogEntry[],
  levels: new Set(["info", "warn", "error"]),
  sources: new Set(["console", "luna", "service", "network", "system", "engine", "lint"]),
  logVersion: "",
  logProfile: "",
  search: "",
  tab: "logs",
  engines: {} as Record<string, EngineStatus>,
  progress: {} as Record<string, { done: number; total: number; stage: string }>,
  scan: null as { results: FileResult[]; summaries: VersionSummary[]; selected: string } | null,
  rules: [] as Rule[],
  expanded: new Set<number>(),
};
const MAX_LOGS = 10000;

// ------------------------------------------------------------------ dom helpers
type Child = Node | string | null | undefined | false;
function h<K extends keyof HTMLElementTagNameMap>(tag: K, attrs: Record<string, any> = {}, ...children: Child[]): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k.startsWith("on") && typeof v === "function") el.addEventListener(k.slice(2).toLowerCase(), v);
    else if (k === "class") el.className = v;
    else if (k === "value") (el as any).value = v;
    else if (k === "checked" || k === "disabled" || k === "selected") (el as any)[k] = !!v;
    else el.setAttribute(k, String(v));
  }
  for (const c of children) if (c !== null && c !== undefined && c !== false) el.append(c);
  return el;
}
const $ = (id: string) => document.getElementById(id)!;
function clear(el: Element) { while (el.firstChild) el.removeChild(el.firstChild); }
function toast(msg: string, isErr = false) {
  const t = h("div", { class: "toast" + (isErr ? " err" : "") }, msg);
  document.body.append(t);
  setTimeout(() => t.remove(), isErr ? 7000 : 3500);
}
async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try { return await invoke<T>(cmd, args); } catch (e) { toast(String(e), true); throw e; }
}
const version = (id = st.versionId) => st.meta!.versions.find((v) => v.id === id)!;
const currentApp = () => st.pkg?.apps.find((a) => a.id === st.appId);
const fmtBytes = (n: number) => n > 1e6 ? (n / 1e6).toFixed(1) + " MB" : n > 1e3 ? (n / 1e3).toFixed(0) + " KB" : n + " B";
const fmtTime = (ts: number) => { const d = new Date(ts); return d.toLocaleTimeString([], { hour12: false }) + "." + String(d.getMilliseconds()).padStart(3, "0"); };

// ------------------------------------------------------------------ layout
function layout() {
  const app = $("app");
  app.append(
    h("header", {},
      h("div", { class: "logo" }),
      h("h1", {}, "webOS Lab"),
      h("span", { class: "sub", id: "hostinfo" }),
      h("div", { class: "spacer" }),
      h("span", { class: "sub" }, "Test webOS TV apps per version, profile and permission set"),
    ),
    h("main", {},
      h("aside", { id: "side" }),
      h("section", { class: "work" },
        h("div", { class: "runbar", id: "runbar" }),
        h("nav", { class: "tabs", id: "tabs" }),
        h("div", { class: "tabpanes", id: "panes" }),
      ),
    ),
  );
}

// ------------------------------------------------------------------ side: package
function renderSide() {
  const side = $("side");
  clear(side);
  const drop = h("div", { class: "drop", id: "drop" },
    h("div", {}, "Drop an .ipk or an app folder here"),
    h("div", { class: "row", style: "justify-content:center;margin-top:10px" },
      h("button", { class: "primary", onclick: pickIpk }, "Open .ipk"),
      h("button", { onclick: pickFolder }, "Open folder"),
    ),
  );
  side.append(h("div", { class: "card" }, h("h2", {}, "Package"), drop));

  const pkg = st.pkg;
  if (!pkg) {
    side.append(h("div", { class: "card small muted" },
      "Web apps run in the Chromium build of the selected webOS version. Native (ARM) apps can only be inspected: their architecture and libraries are listed here."));
    return;
  }
  const ctl = pkg.control;
  side.append(h("div", { class: "card" },
    h("h2", {}, "Contents"),
    h("div", { class: "kv" },
      h("div", {}, "Source"), h("div", { class: "mono" }, pkg.source),
      ctl.Package ? h("div", {}, "Package") : null, ctl.Package ? h("div", {}, ctl.Package) : null,
      ctl.Version ? h("div", {}, "Version") : null, ctl.Version ? h("div", {}, ctl.Version) : null,
      ctl.Architecture ? h("div", {}, "Architecture") : null, ctl.Architecture ? h("div", {}, ctl.Architecture) : null,
      h("div", {}, "Files"), h("div", {}, `${pkg.fileCount} (${fmtBytes(pkg.totalBytes)})`),
      h("div", {}, "Services"), h("div", {}, pkg.services.length ? pkg.services.map((s) => `${s.id} (${s.kind})`).join(", ") : "none"),
    ),
  ));

  if (pkg.apps.length > 1) {
    const sel = h("select", { onchange: (e: Event) => { st.appId = (e.target as HTMLSelectElement).value; renderSide(); renderRunbar(); } },
      ...pkg.apps.map((a) => h("option", { value: a.id, selected: a.id === st.appId }, `${a.title || a.id} (${a.id})`)));
    side.append(h("div", { class: "card" }, h("h2", {}, "App"), sel));
  }

  const app = currentApp();
  if (app) {
    const acg = app.appinfo?.requiredACG;
    side.append(h("div", { class: "card" },
      h("h2", {}, app.title || app.id),
      h("div", { class: "kv" },
        h("div", {}, "id"), h("div", { class: "mono" }, app.id),
        h("div", {}, "version"), h("div", {}, app.version),
        h("div", {}, "type"), h("div", {}, h("span", { class: "badge " + (app.appType === "web" ? "ok" : "warn") }, app.appType)),
        h("div", {}, "main"), h("div", { class: "mono" }, app.main || "—"),
        h("div", {}, "requiredACG"), h("div", { class: "mono" }, Array.isArray(acg) ? (acg.length ? acg.join(", ") : "[] (no Luna calls)") : "not declared"),
      ),
      app.lint.length
        ? h("ul", { class: "lint", style: "margin-top:10px" }, ...app.lint.map((l) =>
          h("li", { class: "lvl-" + l.level }, l.message, l.fromVersion ? h("span", { class: "muted" }, ` (webOS ${l.fromVersion}+)`) : null)))
        : h("div", { class: "small", style: "margin-top:10px;color:var(--ok)" }, "appinfo.json looks good"),
    ));
  }

  if (pkg.binaries.length) {
    side.append(h("div", { class: "card" },
      h("h2", {}, `Native binaries (${pkg.binaries.length})`),
      ...pkg.binaries.slice(0, 40).map((b) => h("details", { class: "small", style: "margin-bottom:6px" },
        h("summary", {}, h("span", { class: "mono" }, b.path), " ", h("span", { class: "badge " + (b.warnings.length ? "warn" : "ok") }, `${b.arch}, ${b.kind}`)),
        h("div", { class: "col", style: "margin:6px 0 0 12px" },
          b.interpreter ? h("div", { class: "mono muted" }, "interp: " + b.interpreter) : null,
          h("div", {}, "needs: ", h("span", { class: "mono" }, b.needed.join(", ") || "—")),
          b.likelyBundled.length ? h("div", { class: "lvl-warn" }, "not on a stock TV: ", h("span", { class: "mono" }, b.likelyBundled.join(", "))) : null,
          ...b.warnings.map((w) => h("div", { class: "lvl-warn" }, w)),
        ))),
      h("div", { class: "small muted" }, "The system library list is a heuristic, not a firmware manifest."),
    ));
  }
}

async function pickIpk() {
  const path = await open({ multiple: false, directory: false, filters: [{ name: "webOS package", extensions: ["ipk"] }] });
  if (typeof path === "string") await loadPackage(path);
}
async function pickFolder() {
  const path = await open({ multiple: false, directory: true });
  if (typeof path === "string") await loadPackage(path);
}
async function loadPackage(path: string) {
  const pkg = await call<PackageInfo>("open_package", { path });
  showPackage(pkg);
  toast(`Opened ${pkg.apps.map((a) => a.id).join(", ") || "package"}`);
}
function showPackage(pkg: PackageInfo) {
  if (st.pkg === pkg) return;
  st.pkg = pkg;
  st.appId = (pkg.apps.find((a) => a.appType === "web") || pkg.apps[0])?.id || "";
  st.scan = null;
  renderSide();
  renderRunbar();
  renderPane();
}

// ------------------------------------------------------------------ run bar
function renderRunbar() {
  const bar = $("runbar");
  clear(bar);
  const meta = st.meta!;
  const v = version();
  const eng = st.engines[v.id];
  const prog = st.progress[v.id];
  const app = currentApp();

  const versionSel = h("select", { onchange: async (e: Event) => { st.versionId = (e.target as HTMLSelectElement).value; await refreshEngine(st.versionId); renderRunbar(); } },
    ...meta.versions.map((x) => h("option", { value: x.id, selected: x.id === st.versionId }, `${x.label} · ${x.engine} (${x.modelYears})`)));
  const seg = h("div", { class: "seg" }, ...meta.deviceProfiles.map((p) =>
    h("button", { class: p.id === st.profile ? "on" : "", title: p.description, onclick: () => { st.profile = p.id; renderRunbar(); } }, p.label)));

  let engineLine: Node;
  if (!eng) engineLine = h("span", { class: "muted small" }, "checking engine…");
  else if (!eng.supported) engineLine = h("span", { class: "small lvl-warn" }, eng.reason || "not supported on this computer");
  else if (prog && prog.stage !== "done") {
    const pct = prog.total ? Math.round((prog.done / prog.total) * 100) : 0;
    engineLine = h("span", { class: "row small" }, h("span", {}, prog.stage === "resolve" ? "Finding build…" : `Downloading Chromium ${v.chromium}… ${pct}%`),
      h("div", { class: "progress" }, h("div", { style: `width:${pct}%` })));
  } else if (eng.executable) engineLine = h("span", { class: "small" }, h("span", { class: "badge ok" }, eng.custom ? "custom engine" : `Chromium ${v.chromium} ready`),
    ...eng.warnings.map((w) => h("span", { class: "lvl-warn" }, " " + w)));
  else engineLine = h("span", { class: "row small" }, h("span", { class: "muted" }, `Chromium ${v.chromium} is not downloaded (${eng.platform}).`),
    h("button", { onclick: () => downloadEngine(v.id) }, "Download engine"),
    ...eng.warnings.map((w) => h("span", { class: "lvl-warn" }, w)));

  const paramsInput = h("input", { id: "launchParams", class: "mono grow", placeholder: "launch params JSON, e.g. {\"contentTarget\":\"…\"}", value: (window as any).__lp || "" });
  paramsInput.addEventListener("input", () => { (window as any).__lp = paramsInput.value; });
  const canLaunch = !!app && app.appType === "web" && !!eng?.executable && !st.running;
  const scaleSel = h("select", { title: "TV window size", onchange: (e: Event) => call("set_scale", { scale: Number((e.target as HTMLSelectElement).value) }) },
    ...[["0.5", "960×540 window"], ["0.67", "1280×720 window"], ["1", "1920×1080 window"]].map(([val, label]) => h("option", { value: val }, label)));

  bar.append(
    h("div", { class: "row" },
      h("label", { class: "muted small" }, "webOS"), versionSel,
      h("label", { class: "muted small" }, "TV"), seg,
      scaleSel,
      h("div", { class: "grow" }),
      h("button", { class: "primary", disabled: !canLaunch, onclick: launch }, "▶ Launch"),
      h("button", { disabled: !st.running, onclick: () => call("reload") }, "Reload"),
      h("button", { disabled: !st.running, onclick: () => call("open_devtools") }, "DevTools"),
      h("button", { class: "danger", disabled: !st.running, onclick: stop }, "Stop"),
    ),
    h("div", { class: "row" }, engineLine, v.notes ? h("span", { class: "muted small" }, "· " + v.notes) : null),
    h("div", { class: "row" },
      h("div", { class: "remote" },
        h("span", { class: "muted small" }, "Remote"),
        ...[["◀", 37], ["▲", 38], ["▼", 40], ["▶", 39], ["OK", 13], ["Back", 461]].map(([l, k]) => remoteBtn(String(l), Number(k))),
        remoteBtn("●", 403, "red"), remoteBtn("●", 404, "green"), remoteBtn("●", 405, "yellow"), remoteBtn("●", 406, "blue"),
        h("button", { disabled: !st.running, title: "Send webOSRelaunch with the launch params", onclick: () => call("relaunch", { params: parseParams() }) }, "Relaunch"),
      ),
      paramsInput,
    ),
    h("div", { class: "muted small" }, "In the TV window: Esc/Backspace = Back, F1–F4 = colour keys, arrows and Enter work as on the remote."),
  );
}
function remoteBtn(label: string, code: number, cls = "") {
  return h("button", { class: cls, disabled: !st.running, title: `keyCode ${code}`, onclick: () => call("send_key", { keyCode: code }) }, label);
}
function parseParams(): any {
  const raw = ((window as any).__lp || "").trim();
  if (!raw) return {};
  try { return JSON.parse(raw); } catch { toast("Launch params are not valid JSON", true); throw new Error("bad json"); }
}
async function launch() {
  const params = parseParams();
  await call("launch", { appId: st.appId, versionId: st.versionId, profile: st.profile, launchParams: params });
  st.running = true;
  renderRunbar();
}
async function stop() {
  await call("stop");
  st.running = false;
  renderRunbar();
}
async function refreshEngine(id: string) {
  st.engines[id] = await call<EngineStatus>("engine_status", { versionId: id });
}
async function downloadEngine(id: string) {
  st.progress[id] = { done: 0, total: 0, stage: "resolve" };
  renderRunbar();
  try {
    await call("download_engine", { versionId: id });
  } finally {
    delete st.progress[id];
    await refreshEngine(id);
    renderRunbar();
    if (st.tab === "engines") renderPane();
  }
}

// ------------------------------------------------------------------ tabs
const TABS: [string, string][] = [
  ["logs", "Logs"], ["luna", "Luna calls"], ["compat", "Compatibility"], ["perms", "Permissions"], ["mocks", "Mocks"], ["engines", "Engines"],
];
function renderTabs() {
  const tabs = $("tabs");
  clear(tabs);
  for (const [id, label] of TABS) {
    tabs.append(h("button", { class: st.tab === id ? "on" : "", onclick: () => { st.tab = id; renderTabs(); renderPane(); } }, label));
  }
}
function renderPane() {
  const panes = $("panes");
  clear(panes);
  const pane = h("div", { class: "pane", id: "pane" });
  panes.append(pane);
  ({ logs: paneLogs, luna: paneLuna, compat: paneCompat, perms: panePerms, mocks: paneMocks, engines: paneEngines } as Record<string, (p: HTMLElement) => void>)[st.tab](pane);
}

// ------------------------------------------------------------------ logs
function filteredLogs(onlyLuna = false): LogEntry[] {
  const q = st.search.toLowerCase();
  return st.logs.filter((l) =>
    (onlyLuna ? l.source === "luna" : st.levels.has(l.level) && st.sources.has(l.source)) &&
    (!st.logVersion || l.version === st.logVersion) &&
    (!st.logProfile || l.profile === st.logProfile) &&
    (!q || l.message.toLowerCase().includes(q) || l.appId.toLowerCase().includes(q)));
}
function logFilters(onlyLuna: boolean) {
  const versions = [...new Set(st.logs.map((l) => l.version).filter(Boolean))];
  const chip = (set: Set<string>, key: string, cls = "") => h("span", {
    class: "chip " + (set.has(key) ? "" : "off") + " " + cls,
    onclick: () => { set.has(key) ? set.delete(key) : set.add(key); renderPane(); },
  }, key);
  const search = h("input", { placeholder: "Search…", value: st.search, class: "grow", style: "max-width:260px" });
  search.addEventListener("input", () => { st.search = search.value; scheduleLogRender(); });
  return h("div", { class: "filters" },
    ...(onlyLuna ? [] : [
      ...["debug", "info", "warn", "error"].map((l) => chip(st.levels, l, "lvl-" + l)),
      h("span", { class: "muted" }, "|"),
      ...["console", "luna", "service", "network", "system", "engine", "lint"].map((s) => chip(st.sources, s)),
    ]),
    h("select", { onchange: (e: Event) => { st.logVersion = (e.target as HTMLSelectElement).value; renderPane(); } },
      h("option", { value: "" }, "All versions"),
      ...versions.map((v) => h("option", { value: v, selected: v === st.logVersion }, version(v)?.label || v))),
    h("select", { onchange: (e: Event) => { st.logProfile = (e.target as HTMLSelectElement).value; renderPane(); } },
      h("option", { value: "" }, "All profiles"),
      ...st.meta!.deviceProfiles.map((p) => h("option", { value: p.id, selected: p.id === st.logProfile }, p.label))),
    search,
    h("div", { class: "grow" }),
    h("button", { onclick: exportLogs }, "Export"),
    h("button", { onclick: () => { st.logs = []; st.expanded.clear(); renderPane(); } }, "Clear"),
  );
}
function paneLogs(pane: HTMLElement) {
  pane.append(logFilters(false), h("table", {}, h("thead", {}, h("tr", {},
    h("th", { style: "width:96px" }, "Time"), h("th", { style: "width:56px" }, "Level"), h("th", { style: "width:70px" }, "Source"),
    h("th", { style: "width:70px" }, "webOS"), h("th", {}, "Message"))), h("tbody", { id: "logbody" })));
  fillLogRows(false);
}
function paneLuna(pane: HTMLElement) {
  pane.append(logFilters(true), h("table", {}, h("thead", {}, h("tr", {},
    h("th", { style: "width:96px" }, "Time"), h("th", { style: "width:70px" }, "webOS"), h("th", { style: "width:80px" }, "Profile"),
    h("th", {}, "Call (click for request and responses)"))), h("tbody", { id: "logbody" })));
  fillLogRows(true);
}
function fillLogRows(onlyLuna: boolean) {
  const body = document.getElementById("logbody");
  if (!body) return;
  clear(body);
  const rows = filteredLogs(onlyLuna).slice(-1500);
  if (!rows.length) {
    body.append(h("tr", {}, h("td", { colspan: 5, class: "empty" }, st.logs.length ? "No entries match the filters." : "Logs appear here once you open a package or launch an app.")));
    return;
  }
  const frag = document.createDocumentFragment();
  for (const l of rows) {
    const open = st.expanded.has(l.id);
    const msg = h("td", { class: "logmsg mono " + (onlyLuna ? "lvl-" + l.level : "") }, l.message,
      open && l.data ? h("pre", { class: "json" }, JSON.stringify(l.data, null, 2)) : null);
    const tr = onlyLuna
      ? h("tr", { class: "clickable" }, h("td", { class: "mono muted" }, fmtTime(l.ts)), h("td", {}, l.version), h("td", {}, l.profile), msg)
      : h("tr", { class: l.data ? "clickable" : "" }, h("td", { class: "mono muted" }, fmtTime(l.ts)), h("td", { class: "lvl-" + l.level }, l.level),
        h("td", {}, l.source), h("td", {}, l.version), msg);
    if (l.data) tr.addEventListener("click", (ev) => {
      if ((ev.target as HTMLElement).closest("pre")) return;
      st.expanded.has(l.id) ? st.expanded.delete(l.id) : st.expanded.add(l.id);
      fillLogRows(onlyLuna);
    });
    frag.append(tr);
  }
  body.append(frag);
  const pane = document.getElementById("pane");
  if (pane && pane.scrollHeight - pane.scrollTop - pane.clientHeight < 200) pane.scrollTop = pane.scrollHeight;
}
let logTimer = 0;
function scheduleLogRender() {
  if (logTimer) return;
  logTimer = window.setTimeout(() => {
    logTimer = 0;
    if (st.tab === "logs") fillLogRows(false);
    if (st.tab === "luna") fillLogRows(true);
  }, 150);
}
async function exportLogs() {
  const path = await save({ defaultPath: `webos-lab-logs-${Date.now()}.json`, filters: [{ name: "JSON", extensions: ["json"] }, { name: "Text", extensions: ["log", "txt"] }] });
  if (!path) return;
  const rows = filteredLogs(st.tab === "luna");
  const contents = /\.json$/i.test(path)
    ? JSON.stringify(rows, null, 2)
    : rows.map((l) => `${new Date(l.ts).toISOString()} ${l.level.toUpperCase().padEnd(5)} [${l.source}] [webOS ${l.version || "-"}/${l.profile || "-"}] ${l.message}`).join("\n");
  await call("write_text_file", { path, contents });
  toast(`Saved ${rows.length} entries`);
}

// ------------------------------------------------------------------ compatibility
async function runScan() {
  const app = currentApp();
  if (!app) return;
  const files = await call<{ path: string; content: string }[]>("get_scripts", { appId: app.id });
  const results = scanFiles(files);
  const summaries = st.meta!.versions.map((v) => summarise(results, v.id, v.compatChrome));
  st.scan = { results, summaries, selected: st.versionId };
  renderPane();
}
function paneCompat(pane: HTMLElement) {
  const app = currentApp();
  pane.append(h("div", { class: "row" },
    h("button", { class: "primary", disabled: !app, onclick: runScan }, st.scan ? "Scan again" : "Scan the app"),
    h("span", { class: "muted small" }, "Parses every .js file and inline script, then checks each feature against the engine of every webOS version. Syntax checks are exact; API checks are name-based hints."),
  ));
  if (!app) { pane.append(h("div", { class: "empty" }, "Open a package first.")); return; }
  if (!st.scan) return;
  const { results, summaries } = st.scan;
  const parseErrors = results.filter((r) => r.parseError);
  pane.append(h("div", { class: "small muted" }, `${results.length} script(s) scanned.`));
  pane.append(h("table", { class: "matrix" },
    h("thead", {}, h("tr", {}, h("th", {}, "webOS"), h("th", {}, "Engine"), h("th", {}, "Syntax ES level"), h("th", {}, "Syntax problems"), h("th", {}, "Possible API gaps"), h("th", {}, "Result"))),
    h("tbody", {}, ...summaries.map((s) => {
      const v = version(s.versionId);
      const result = s.syntaxIssues ? h("span", { class: "badge err" }, "will break") : s.apiIssues ? h("span", { class: "badge warn" }, "check APIs") : h("span", { class: "badge ok" }, "looks fine");
      return h("tr", { class: "clickable", style: s.versionId === st.scan!.selected ? "outline:1px solid var(--accent)" : "", onclick: () => { st.scan!.selected = s.versionId; renderPane(); } },
        h("td", {}, v.label), h("td", {}, v.engine), h("td", {}, v.esLevel), h("td", { class: "num" }, String(s.syntaxIssues)), h("td", { class: "num" }, String(s.apiIssues)), h("td", {}, result));
    })),
  ));
  if (parseErrors.length) {
    pane.append(h("div", { class: "card" }, h("h2", {}, "Could not parse"),
      ...parseErrors.map((r) => h("div", { class: "mono small lvl-error" }, `${r.file}: ${r.parseError}`))));
  }
  const sel = summaries.find((s) => s.versionId === st.scan!.selected)!;
  const v = version(sel.versionId);
  pane.append(h("div", { class: "card" },
    h("h2", {}, `${v.label} (${v.engine}) details`),
    sel.features.length
      ? h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, "Feature"), h("th", {}, "Needs"), h("th", {}, "Kind"), h("th", {}, "Uses"), h("th", {}, "Where"))),
        h("tbody", {}, ...sel.features.map((f) => h("tr", {},
          h("td", {}, f.feature.label), h("td", {}, `Chromium ${f.feature.chrome}`),
          h("td", {}, h("span", { class: "badge " + (f.feature.kind === "syntax" ? "err" : "warn") }, f.feature.kind)),
          h("td", { class: "num" }, String(f.count)),
          h("td", { class: "mono small" }, f.examples.map((x) => `${x.file}:${x.line}:${x.column}`).join("\n"))))))
      : h("div", { class: "small", style: "color:var(--ok)" }, "Nothing found that this engine lacks."),
    sel.syntaxIssues ? h("div", { class: "small muted", style: "margin-top:8px" }, `Transpile to ${v.esLevel} (for example with Babel or esbuild target chrome${v.compatChrome}) to fix syntax problems.`) : null,
  ));
}

// ------------------------------------------------------------------ permissions
function panePerms(pane: HTMLElement) {
  const decisions: Decision[] = ["allow", "deny", "missing"];
  const sel = (rule: Rule, key: "retail" | "devmode" | "root") => {
    const s = h("select", { onchange: () => { rule[key] = s.value as Decision; } }, ...decisions.map((d) => h("option", { value: d, selected: rule[key] === d }, d)));
    return s;
  };
  const input = (rule: Rule, key: "pattern" | "note", cls: string) => {
    const i = h("input", { value: rule[key], class: cls, style: "width:100%" });
    i.addEventListener("input", () => { rule[key] = i.value; });
    return i;
  };
  pane.append(
    h("div", { class: "small muted" },
      "Each Luna call is matched against these rules from top to bottom; the first match decides. allow = call goes to the mock, deny = \"Denied method call\" error, missing = \"Service does not exist\" error. ",
      "Patterns are service/method paths without luna://, and a trailing * matches a prefix. On webOS TV 26 a declared requiredACG is checked as well. On the rooted profile, hbchannel exec with luna-send bypasses the rules like a root shell would."),
    h("table", {}, h("thead", {}, h("tr", {}, h("th", { style: "width:34%" }, "Pattern"), h("th", {}, "Retail"), h("th", {}, "Developer"), h("th", {}, "Rooted"), h("th", {}, "Note"), h("th", {}, ""))),
      h("tbody", {}, ...st.rules.map((r, i) => h("tr", {},
        h("td", {}, input(r, "pattern", "mono")), h("td", {}, sel(r, "retail")), h("td", {}, sel(r, "devmode")), h("td", {}, sel(r, "root")),
        h("td", {}, input(r, "note", "small")),
        h("td", {}, h("button", { class: "ghost", title: "Move up", onclick: () => { if (i > 0) { [st.rules[i - 1], st.rules[i]] = [st.rules[i], st.rules[i - 1]]; renderPane(); } } }, "↑"),
          h("button", { class: "ghost danger", title: "Remove", onclick: () => { st.rules.splice(i, 1); renderPane(); } }, "✕")))))),
    h("div", { class: "row" },
      h("button", { onclick: () => { st.rules.unshift({ pattern: "com.example.service/method", retail: "deny", devmode: "deny", root: "allow", note: "" }); renderPane(); } }, "Add rule"),
      h("button", { class: "primary", onclick: async () => { await call("save_rules", { rules: { rules: st.rules } }); toast("Rules saved"); } }, "Save"),
      h("button", { onclick: async () => { st.rules = (await call<{ rules: Rule[] }>("reset_rules")).rules; renderPane(); toast("Default rules restored"); } }, "Reset to defaults"),
    ),
  );
}

// ------------------------------------------------------------------ mocks
async function paneMocks(pane: HTMLElement) {
  const mocks = await call<Record<string, unknown>>("get_mocks");
  const area = h("textarea", { class: "mono", rows: 22, spellcheck: "false" }, JSON.stringify(mocks, null, 2));
  pane.append(
    h("div", { class: "small muted" },
      "Override any Luna response. Keys are service/method paths, values are the response object (or an array of responses). Overrides are used after the permission check, so a denied call stays denied. Calls without a built-in or custom mock are logged as \"no mock\"."),
    area,
    h("div", { class: "row" },
      h("button", { class: "primary", onclick: async () => {
        let parsed: unknown;
        try { parsed = JSON.parse(area.value || "{}"); } catch (e) { toast("Not valid JSON: " + e, true); return; }
        await call("save_mocks", { mocks: parsed });
        toast("Mocks saved");
      } }, "Save"),
      h("button", { onclick: () => {
        try { area.value = JSON.stringify(JSON.parse(area.value || "{}"), null, 2); } catch (e) { toast("Not valid JSON: " + e, true); }
      } }, "Format"),
      h("button", { onclick: () => {
        let cur: Record<string, unknown> = {};
        try { cur = JSON.parse(area.value || "{}"); } catch { /* keep empty */ }
        cur["com.webos.service.tv.systemproperty/getSystemInfo"] = { returnValue: true, modelName: "OLED65C3", firmwareVersion: "33.20.50", sdkVersion: "8.3.0" };
        cur["com.example.myservice/hello"] = { returnValue: true, message: "hi from the mock" };
        area.value = JSON.stringify(cur, null, 2);
      } }, "Insert example"),
    ),
  );
}

// ------------------------------------------------------------------ engines
async function paneEngines(pane: HTMLElement) {
  const meta = st.meta!;
  for (const v of meta.versions) if (!st.engines[v.id]) await refreshEngine(v.id);
  pane.append(
    h("div", { class: "small muted" }, `Engines are Chromium snapshot builds from the public Chromium bucket, cached in ${meta.dataDir}. You can also point a version at a browser you already have.`),
    h("table", {}, h("thead", {}, h("tr", {}, h("th", {}, "webOS"), h("th", {}, "Engine"), h("th", {}, "Status"), h("th", {}, ""))),
      h("tbody", {}, ...meta.versions.map((v) => {
        const e = st.engines[v.id];
        const status = !e?.supported ? h("span", { class: "lvl-warn small" }, e?.reason || "")
          : e.executable ? h("span", { class: "small" }, h("span", { class: "badge ok" }, e.custom ? "custom" : "ready"), " ", h("span", { class: "mono muted" }, e.executable))
            : h("span", { class: "small muted" }, `not downloaded (${e.platform})`);
        return h("tr", {}, h("td", {}, v.label), h("td", {}, v.engine), h("td", {}, status, ...(e?.warnings || []).map((w) => h("div", { class: "small lvl-warn" }, w))),
          h("td", {}, v.chromium ? h("div", { class: "row" },
            e?.supported && !e.custom ? h("button", { disabled: !!st.progress[v.id], onclick: () => downloadEngine(v.id) }, e.executable ? "Download again" : "Download") : null,
            h("button", { onclick: async () => {
              const p = await open({ multiple: false, directory: false });
              if (typeof p === "string") { await call("set_engine_path", { major: v.chromium, path: p }); await refreshEngine(v.id); renderPane(); renderRunbar(); }
            } }, "Use my browser…"),
            e?.custom ? h("button", { onclick: async () => { await call("set_engine_path", { major: v.chromium, path: null }); await refreshEngine(v.id); renderPane(); renderRunbar(); } }, "Clear") : null,
          ) : null));
      }))),
    h("div", { class: "row" }, h("button", { class: "danger", onclick: async () => {
      await call("clear_engine_cache");
      st.engines = {};
      renderPane();
      await refreshEngine(st.versionId);
      renderRunbar();
    } }, "Delete downloaded engines")),
  );
}

// ------------------------------------------------------------------ boot
async function boot() {
  layout();
  st.meta = await call<Meta>("get_meta");
  $("hostinfo").textContent = `v${st.meta.appVersion} · ${st.meta.os}/${st.meta.arch}`;
  st.rules = (await call<{ rules: Rule[] }>("get_rules")).rules;
  await refreshEngine(st.versionId);
  renderSide();
  renderRunbar();
  renderTabs();
  renderPane();

  await listen<LogEntry>("lab://log", (ev) => {
    st.logs.push(ev.payload);
    if (st.logs.length > MAX_LOGS) st.logs.splice(0, st.logs.length - MAX_LOGS);
    scheduleLogRender();
  });
  await listen<{ versionId: string; stage: string; done: number; total: number }>("lab://engine-progress", (ev) => {
    const p = ev.payload;
    st.progress[p.versionId] = { done: p.done, total: p.total, stage: p.stage };
    if (p.versionId === st.versionId) renderRunbar();
  });
  await listen("lab://stopped", () => { st.running = false; renderRunbar(); });
  await listen<PackageInfo>("lab://package", (ev) => showPackage(ev.payload));
  await listen<{ appId: string; versionId: string; profile: string }>("lab://launched", async (ev) => {
    st.running = true;
    st.appId = ev.payload.appId;
    st.versionId = ev.payload.versionId;
    st.profile = ev.payload.profile;
    await refreshEngine(st.versionId);
    renderRunbar();
  });
  const opened = await call<PackageInfo | null>("current_package");
  if (opened) showPackage(opened);
  await getCurrentWebview().onDragDropEvent((ev) => {
    const drop = document.getElementById("drop");
    if (ev.payload.type === "over" || ev.payload.type === "enter") drop?.classList.add("over");
    else drop?.classList.remove("over");
    if (ev.payload.type === "drop" && ev.payload.paths.length) loadPackage(ev.payload.paths[0]);
  });
}

boot();
