// LiveSync's "overwrite the server with this device" through obsync: the
// request sequence of the plugin's rebuild (lock, destroy, set up, upload),
// allowed on an empty vault and refused once the vault holds data.
// Run via run.sh after replicate.js, which fills the data vault.
"use strict";
const PouchDB = require("pouchdb-core")
  .plugin(require("pouchdb-adapter-http"))
  .plugin(require("pouchdb-adapter-memory"))
  .plugin(require("pouchdb-replication"));

const [url, freshDb, freshLogin, freshToken, dataDb, dataRwLogin, dataRwToken, dataRoLogin, dataRoToken] =
  process.argv.slice(2);
// LiveSync opens the remote with setup enabled for rebuilds: GET /{db},
// and PUT /{db} only when that returns 404.
const remote = (db, username, password) =>
  new PouchDB(`${url}/${db}`, { auth: { username, password }, skip_setup: false });

let failures = 0;
const check = (name, ok, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${extra ? " — " + extra : ""}`);
  if (!ok) failures++;
};
const status = (promise) => promise.then(() => 200, (e) => e.status);

(async () => {
  // 1. Lock: the milestone lives in _local; a system document may exist.
  const before = remote(freshDb, freshLogin, freshToken);
  await before.put({ _id: "_local/obsydian_livesync_milestone", locked: true });
  await before.put({ _id: "syncinfo", type: "syncinfo", data: "seed" });

  // 2. Destroy: obsync resets the empty vault through the reconciler.
  const destroyed = await before.destroy().then((r) => r, (e) => e);
  check("empty vault: destroy accepted", destroyed && destroyed.ok === true, JSON.stringify(destroyed));

  // 3. Set up again and upload, as the rebuild does.
  const after = remote(freshDb, freshLogin, freshToken);
  const info = await after.info();
  check("database back and empty", info.db_name === freshDb && info.doc_count === 0, `doc_count=${info.doc_count}`);
  const milestone = await status(after.get("_local/obsydian_livesync_milestone"));
  check("old _local documents gone", milestone === 404, `status=${milestone}`);
  const created = await fetch(`${url}/${freshDb}`, {
    method: "PUT",
    headers: { authorization: "Basic " + Buffer.from(`${freshLogin}:${freshToken}`).toString("base64") },
  });
  check("PUT /{db} answers file_exists", created.status === 412, `status=${created.status}`);
  await after.put({ _id: "_local/obsidian_livesync_sync_parameters", salt: "s" });
  const local = new PouchDB("rebuild-source", { adapter: "memory" });
  const docs = [];
  for (let i = 0; i < 20; i++) docs.push({ _id: `h:r${i}`, type: "leaf", data: `chunk ${i}` });
  await local.bulkDocs(docs);
  const pushed = await local.replicate.to(after);
  check("upload after rebuild", pushed.ok && pushed.docs_written === 20, `written=${pushed.docs_written}`);

  // 4. Now the vault holds data: a second overwrite from a device is refused.
  const again = await after.destroy().then((r) => r, (e) => e);
  check(
    "vault with data: destroy refused",
    again.status === 403 && /administrator/.test(again.reason || ""),
    `status=${again.status} reason=${again.reason}`
  );
  const kept = await remote(freshDb, freshLogin, freshToken).info();
  check("data kept after refusal", kept.doc_count === 20, `doc_count=${kept.doc_count}`);

  // 5. The data vault (filled by replicate.js) and read-only devices.
  const data = await status(remote(dataDb, dataRwLogin, dataRwToken).destroy());
  check("data vault: destroy refused", data === 403, `status=${data}`);
  const readOnly = await status(remote(dataDb, dataRoLogin, dataRoToken).destroy());
  check("read-only device: destroy refused", readOnly === 403, `status=${readOnly}`);

  console.log(failures === 0 ? "ALL PASSED" : `${failures} FAILED`);
  process.exit(failures === 0 ? 0 : 1);
})().catch((e) => { console.error("crashed:", e); process.exit(2); });
