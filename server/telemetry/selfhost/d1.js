// The part of Cloudflare's D1 API that worker.js uses, on Node's built-in SQLite (node:sqlite,
// Node 22.13+ / 24). Used by the self-hosted server (selfhost/server.js), the local preview
// (test/dev-server.js) and the tests.
import { readFileSync } from "node:fs";
import { DatabaseSync } from "node:sqlite";

const SCHEMA = new URL("../schema.sql", import.meta.url);

/** Open (and create when new) the database at `path` (":memory:" for tests). */
export function openD1(path = ":memory:") {
  const db = new DatabaseSync(path);
  if (path !== ":memory:") {
    db.exec("PRAGMA journal_mode = WAL");     // readers do not wait for the writer
    db.exec("PRAGMA busy_timeout = 5000");
  }
  db.exec(readFileSync(SCHEMA, "utf8"));       // every statement is CREATE … IF NOT EXISTS
  const statement = (sql, args = []) => ({
    bind: (...values) => statement(sql, values),
    run: async () => { db.prepare(sql).run(...args); return { success: true }; },
    all: async () => ({ results: db.prepare(sql).all(...args) }),
    first: async () => db.prepare(sql).get(...args) ?? null,
    _exec: () => db.prepare(sql).run(...args),
  });
  return {
    raw: db,
    prepare: (sql) => statement(sql),
    // like D1: all statements or none
    batch: async (list) => {
      db.exec("BEGIN");
      try {
        for (const s of list) s._exec();
        db.exec("COMMIT");
      } catch (error) {
        db.exec("ROLLBACK");
        throw error;
      }
      return list.map(() => ({ success: true }));
    },
    close: () => db.close(),
  };
}
