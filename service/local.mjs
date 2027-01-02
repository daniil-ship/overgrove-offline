// The service on this PC, with Node's own SQLite in place of Cloudflare's. `node local.mjs` checks it, `node local.mjs 8799` serves it.
import { DatabaseSync } from "node:sqlite";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import assert from "node:assert/strict";
import worker from "./worker.mjs";

const sql = new DatabaseSync(":memory:");
sql.exec(readFileSync(new URL("schema.sql", import.meta.url), "utf8"));
const prepare = (text) => {
  let args = [];
  const go = {
    bind: (...a) => ((args = a), go),
    first: async () => sql.prepare(text).get(...args) ?? null,
    run: async () => ({ meta: { changes: Number(sql.prepare(text).run(...args).changes) } }),
    all: async () => ({ results: /^SELECT/.test(text) ? sql.prepare(text).all(...args) : (sql.prepare(text).run(...args), []) }),
  };
  return go;
};
const env = { DB: { prepare, batch: (l) => Promise.all(l.map((s) => s.all())) } };
const call = (body) => worker.fetch(new Request("http://x/", { method: "POST", body: typeof body === "string" ? body : JSON.stringify(body) }), env);

const port = Number(process.argv[2]);
if (port) {
  createServer(async (q, r) => {
    let b = "";
    for await (const c of q) b += c;
    const a = q.method === "POST" ? await call(b) : await worker.fetch(new Request("http://x/"), env);
    r.writeHead(a.status, { "Content-Type": "application/json" }).end(await a.text());
  }).listen(port, "127.0.0.1", () => console.log("listening on " + port));
} else {
  const as = (c) => async (what, more) => (await call({ key: c.repeat(64), do: what, ...more })).json();
  const [a, b, c] = ["a", "b", "c"].map(as);
  assert.equal((await a("add", { code: "X" })).error, "unknown");
  const A = await a("hello", { name: "Alex\u202e", playing: "Minecraft 26.4.1" }), B = await b("hello", { name: "Sam" });
  await c("hello", { name: "Kim" });
  assert.equal(A.code.length, 10);
  assert.equal((await a("hello", { name: "Alex" })).code, A.code);
  assert.equal((await a("add", { code: "NOTACODE22" })).error, "no code");
  assert.equal((await a("add", { code: A.code })).error, "self");
  const spaced = B.code.toLowerCase().replace(/(.{5})/, "$1-");
  assert.equal((await a("add", { code: spaced })).waiting, 1);
  // Nothing to see before the other says yes.
  assert.equal((await a("hello", { name: "Alex", playing: "Minecraft 26.4.1" })).friends.length, 0);
  const asks = (await b("hello", { name: "Sam" })).asks;
  assert.equal(asks[0].name, "Alex");
  const code = "OGI1:abc";
  assert.equal((await b("invite", { id: asks[0].id, code })).error, "unknown");
  // Only the one who was asked can say yes.
  const sam = sql.prepare("SELECT id FROM people WHERE name = 'Sam'").get().id;
  assert.equal((await a("yes", { id: sam })).friends.length, 0);
  assert.equal((await c("yes", { id: asks[0].id })).friends.length, 0);
  const now = await b("yes", { id: asks[0].id });
  assert.deepEqual({ ...now.friends[0] }, { id: asks[0].id, name: "Alex", online: true, playing: "Minecraft 26.4.1" });
  assert.equal((await b("invite", { id: asks[0].id, code: "https://bad" })).error, "bad");
  await b("invite", { id: asks[0].id, code });
  assert.equal((await a("hello", { name: "Alex" })).invites[0].code, code);
  assert.equal((await a("drop", { id: sam })).invites.length, 0);
  sql.exec("UPDATE people SET seen = seen - 1000, playing = 'x' WHERE name = 'Sam'");
  assert.deepEqual({ ...(await a("hello", { name: "Alex" })).friends[0] }, { id: sam, name: "Sam", online: false, playing: "" });
  // Asking each other is a yes.
  await a("remove", { id: sam });
  assert.equal((await b("hello", { name: "Sam" })).friends.length, 0);
  await b("add", { code: A.code });
  assert.equal((await a("add", { code: B.code })).friends.length, 1);
  await a("forget");
  assert.equal(sql.prepare("SELECT (SELECT COUNT(*) FROM links) + (SELECT COUNT(*) FROM people WHERE name = 'Alex') AS n").get().n, 0);
  assert.equal(sql.prepare("SELECT COUNT(*) AS n FROM people WHERE key = ?").get("b".repeat(64)).n, 0, "the key itself is never kept");
  sql.exec("UPDATE people SET seen = 5 WHERE name = 'Kim'");
  await worker.scheduled(null, env);
  assert.equal(sql.prepare("SELECT COUNT(*) AS n FROM people").get().n, 1);
  for (const bad of ["", "[", "null", "1", "{}", '{"key":5}']) assert.ok((await call(bad)).status === 400 || (await (await call(bad)).json()).error);
  console.log("friends service: all fine");
}
