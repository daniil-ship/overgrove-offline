// Overgrove's friends service: who is friends with whom, who is online, and invites. No chat, no addresses, no Microsoft names or ids.
// A person is a random key that only their PC has; here only its hash is kept.
const NEXT = 90, ONLINE = 300, FRESH = 120, INVITE = 1800, GONE = 180 * 86400, FRIENDS = 200, ASKS = 50;
const LETTERS = "ABCDEFGHJKMNPQRSTUVWXYZ23456789";

const now = () => Math.floor(Date.now() / 1000);
const hex = (b) => [...new Uint8Array(b)].map((x) => x.toString(16).padStart(2, "0")).join("");
const fresh = () => hex(crypto.getRandomValues(new Uint8Array(12)));
// 31 letters into 256 isn't even, so the few values that would favour some are drawn again.
function newCode() {
  let s = "";
  while (s.length < 10) for (const b of crypto.getRandomValues(new Uint8Array(16))) if (b < 248 && s.length < 10) s += LETTERS[b % 31];
  return s;
}
const clean = (s, most) => (typeof s === "string" ? s : "").replace(/[\p{C}\u2028\u2029]/gu, "").trim().slice(0, most);

async function everything(db, me) {
  const t = now();
  const mine = "SELECT CASE WHEN a = ?1 THEN b ELSE a END AS id FROM links WHERE (a = ?1 OR b = ?1) AND ok = 1";
  const [friends, asks, sent, invites] = await db.batch([
    db.prepare(`SELECT p.id, p.name, p.playing, p.seen FROM (${mine}) f JOIN people p ON p.id = f.id`).bind(me.id),
    db.prepare("SELECT p.id, p.name FROM links l JOIN people p ON p.id = l.a WHERE l.b = ?1 AND l.ok = 0 LIMIT 50").bind(me.id),
    db.prepare("SELECT COUNT(*) AS n FROM links WHERE a = ?1 AND ok = 0").bind(me.id),
    db.prepare("SELECT p.id, p.name, i.code, i.at FROM invites i JOIN people p ON p.id = i.a WHERE i.b = ?1 AND i.at > ?2").bind(me.id, t - INVITE),
  ]);
  return {
    code: me.code, next: NEXT, waiting: sent.results[0].n, asks: asks.results, invites: invites.results,
    friends: friends.results.map((f) => { const online = f.seen > t - ONLINE; return { id: f.id, name: f.name, online, playing: online ? f.playing : "" }; }),
  };
}
const count = async (db, id) => (await db.prepare("SELECT COUNT(*) AS n FROM links WHERE (a = ?1 OR b = ?1) AND ok = 1").bind(id).first()).n;
const friends = (db, a, b) => db.prepare("SELECT 1 FROM links WHERE ok = 1 AND ((a = ?1 AND b = ?2) OR (a = ?2 AND b = ?1))").bind(a, b).first();

async function act(db, q, allowed) {
  if (typeof q.key !== "string" || !/^[0-9a-f]{64}$/.test(q.key)) return { error: "bad" };
  const key = hex(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(q.key)));
  const find = () => db.prepare("SELECT * FROM people WHERE key = ?1").bind(key).first();
  let me = await find();
  const id = typeof q.id === "string" ? q.id.slice(0, 40) : "";
  if (q.do === "hello") {
    const name = clean(q.name, 32) || "A player", playing = clean(q.playing, 60);
    if (!me) {
      if (!(await allowed())) return { error: "slow" };
      await db.prepare("INSERT INTO people (id, key, code, name, playing, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (key) DO NOTHING").bind(fresh(), key, newCode(), name, playing, now()).run();
      me = await find();
    } else if (me.name !== name || me.playing !== playing || me.seen < now() - FRESH) {
      await db.prepare("UPDATE people SET name = ?2, playing = ?3, seen = ?4 WHERE id = ?1").bind(me.id, name, playing, now()).run();
    }
    return everything(db, me);
  }
  if (!me) return { error: "unknown" };
  switch (q.do) {
    case "add": {
      // Guessing codes must stay hopeless.
      if (!(await allowed())) return { error: "slow" };
      const code = clean(q.code, 40).toUpperCase().replace(/[^A-Z0-9]/g, "");
      const them = await db.prepare("SELECT id FROM people WHERE code = ?1").bind(code).first();
      if (!them) return { error: "no code" };
      if (them.id === me.id) return { error: "self" };
      if (await friends(db, me.id, them.id)) break;
      if ((await count(db, me.id)) >= FRIENDS || (await count(db, them.id)) >= FRIENDS) return { error: "full" };
      const theirs = await db.prepare("UPDATE links SET ok = 1 WHERE a = ?1 AND b = ?2").bind(them.id, me.id).run();
      if (theirs.meta.changes) break;
      const sent = await db.prepare("SELECT (SELECT COUNT(*) FROM links WHERE a = ?1 AND ok = 0) AS mine, (SELECT COUNT(*) FROM links WHERE b = ?2 AND ok = 0) AS theirs").bind(me.id, them.id).first();
      if (sent.mine >= ASKS || sent.theirs >= ASKS) return { error: "full" };
      await db.prepare("INSERT INTO links (a, b, ok) VALUES (?1, ?2, 0) ON CONFLICT DO NOTHING").bind(me.id, them.id).run();
      break;
    }
    case "yes":
      if ((await count(db, me.id)) >= FRIENDS) return { error: "full" };
      await db.prepare("UPDATE links SET ok = 1 WHERE a = ?1 AND b = ?2").bind(id, me.id).run();
      break;
    case "remove":
      await db.batch(["links", "invites"].map((t) => db.prepare(`DELETE FROM ${t} WHERE (a = ?1 AND b = ?2) OR (a = ?2 AND b = ?1)`).bind(me.id, id)));
      break;
    case "invite": {
      if (typeof q.code !== "string" || !/^OGI1:[A-Za-z0-9+/=_-]{1,40000}$/.test(q.code)) return { error: "bad" };
      if (!(await friends(db, me.id, id))) return { error: "unknown" };
      await db.prepare("INSERT INTO invites (a, b, code, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (a, b) DO UPDATE SET code = ?3, at = ?4").bind(me.id, id, q.code, now()).run();
      break;
    }
    case "drop":
      await db.prepare("DELETE FROM invites WHERE a = ?1 AND b = ?2").bind(id, me.id).run();
      break;
    case "new code":
      if (!(await allowed())) return { error: "slow" };
      me.code = newCode();
      await db.prepare("UPDATE people SET code = ?2 WHERE id = ?1").bind(me.id, me.code).run();
      break;
    case "forget":
      await db.batch([...["links", "invites"].map((t) => db.prepare(`DELETE FROM ${t} WHERE a = ?1 OR b = ?1`).bind(me.id)), db.prepare("DELETE FROM people WHERE id = ?1").bind(me.id)]);
      return { code: "", next: NEXT, waiting: 0, friends: [], asks: [], invites: [] };
    default:
      return { error: "bad" };
  }
  return everything(db, me);
}

export default {
  async fetch(request, env) {
    if (request.method !== "POST") return new Response("Overgrove's friends service.");
    const from = request.headers.get("CF-Connecting-IP") || "";
    const within = async (limit) => !limit || (await limit.limit({ key: from })).success;
    if (!(await within(env.ALL))) return new Response(null, { status: 429 });
    let q;
    try {
      const text = await request.text();
      q = text.length < 50000 && JSON.parse(text);
    } catch {}
    if (!q || typeof q !== "object") return new Response(null, { status: 400 });
    return Response.json(await act(env.DB, q, () => within(env.FEW)));
  },
  // Once a day: old invites, and people who stopped using it.
  async scheduled(_, env) {
    const old = "(SELECT id FROM people WHERE seen < ?1)", t = now();
    await env.DB.batch([
      env.DB.prepare("DELETE FROM invites WHERE at < ?1").bind(t - INVITE),
      env.DB.prepare(`DELETE FROM links WHERE a IN ${old} OR b IN ${old}`).bind(t - GONE),
      env.DB.prepare("DELETE FROM people WHERE seen < ?1").bind(t - GONE),
    ]);
  },
};
