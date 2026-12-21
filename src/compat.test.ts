import { describe, expect, it } from "vitest";
import { scanFiles, scanSource, summarise } from "./compat";

const ids = (code: string) => new Set(scanSource("a.js", code).findings.map((f) => f.feature));

describe("compat scanner", () => {
  it("detects ES2015 syntax", () => {
    const f = ids("const a = (x = 1, ...r) => `v${x}`; class B {} let {c} = {c: 1}; var o = {c, m() {}};");
    for (const id of ["letConst", "arrow", "defaultParams", "restParams", "templateLiteral", "classes", "destructuring", "shorthand"]) {
      expect(f.has(id), id).toBe(true);
    }
  });

  it("detects modern operators", () => {
    const f = ids("var a = b?.c ?? d; a ||= 2; var n = 1_000; var big = 10n; var p = {...a};");
    for (const id of ["optionalChaining", "nullish", "logicalAssign", "numericSeparator", "bigint", "objectSpread"]) {
      expect(f.has(id), id).toBe(true);
    }
  });

  it("detects async, class fields and regex features", () => {
    const f = ids("async function f(){ await g(); } class X { #p = 1; static { } } var r = /(?<y>\\d+)/s; try {} catch {}");
    for (const id of ["asyncAwait", "privateFields", "classFields", "staticBlocks", "regexNamedGroups", "regexDotAll", "optionalCatch"]) {
      expect(f.has(id), id).toBe(true);
    }
    expect(f.has("topLevelAwait")).toBe(false);
  });

  it("detects APIs heuristically", () => {
    const f = ids("fetch('/x'); Object.entries(o); s.padStart(2); arr.includes(1); Promise.allSettled([]); x.at(-1);");
    for (const id of ["fetch", "objectEntries", "padStart", "includes", "allSettled", "at"]) {
      expect(f.has(id), id).toBe(true);
    }
    // a plain property read named "at" is not a call
    expect(ids("var t = o.at;").has("at")).toBe(false);
  });

  it("treats plain ES5 as clean on Chromium 38", () => {
    const results = scanFiles([{ path: "app.js", content: "var a = [1,2]; for (var i = 0; i < a.length; i++) { console.log(a[i]); }" }]);
    const s = summarise(results, "3", 38);
    expect(s.syntaxIssues).toBe(0);
    expect(s.apiIssues).toBe(0);
  });

  it("flags arrow functions for webOS 3 but not webOS 5", () => {
    const results = scanFiles([{ path: "app.js", content: "var f = () => 1;" }]);
    expect(summarise(results, "3", 38).syntaxIssues).toBe(1);
    expect(summarise(results, "5", 68).syntaxIssues).toBe(0);
  });

  it("scans inline scripts in html with line numbers", () => {
    const html = "<html>\n<head>\n<script>\nlet x = 1;\n</script>\n<script src=a.js></script></head></html>";
    const results = scanFiles([{ path: "index.html", content: html }]);
    expect(results).toHaveLength(1);
    expect(results[0].findings[0].line).toBe(4);
  });

  it("reports parse errors", () => {
    const r = scanSource("bad.js", "function (");
    expect(r.parseError).toBeTruthy();
  });
});

it("ignores names that exist on every object", () => {
  const r = scanSource("a.js", "var c = obj.constructor; var s = obj.toString(); var h = obj.hasOwnProperty('x'); var t = constructor;");
  expect(r.parseError).toBeUndefined();
  expect(r.findings).toEqual([]);
});
