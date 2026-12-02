// The self-hosted server (selfhost/server.js): same worker.js behind Node's HTTP server, a file
// database that keeps its data across restarts, a bound on request size.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import { start } from "../selfhost/server.js";

const report = {
  v: 1, kind: "run", id: "0123456789abcdef0123456789abcdef", app: "1.3.3", os: "Windows 11", proc: "worker",
  counts: { runs: 1, "live.ok": 1, "workid.retry": 2 }, timings: {}, gauges: {},
};
const TOKEN = "a-long-admin-password";

async function server(dir) {
  return start({ PLAIN_HTTP: "1", PORT: "0", DB_PATH: join(dir, "t.db"), ADMIN_TOKEN: TOKEN, QUIET: "1" });
}

test("reports are stored in the file database and kept across restarts", async () => {
  const dir = mkdtempSync(join(tmpdir(), "xxtplus-selfhost-"));
  try {
    let s = await server(dir);
    const base = `http://127.0.0.1:${s.port}`;
    const sent = await fetch(`${base}/v1/report`, { method: "POST", body: JSON.stringify(report) });
    assert.equal(sent.status, 200);
    assert.equal((await fetch(`${base}/api/summary`, { headers: { authorization: "Bearer wrong-password-x" } })).status, 401);
    assert.equal((await fetch(`${base}/`)).status, 200);
    await s.close();

    s = await server(dir);                                   // restarted: the data is still there
    const summary = await fetch(`http://127.0.0.1:${s.port}/api/summary`, { headers: { authorization: `Bearer ${TOKEN}` } });
    assert.equal(summary.status, 200);
    const body = await summary.json();
    assert.match(JSON.stringify(body), /live\.ok/);
    await s.close();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("an oversized request is refused before it fills memory", async () => {
  const dir = mkdtempSync(join(tmpdir(), "xxtplus-selfhost-"));
  try {
    const s = await server(dir);
    const big = "x".repeat(70 * 1024);
    const res = await fetch(`http://127.0.0.1:${s.port}/v1/report`, { method: "POST", body: big }).catch(() => null);
    assert.ok(res === null || res.status === 413);           // refused (or the connection cut)
    await s.close();
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
