import { describe, expect, it } from "vitest";
import { spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const HOST = join(__dirname, "..", "src-tauri", "resources", "service-host.cjs");

function runHost(serviceCode: string): Promise<string> {
  const dir = mkdtempSync(join(tmpdir(), "svc-"));
  writeFileSync(join(dir, "package.json"), JSON.stringify({ name: "s", main: "index.js" }));
  writeFileSync(join(dir, "index.js"), serviceCode);
  return new Promise((resolve) => {
    const child = spawn(process.execPath, [HOST], {
      env: { ...process.env, WEBOS_LAB_URL: "http://127.0.0.1:9", WEBOS_LAB_TOKEN: "t", WEBOS_LAB_SERVICES: JSON.stringify([{ id: "com.x.service", dir }]), WEBOS_LAB_ALLOW_EXEC: "" },
    });
    let out = "";
    child.stdout.on("data", (d) => (out += d));
    child.stderr.on("data", (d) => (out += d));
    setTimeout(() => { child.kill(); resolve(out); }, 1500);
  });
}

describe("service host", () => {
  it("loads a service that uses webos-service and blocks starting programs", async () => {
    const out = await runHost(`
      var Service = require('webos-service');
      var s = new Service('com.x.service');
      s.register('hello', function (m) { m.respond({ hi: 1 }); });
      require('child_process').execFile('/bin/sh', ['-c', 'echo hi'], function (err) { console.log('cb ' + (err && err.code)); });
      try { require('child_process').execSync('echo hi'); } catch (e) { console.log('sync ' + e.code); }
    `);
    expect(out).toContain("started service com.x.service");
    expect(out).toContain("blocked: the service tried to run");
    expect(out).toContain("cb EACCES");
    expect(out).toContain("sync EACCES");
    expect(out).toMatch(/WEBOS_LAB_HOST_PORT \d+/);
    expect(out).not.toContain("uncaught exception");
  });
});
