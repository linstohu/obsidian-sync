// Starts obsync for the console tests: a fresh control store in a temporary
// directory, the real CouchDB from OBSYNC_TEST_COUCHDB_URL, and the console
// from web/dist (debug builds serve it from disk). The generated initial
// administrator password is read from obsync's stderr.
import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

export const SYNC_URL = "http://127.0.0.1:18082";
export const ADMIN_URL = "http://127.0.0.1:18083";
/** Short, so the tests can wait it out and see the password prompt. */
export const REAUTH_WINDOW_MS = 2_000;
/** The password console.spec.ts sets at first sign-in; later specs use it. */
export const NEW_PASSWORD = "e2e correct horse battery staple";

const root = resolve(import.meta.dirname, "../..");

function config(work: string, couch: URL): string {
  const base = new URL(couch.href);
  base.username = "";
  base.password = "";
  return `
[sync]
listen = "127.0.0.1:18082"
public_url = "${SYNC_URL}"
# security.spec.ts sends X-Forwarded-For to act from several addresses.
trusted_proxies = ["127.0.0.1/32"]
[admin]
listen = "127.0.0.1:18083"
access = "private"
allowed_cidrs = ["127.0.0.1/32"]
reauth_window = "${REAUTH_WINDOW_MS / 1000}s"
[couchdb]
url = "${base.href}"
admin_user = "${decodeURIComponent(couch.username)}"
admin_password_file = "${work}/secrets/couchdb_admin_password"
[storage]
path = "${work}/data/obsync.db"
master_key_file = "${work}/data/master_key"
`;
}

async function waitFor<T>(what: string, probe: () => Promise<T | undefined>): Promise<T> {
  for (let attempt = 0; attempt < 120; attempt++) {
    const value = await probe().catch(() => undefined);
    if (value !== undefined) return value;
    await new Promise((done) => setTimeout(done, 250));
  }
  throw new Error(`timed out waiting for ${what}`);
}

export default async function setup() {
  const url = process.env.OBSYNC_TEST_COUCHDB_URL;
  if (!url)
    throw new Error("set OBSYNC_TEST_COUCHDB_URL, e.g. http://admin:devpass@127.0.0.1:15984");
  const couch = new URL(url);

  const work = mkdtempSync(join(tmpdir(), "obsync-console-e2e-"));
  mkdirSync(join(work, "secrets"), { mode: 0o700 });
  writeFileSync(
    join(work, "secrets/couchdb_admin_password"),
    `${decodeURIComponent(couch.password)}\n`,
    {
      mode: 0o600,
    },
  );
  writeFileSync(join(work, "config.toml"), config(work, couch));

  execFileSync("cargo", ["build", "-q", "-p", "obsync"], { cwd: root, stdio: "inherit" });
  const binary = join(root, "target/debug/obsync");
  let stderr = "";
  const server: ChildProcess = spawn(binary, ["serve"], {
    env: { ...process.env, OBSYNC_CONFIG: join(work, "config.toml") },
    stdio: ["ignore", "ignore", "pipe"],
  });
  server.stderr?.on("data", (chunk: Buffer) => {
    stderr += chunk.toString();
  });

  const password = await waitFor(
    "the generated administrator password",
    async () => stderr.match(/^\s+password: (\S+)$/m)?.[1],
  );
  // Listening comes before CouchDB is ready (docs/02 §4.5): wait for both.
  await waitFor("obsync to become ready", async () =>
    stderr.includes("obsync ready") ? true : undefined,
  );
  await waitFor("the admin listener", async () =>
    (await fetch(`${ADMIN_URL}/healthz`)).ok ? true : undefined,
  );
  process.env.E2E_ADMIN_PASSWORD = password;
  process.env.E2E_WORK = work;

  return async () => {
    server.kill("SIGTERM");
    await new Promise((done) => server.once("exit", done));
    writeFileSync(join(work, "serve.log"), stderr);
    console.log(`obsync output: ${join(work, "serve.log")}`);
  };
}
