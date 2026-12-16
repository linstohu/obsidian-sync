// Generates src/api/schema.d.ts from openapi.json (written by
// `obsync openapi`). With --check, fails when the committed file is stale.
import { readFile, writeFile } from "node:fs/promises";
import openapiTS, { astToString } from "openapi-typescript";

const root = new URL("../", import.meta.url);
const target = new URL("src/api/schema.d.ts", root);
const spec = JSON.parse(await readFile(new URL("openapi.json", root), "utf8"));
const header = "// Generated from web/openapi.json by `pnpm gen:api`. Do not edit.\n\n";
const output = header + astToString(await openapiTS(spec));

if (process.argv.includes("--check")) {
  const current = await readFile(target, "utf8").catch(() => "");
  if (current !== output) {
    console.error("src/api/schema.d.ts is stale; run `pnpm gen:api`");
    process.exit(1);
  }
} else {
  await writeFile(target, output);
}
