// End-to-end replication through obsync with the PouchDB modules LiveSync uses.
// Run via run.sh, which starts obsync and provisions the devices.
"use strict";
const PouchDB = require("pouchdb-core")
  .plugin(require("pouchdb-adapter-http"))
  .plugin(require("pouchdb-adapter-memory"))
  .plugin(require("pouchdb-replication"));

const [url, db, rwLogin, rwToken, roLogin, roToken] = process.argv.slice(2);
const remote = (username, password) =>
  new PouchDB(`${url}/${db}`, { auth: { username, password }, skip_setup: true });

let failures = 0;
const check = (name, ok, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${extra ? " — " + extra : ""}`);
  if (!ok) failures++;
};

(async () => {
  const rw = remote(rwLogin, rwToken);
  const ro = remote(roLogin, roToken);

  const info = await rw.info();
  check("db info through gateway", info.db_name === db);

  // PouchDB reads the server UUID from `/` before replicating.
  const basic = (u, p) => "Basic " + Buffer.from(`${u}:${p}`).toString("base64");
  const root = await fetch(`${url}/`, { headers: { authorization: basic(roLogin, roToken) } });
  const welcome = await root.json();
  check(
    "GET / answered by obsync",
    root.status === 200 && welcome.couchdb === "Welcome" && /^[0-9a-f]{32}$/.test(welcome.uuid) &&
      welcome.vendor?.name === "obsync" && !root.headers.get("server")?.includes("CouchDB"),
    JSON.stringify(welcome)
  );
  const anonymousRoot = await fetch(`${url}/`);
  check("GET / without credentials rejected", anonymousRoot.status === 401, `status=${anonymousRoot.status}`);
  const pouchId = await rw.id();
  check("PouchDB server id uses obsync uuid", pouchId.startsWith(welcome.uuid), pouchId);

  // Writer: documents shaped like LiveSync's (metadata + chunks), one attachment.
  const a = new PouchDB("a", { adapter: "memory" });
  const docs = [];
  for (let i = 0; i < 120; i++) docs.push({ _id: `h:chunk${i}`, type: "leaf", data: "x".repeat(200) + i });
  for (let i = 0; i < 30; i++) docs.push({ _id: `notes/file${i}.md`, type: "plain", children: [`h:chunk${i}`], mtime: Date.now() });
  docs.push({
    _id: "image.png", type: "newnote",
    _attachments: { "blob.bin": { content_type: "application/octet-stream", data: Buffer.from("binary-\u0000-data").toString("base64") } },
  });
  await a.bulkDocs(docs);
  const push = await a.replicate.to(rw, { batch_size: 50 });
  check("push 151 docs", push.ok && push.docs_written === 151, `written=${push.docs_written}`);

  // Reader: full pull, then a LiveSync-style selector pull, with checkpoints.
  const b = new PouchDB("b", { adapter: "memory" });
  const pull = await b.replicate.from(ro, { batch_size: 50 });
  check("read-only pull", pull.ok && pull.docs_written === 151, `written=${pull.docs_written}`);
  const att = await b.getAttachment("image.png", "blob.bin");
  check("attachment round trip", att.toString() === "binary-\u0000-data");
  const again = await b.replicate.from(ro);
  check("checkpoint resumes (nothing to fetch)", again.ok && again.docs_read === 0, `read=${again.docs_read}`);

  const c = new PouchDB("c", { adapter: "memory" });
  const sel = await c.replicate.from(ro, { selector: { type: { $ne: "leaf" } } });
  check("selector-filtered pull", sel.ok && sel.docs_written === 31, `written=${sel.docs_written}`);

  // Live pull (longpoll) receives a new change pushed by the writer.
  const received = new Promise((resolve) => {
    const live = b.replicate.from(ro, { live: true, retry: false, heartbeat: 10000 });
    live.on("change", (change) => {
      if (change.docs.some((d) => d._id === "notes/live.md")) { live.cancel(); resolve(true); }
    });
    live.on("error", (e) => { console.log("live error", e); resolve(false); });
    setTimeout(() => { live.cancel(); resolve(false); }, 15000);
  });
  await new Promise((r) => setTimeout(r, 1000));
  await a.put({ _id: "notes/live.md", type: "plain", children: [] });
  await a.replicate.to(rw);
  check("live longpoll delivers new change", await received);

  // Read-only device cannot write; nothing leaks through a failed push.
  const evil = new PouchDB("evil", { adapter: "memory" });
  await evil.put({ _id: "notes/evil.md", type: "plain" });
  try {
    const r = await evil.replicate.to(ro);
    check("read-only push refused", !r.ok || r.docs_written === 0, JSON.stringify(r.errors?.[0] ?? r.status));
  } catch (e) {
    check("read-only push refused", e.status === 403, `status=${e.status}`);
  }
  const leaked = await rw.get("notes/evil.md").then(() => true, () => false);
  check("no document written by read-only device", !leaked);

  // Design documents cannot be created, neither directly nor in bulk.
  const ddoc = await rw.put({ _id: "_design/chunks", views: {} }).then(() => 0, (e) => e.status);
  check("design doc PUT refused", ddoc === 403, `status=${ddoc}`);
  const bulk = await rw.bulkDocs([{ _id: "_design/x" }]).then(() => 0, (e) => e.status);
  check("design doc via _bulk_docs refused", bulk === 403, `status=${bulk}`);

  // Wrong token.
  // PouchDB's info() resolves with the error body instead of rejecting.
  const wrong = await remote(rwLogin, rwToken + "x").info();
  check("wrong token rejected", wrong.error === "unauthorized", JSON.stringify(wrong));
  const wrongPull = await new PouchDB("w", { adapter: "memory" })
    .replicate.from(remote(roLogin, roToken + "x")).then(() => 0, (e) => e.status);
  check("replication with wrong token fails", wrongPull === 401, `status=${wrongPull}`);

  console.log(failures === 0 ? "ALL PASSED" : `${failures} FAILED`);
  process.exit(failures === 0 ? 0 : 1);
})().catch((e) => { console.error("crashed:", e); process.exit(2); });
