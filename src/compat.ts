// Compatibility scanner: finds JavaScript syntax and APIs that a given
// webOS TV web engine (Chromium version) cannot handle.
//
// Syntax checks are exact (they come from the parsed AST). API checks are
// heuristics based on property and global names, so they are reported as
// "possible" issues.

import * as acorn from "acorn";
import * as walk from "acorn-walk";

export interface Feature {
  id: string;
  label: string;
  /** First Chromium major that supports it. */
  chrome: number;
  kind: "syntax" | "api";
}

export interface Finding {
  feature: string;
  file: string;
  line: number;
  column: number;
}

export interface FileResult {
  file: string;
  findings: Finding[];
  parseError?: string;
}

export const FEATURES: Record<string, Feature> = {
  // ES2015
  templateLiteral: { id: "templateLiteral", label: "Template literals `...`", chrome: 41, kind: "syntax" },
  arrow: { id: "arrow", label: "Arrow functions =>", chrome: 45, kind: "syntax" },
  letConst: { id: "letConst", label: "let / const", chrome: 49, kind: "syntax" },
  classes: { id: "classes", label: "class syntax", chrome: 49, kind: "syntax" },
  destructuring: { id: "destructuring", label: "Destructuring", chrome: 49, kind: "syntax" },
  defaultParams: { id: "defaultParams", label: "Default parameters", chrome: 49, kind: "syntax" },
  restParams: { id: "restParams", label: "Rest parameters ...args", chrome: 47, kind: "syntax" },
  spread: { id: "spread", label: "Spread in calls/arrays", chrome: 46, kind: "syntax" },
  forOf: { id: "forOf", label: "for...of", chrome: 38, kind: "syntax" },
  generators: { id: "generators", label: "Generator functions", chrome: 39, kind: "syntax" },
  shorthand: { id: "shorthand", label: "Shorthand properties/methods", chrome: 43, kind: "syntax" },
  computedProps: { id: "computedProps", label: "Computed property names", chrome: 44, kind: "syntax" },
  newTarget: { id: "newTarget", label: "new.target", chrome: 46, kind: "syntax" },
  regexSticky: { id: "regexSticky", label: "RegExp y flag", chrome: 49, kind: "syntax" },
  regexUnicode: { id: "regexUnicode", label: "RegExp u flag", chrome: 50, kind: "syntax" },
  modules: { id: "modules", label: "ES modules (import/export)", chrome: 61, kind: "syntax" },
  // ES2016+
  exponent: { id: "exponent", label: "Exponent operator **", chrome: 52, kind: "syntax" },
  asyncAwait: { id: "asyncAwait", label: "async / await", chrome: 55, kind: "syntax" },
  objectSpread: { id: "objectSpread", label: "Object spread/rest {...x}", chrome: 60, kind: "syntax" },
  asyncIteration: { id: "asyncIteration", label: "for await / async generators", chrome: 63, kind: "syntax" },
  dynamicImport: { id: "dynamicImport", label: "Dynamic import()", chrome: 63, kind: "syntax" },
  regexDotAll: { id: "regexDotAll", label: "RegExp s (dotAll) flag", chrome: 62, kind: "syntax" },
  regexLookbehind: { id: "regexLookbehind", label: "RegExp lookbehind", chrome: 62, kind: "syntax" },
  regexNamedGroups: { id: "regexNamedGroups", label: "RegExp named groups", chrome: 64, kind: "syntax" },
  optionalCatch: { id: "optionalCatch", label: "catch without binding", chrome: 66, kind: "syntax" },
  bigint: { id: "bigint", label: "BigInt literals 1n", chrome: 67, kind: "syntax" },
  classFields: { id: "classFields", label: "Class fields", chrome: 72, kind: "syntax" },
  privateFields: { id: "privateFields", label: "Private class members #x", chrome: 74, kind: "syntax" },
  numericSeparator: { id: "numericSeparator", label: "Numeric separators 1_000", chrome: 75, kind: "syntax" },
  optionalChaining: { id: "optionalChaining", label: "Optional chaining ?.", chrome: 80, kind: "syntax" },
  nullish: { id: "nullish", label: "Nullish coalescing ??", chrome: 80, kind: "syntax" },
  logicalAssign: { id: "logicalAssign", label: "Logical assignment ||= &&= ??=", chrome: 85, kind: "syntax" },
  topLevelAwait: { id: "topLevelAwait", label: "Top-level await", chrome: 89, kind: "syntax" },
  regexIndices: { id: "regexIndices", label: "RegExp d flag", chrome: 90, kind: "syntax" },
  staticBlocks: { id: "staticBlocks", label: "Class static blocks", chrome: 94, kind: "syntax" },
  regexV: { id: "regexV", label: "RegExp v flag", chrome: 112, kind: "syntax" },
  // APIs (heuristic)
  promise: { id: "promise", label: "Promise", chrome: 33, kind: "api" },
  mapSet: { id: "mapSet", label: "Map / Set", chrome: 38, kind: "api" },
  symbol: { id: "symbol", label: "Symbol", chrome: 38, kind: "api" },
  fetch: { id: "fetch", label: "fetch()", chrome: 42, kind: "api" },
  objectAssign: { id: "objectAssign", label: "Object.assign", chrome: 45, kind: "api" },
  arrayFrom: { id: "arrayFrom", label: "Array.from / Array.of", chrome: 45, kind: "api" },
  arrayFind: { id: "arrayFind", label: "Array find / findIndex", chrome: 45, kind: "api" },
  includes: { id: "includes", label: ".includes()", chrome: 47, kind: "api" },
  proxyReflect: { id: "proxyReflect", label: "Proxy / Reflect", chrome: 49, kind: "api" },
  urlSearchParams: { id: "urlSearchParams", label: "URLSearchParams", chrome: 49, kind: "api" },
  intersectionObserver: { id: "intersectionObserver", label: "IntersectionObserver", chrome: 51, kind: "api" },
  objectEntries: { id: "objectEntries", label: "Object.values / entries", chrome: 54, kind: "api" },
  padStart: { id: "padStart", label: "padStart / padEnd", chrome: 57, kind: "api" },
  promiseFinally: { id: "promiseFinally", label: "Promise.prototype.finally", chrome: 63, kind: "api" },
  resizeObserver: { id: "resizeObserver", label: "ResizeObserver", chrome: 64, kind: "api" },
  abortController: { id: "abortController", label: "AbortController", chrome: 66, kind: "api" },
  arrayFlat: { id: "arrayFlat", label: "flat / flatMap", chrome: 69, kind: "api" },
  globalThis: { id: "globalThis", label: "globalThis", chrome: 71, kind: "api" },
  fromEntries: { id: "fromEntries", label: "Object.fromEntries", chrome: 73, kind: "api" },
  matchAll: { id: "matchAll", label: "String.matchAll", chrome: 73, kind: "api" },
  allSettled: { id: "allSettled", label: "Promise.allSettled", chrome: 76, kind: "api" },
  replaceAll: { id: "replaceAll", label: "String.replaceAll", chrome: 85, kind: "api" },
  promiseAny: { id: "promiseAny", label: "Promise.any", chrome: 85, kind: "api" },
  at: { id: "at", label: ".at()", chrome: 92, kind: "api" },
  hasOwn: { id: "hasOwn", label: "Object.hasOwn", chrome: 93, kind: "api" },
  findLast: { id: "findLast", label: "findLast / findLastIndex", chrome: 97, kind: "api" },
  structuredClone: { id: "structuredClone", label: "structuredClone", chrome: 98, kind: "api" },
  toSorted: { id: "toSorted", label: "toSorted / toReversed / with", chrome: 110, kind: "api" },
  groupBy: { id: "groupBy", label: "Object.groupBy / Map.groupBy", chrome: 117, kind: "api" },
};

/** Global identifiers that point to an API feature. */
const GLOBALS: Record<string, string> = {
  Promise: "promise",
  Map: "mapSet",
  Set: "mapSet",
  WeakMap: "mapSet",
  Symbol: "symbol",
  fetch: "fetch",
  Proxy: "proxyReflect",
  Reflect: "proxyReflect",
  URLSearchParams: "urlSearchParams",
  IntersectionObserver: "intersectionObserver",
  ResizeObserver: "resizeObserver",
  AbortController: "abortController",
  globalThis: "globalThis",
  structuredClone: "structuredClone",
};

/** Member names (obj.name / Obj.name) that point to an API feature. */
const MEMBERS: Record<string, string> = {
  assign: "objectAssign@Object",
  from: "arrayFrom@Array",
  of: "arrayFrom@Array",
  find: "arrayFind",
  findIndex: "arrayFind",
  includes: "includes",
  values: "objectEntries@Object",
  entries: "objectEntries@Object",
  padStart: "padStart",
  padEnd: "padStart",
  finally: "promiseFinally",
  flat: "arrayFlat",
  flatMap: "arrayFlat",
  fromEntries: "fromEntries@Object",
  matchAll: "matchAll",
  allSettled: "allSettled@Promise",
  replaceAll: "replaceAll",
  any: "promiseAny@Promise",
  at: "at",
  hasOwn: "hasOwn@Object",
  findLast: "findLast",
  findLastIndex: "findLast",
  toSorted: "toSorted",
  toReversed: "toSorted",
  toSpliced: "toSorted",
  groupBy: "groupBy@Object|Map",
};

const MAX_PER_FEATURE_PER_FILE = 25;

export function scanSource(file: string, code: string, lineOffset = 0): FileResult {
  const findings: Finding[] = [];
  const counts: Record<string, number> = {};
  const add = (feature: string, node: { loc?: acorn.SourceLocation | null }) => {
    counts[feature] = (counts[feature] || 0) + 1;
    if (counts[feature] > MAX_PER_FEATURE_PER_FILE) return;
    findings.push({
      feature,
      file,
      line: (node.loc?.start.line ?? 0) + lineOffset,
      column: (node.loc?.start.column ?? 0) + 1,
    });
  };

  let ast: acorn.Program;
  let sourceType: "script" | "module" = "script";
  const opts = (st: "script" | "module"): acorn.Options => ({
    ecmaVersion: "latest",
    sourceType: st,
    locations: true,
    allowHashBang: true,
    allowAwaitOutsideFunction: true,
    allowReturnOutsideFunction: true,
    onToken: (tok) => {
      if (tok.type === acorn.tokTypes.num && /_/.test(String(code.slice(tok.start, tok.end)))) {
        add("numericSeparator", tok as unknown as { loc: acorn.SourceLocation });
      }
    },
  });
  try {
    ast = acorn.parse(code, opts("script"));
  } catch {
    try {
      sourceType = "module";
      counts.numericSeparator = 0;
      findings.length = 0;
      ast = acorn.parse(code, opts("module"));
    } catch (err) {
      return { file, findings: [], parseError: (err as Error).message };
    }
  }
  if (sourceType === "module") {
    add("modules", ast);
  }

  walk.fullAncestor(ast as acorn.Node, (node: any, _state: unknown, ancestors: any[]) => {
    switch (node.type) {
      case "TemplateLiteral":
        add("templateLiteral", node);
        break;
      case "ArrowFunctionExpression":
        add("arrow", node);
        if (node.async) add("asyncAwait", node);
        checkParams(node.params, node);
        break;
      case "FunctionDeclaration":
      case "FunctionExpression":
        if (node.generator && node.async) add("asyncIteration", node);
        else if (node.generator) add("generators", node);
        else if (node.async) add("asyncAwait", node);
        checkParams(node.params, node);
        break;
      case "VariableDeclaration":
        if (node.kind !== "var") add("letConst", node);
        break;
      case "ClassDeclaration":
      case "ClassExpression":
        add("classes", node);
        break;
      case "PropertyDefinition":
        add("classFields", node);
        if (node.key.type === "PrivateIdentifier") add("privateFields", node);
        break;
      case "MethodDefinition":
        if (node.key.type === "PrivateIdentifier") add("privateFields", node);
        break;
      case "StaticBlock":
        add("staticBlocks", node);
        break;
      case "ObjectPattern":
      case "ArrayPattern":
        add("destructuring", node);
        break;
      case "RestElement": {
        const parent = ancestors[ancestors.length - 2];
        if (parent && parent.type === "ObjectPattern") add("objectSpread", node);
        break;
      }
      case "SpreadElement": {
        const parent = ancestors[ancestors.length - 2];
        if (parent && parent.type === "ObjectExpression") add("objectSpread", node);
        else add("spread", node);
        break;
      }
      case "ForOfStatement":
        if (node.await) add("asyncIteration", node);
        else add("forOf", node);
        break;
      case "Property":
        if (node.shorthand || node.method) add("shorthand", node);
        if (node.computed) add("computedProps", node);
        break;
      case "MetaProperty":
        if (node.meta.name === "new") add("newTarget", node);
        break;
      case "BinaryExpression":
        if (node.operator === "**") add("exponent", node);
        break;
      case "AssignmentExpression":
        if (node.operator === "**=") add("exponent", node);
        if (["||=", "&&=", "??="].includes(node.operator)) add("logicalAssign", node);
        break;
      case "LogicalExpression":
        if (node.operator === "??") add("nullish", node);
        break;
      case "ChainExpression":
        add("optionalChaining", node);
        break;
      case "CatchClause":
        if (!node.param) add("optionalCatch", node);
        break;
      case "ImportExpression":
        add("dynamicImport", node);
        break;
      case "AwaitExpression": {
        const inFunction = ancestors.some(
          (a: any) => a !== node && /Function/.test(a.type) && a.async,
        );
        if (!inFunction) add("topLevelAwait", node);
        break;
      }
      case "Literal":
        if (typeof node.bigint === "string") add("bigint", node);
        if (node.regex) checkRegex(node.regex.pattern, node.regex.flags, node);
        break;
      case "Identifier": {
        const feature = Object.prototype.hasOwnProperty.call(GLOBALS, node.name) ? GLOBALS[node.name] : undefined;
        if (feature) {
          const parent = ancestors[ancestors.length - 2];
          const isProp = parent && parent.type === "MemberExpression" && parent.property === node && !parent.computed;
          const isKey = parent && parent.type === "Property" && parent.key === node && !parent.computed;
          if (!isProp && !isKey) add(feature, node);
        }
        break;
      }
      case "MemberExpression": {
        if (node.property.type === "PrivateIdentifier") {
          add("privateFields", node);
          break;
        }
        if (node.computed || node.property.type !== "Identifier") break;
        // Own keys only: names like "constructor" or "toString" exist on every object.
        const spec = Object.prototype.hasOwnProperty.call(MEMBERS, node.property.name) ? MEMBERS[node.property.name] : undefined;
        if (!spec) break;
        const [feature, owners] = spec.split("@");
        if (owners) {
          const ok = node.object.type === "Identifier" && owners.split("|").includes(node.object.name);
          if (!ok) break;
        } else {
          // Only count calls, e.g. list.includes(x), not plain property reads.
          const parent = ancestors[ancestors.length - 2];
          if (!parent || parent.type !== "CallExpression" || parent.callee !== node) break;
        }
        add(feature, node);
        break;
      }
    }
  });

  function checkParams(params: any[], node: any) {
    for (const p of params) {
      if (p.type === "AssignmentPattern") add("defaultParams", p);
      if (p.type === "RestElement") add("restParams", p);
    }
    void node;
  }

  function checkRegex(pattern: string, flags: string, node: any) {
    if (flags.includes("y")) add("regexSticky", node);
    if (flags.includes("u")) add("regexUnicode", node);
    if (flags.includes("s")) add("regexDotAll", node);
    if (flags.includes("d")) add("regexIndices", node);
    if (flags.includes("v")) add("regexV", node);
    if (/\(\?<[=!]/.test(pattern)) add("regexLookbehind", node);
    if (/\(\?<[A-Za-z_$]/.test(pattern)) add("regexNamedGroups", node);
  }

  return { file, findings };
}

/** Pulls inline <script> blocks out of an HTML file. */
export function scanHtml(file: string, html: string): FileResult[] {
  const out: FileResult[] = [];
  const re = /<script\b([^>]*)>([\s\S]*?)<\/script>/gi;
  let m: RegExpExecArray | null;
  while ((m = re.exec(html))) {
    const attrs = m[1].toLowerCase();
    if (/\bsrc\s*=/.test(attrs)) continue;
    const type = /\btype\s*=\s*["']?([^"'\s>]+)/.exec(attrs)?.[1];
    if (type && !["text/javascript", "application/javascript", "module"].includes(type)) continue;
    const before = html.slice(0, m.index + m[0].indexOf(">") + 1);
    const lineOffset = before.split("\n").length - 1;
    out.push(scanSource(`${file} (inline script)`, m[2], lineOffset));
  }
  return out;
}

export function scanFiles(files: { path: string; content: string }[]): FileResult[] {
  const results: FileResult[] = [];
  for (const f of files) {
    if (/\.html?$/i.test(f.path)) results.push(...scanHtml(f.path, f.content));
    else results.push(scanSource(f.path, f.content));
  }
  return results;
}

export interface VersionSummary {
  versionId: string;
  chrome: number;
  syntaxIssues: number;
  apiIssues: number;
  parseErrors: number;
  features: { feature: Feature; count: number; examples: Finding[] }[];
}

/** Groups findings that a given Chromium version does not support. */
export function summarise(results: FileResult[], versionId: string, chrome: number): VersionSummary {
  const byFeature = new Map<string, Finding[]>();
  let parseErrors = 0;
  for (const r of results) {
    if (r.parseError) parseErrors++;
    for (const f of r.findings) {
      const feature = FEATURES[f.feature];
      if (!feature || feature.chrome <= chrome) continue;
      const list = byFeature.get(f.feature) || [];
      list.push(f);
      byFeature.set(f.feature, list);
    }
  }
  const features = [...byFeature.entries()]
    .map(([id, list]) => ({ feature: FEATURES[id], count: list.length, examples: list.slice(0, 5) }))
    .sort((a, b) => b.feature.chrome - a.feature.chrome || b.count - a.count);
  return {
    versionId,
    chrome,
    syntaxIssues: features.filter((f) => f.feature.kind === "syntax").reduce((n, f) => n + f.count, 0),
    apiIssues: features.filter((f) => f.feature.kind === "api").reduce((n, f) => n + f.count, 0),
    parseErrors,
    features,
  };
}
