// Per-device limits (docs/04 §7) as a device sees them: 429 with
// Retry-After, long-poll slots released when a feed ends, and PouchDB live
// replication with `retry: true` (as LiveSync uses it) recovering from 429.
// Run via run.sh after replicate.js.
"use strict";
const PouchDB = require("pouchdb-core")
  .plugin(require("pouchdb-adapter-http"))
  .plugin(require("pouchdb-adapter-memory"))
  .plugin(require("pouchdb-replication"));

const [url, db, rwLogin, rwToken, roLogin, roToken] = process.argv.slice(2);
const basic = (u, p) => "Basic " + Buffer.from(`${u}:${p}`).toString("base64");
const rwAuth = { authorization: basic(rwLogin, rwToken) };
const roAuth = { authorization: basic(roLogin, roToken) };
const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

let failures = 0;
const check = (name, ok, extra = "") => {
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${extra ? " — " + extra : ""}`);
  if (!ok) failures++;
};

(async () => {
  // Long-poll feeds: the default allows 2 per device at once.
  const feed = () => {
    const controller = new AbortController();
    const response = fetch(`${url}/${db}/_changes?feed=longpoll&since=now&timeout=20000`, {
      headers: roAuth,
      signal: controller.signal,
    });
    return { controller, response };
  };
  const first = feed();
  const second = feed();
  await sleep(300);
  const third = await feed().response;
  check("third long-poll feed refused", third.status === 429, `status=${third.status} retry-after=${third.headers.get("retry-after")}`);
  first.controller.abort();
  await first.response.then((r) => r.body?.cancel()).catch(() => {});
  await sleep(300);
  const fourth = feed();
  // CouchDB sends a long-poll feed's headers at once, so 200 means admitted.
  const admitted = await fourth.response.then((r) => r.status);
  check("a closed feed frees its slot", admitted === 200, `status=${admitted}`);
  for (const open of [second, fourth]) open.controller.abort();
  await sleep(300);

  // Rate: the default allows a burst of 200, then 20 per second.
  let limited;
  for (let i = 0; i < 400 && !limited; i++) {
    const response = await fetch(`${url}/${db}`, { headers: rwAuth });
    await response.arrayBuffer();
    if (response.status === 429) limited = response;
  }
  check(
    "burst beyond the limit gets 429 with Retry-After",
    limited && Number(limited.headers.get("retry-after")) >= 1,
    limited ? `retry-after=${limited.headers.get("retry-after")}` : "never limited"
  );

  // While the device is limited, LiveSync-style live replication retries.
  for (let i = 0; i < 50; i++) await (await fetch(`${url}/${db}`, { headers: rwAuth })).arrayBuffer();
  const local = new PouchDB("limits-local", { adapter: "memory" });
  await local.put({ _id: "limits-probe", at: Date.now() });
  const remote = new PouchDB(`${url}/${db}`, {
    auth: { username: rwLogin, password: rwToken },
    skip_setup: true,
  });
  let sawError = false;
  const push = local.replicate
    .to(remote, { live: true, retry: true, back_off_function: (delay) => (delay ? Math.min(delay * 2, 2000) : 250) })
    .on("error", () => (sawError = true));
  let arrived = false;
  for (let i = 0; i < 40 && !arrived; i++) {
    await sleep(250);
    const doc = await fetch(`${url}/${db}/limits-probe`, { headers: roAuth });
    await doc.arrayBuffer();
    arrived = doc.status === 200;
  }
  push.cancel();
  check("live replication with retry recovers from 429", arrived && !sawError, `arrived=${arrived} fatal=${sawError}`);

  if (failures) {
    console.log(`${failures} FAILED`);
    process.exit(1);
  }
  console.log("ALL PASSED");
})().catch((error) => {
  console.error(error);
  process.exit(1);
});
