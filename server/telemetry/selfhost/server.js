// 学习通 PLUS 匿名统计后台，自建服务器版（华为云 ECS 等）：同一份 worker.js，跑在 Node 上。
//
//   node selfhost/server.js
//
// Settings come from the environment (systemd: EnvironmentFile=/etc/xxtplus-telemetry/env):
//   ADMIN_TOKEN     管理密码（至少 12 位）
//   PORT            默认 8443
//   HOST            默认 0.0.0.0
//   TLS_CERT        默认 /etc/xxtplus-telemetry/cert.pem
//   TLS_KEY         默认 /etc/xxtplus-telemetry/key.pem
//   DB_PATH         默认 /var/lib/xxtplus-telemetry/telemetry.db
//   RETENTION_DAYS  默认 90
//   PLAIN_HTTP=1    只用于测试：不加密（只监听 127.0.0.1）
import { readFileSync } from "node:fs";
import { createServer as createHttp } from "node:http";
import { createServer as createHttps } from "node:https";
import { pathToFileURL } from "node:url";

import worker from "../worker.js";
import { openD1 } from "./d1.js";

const MAX_BODY = 64 * 1024;          // worker.js refuses more than 16 KB itself; this only bounds memory
const DAY = 24 * 60 * 60 * 1000;

export function start(options = {}) {
  const opt = { ...process.env, ...options };
  const env = {
    DB: openD1(opt.DB_PATH || "/var/lib/xxtplus-telemetry/telemetry.db"),
    ADMIN_TOKEN: opt.ADMIN_TOKEN || "",
    RETENTION_DAYS: opt.RETENTION_DAYS || "90",
  };
  const plain = opt.PLAIN_HTTP === "1";
  const port = Number(opt.PORT ?? 8443);
  const host = plain ? "127.0.0.1" : (opt.HOST || "0.0.0.0");

  const handler = async (req, res) => {
    try {
      const chunks = [];
      let size = 0;
      for await (const chunk of req) {
        size += chunk.length;
        if (size > MAX_BODY) {
          res.writeHead(413, { "content-type": "application/json" }).end('{"error":"too large"}');
          req.destroy();
          return;
        }
        chunks.push(chunk);
      }
      const request = new Request(`https://${req.headers.host || "localhost"}${req.url}`, {
        method: req.method,
        headers: Object.entries(req.headers).filter(([, v]) => typeof v === "string"),
        body: ["GET", "HEAD"].includes(req.method) ? undefined : Buffer.concat(chunks),
      });
      const response = await worker.fetch(request, env);
      res.writeHead(response.status, Object.fromEntries(response.headers));
      res.end(Buffer.from(await response.arrayBuffer()));
    } catch (error) {
      console.error("request failed:", error?.message || error);
      if (!res.headersSent) res.writeHead(500, { "content-type": "application/json" });
      res.end('{"error":"server error"}');
    }
  };

  const server = plain
    ? createHttp(handler)
    : createHttps({
      cert: readFileSync(opt.TLS_CERT || "/etc/xxtplus-telemetry/cert.pem"),
      key: readFileSync(opt.TLS_KEY || "/etc/xxtplus-telemetry/key.pem"),
    }, handler);
  server.requestTimeout = 15_000;     // slow clients do not hold connections open
  server.headersTimeout = 10_000;

  // the daily cleanup the Cloudflare cron did (old data, the rate-limit table)
  const prune = () => worker.scheduled({}, env).catch((e) => console.error("cleanup failed:", e?.message || e));
  const timer = setInterval(prune, DAY);
  timer.unref();
  prune();

  return new Promise((resolve) => {
    server.listen(port, host, () => {
      const address = server.address();
      if (!opt.QUIET) console.log(`xxtplus-telemetry listening on ${plain ? "http" : "https"}://${host}:${address.port}`);
      resolve({
        port: address.port,
        env,
        close: () => new Promise((done) => { clearInterval(timer); server.close(() => { env.DB.close(); done(); }); }),
      });
    });
  });
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  if (String(process.env.ADMIN_TOKEN || "").trim().length < 12) {
    console.warn("ADMIN_TOKEN 未设置或少于 12 位：后台页面无法登录（上报照常接收）");
  }
  start();
}
