import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { resume } from "./context.mjs";
import { releaseBinding, releases } from "./model.mjs";
import { migrateToV2 } from "./snapshot.mjs";

const { v1, v2 } = releases;
const mode = process.argv[2];
if (mode === "--ir-v1" || mode === "--ir-v2") {
  process.stdout.write(mode === "--ir-v1" ? v1.bytes : v2.bytes);
} else if (mode === "--releases") {
  console.log(JSON.stringify([releaseBinding(v1), releaseBinding(v2)], null, 2));
} else {
  const legacy = JSON.parse(await readFile(new URL("fixtures/context-v1.json", import.meta.url), "utf8"));
  const directory = await mkdtemp(join(tmpdir(), "contextist-demo-"));
  try {
    const output = join(directory, "context-v2.json");
    await writeFile(output, JSON.stringify(migrateToV2(legacy)), { flag: "wx" });
    const migrated = JSON.parse(await readFile(output, "utf8"));
    console.log(JSON.stringify({
      before: await resume(legacy, v1, "catalog"),
      after: await resume(migrated, v2, "catalog"),
    }, null, 2));
  } finally {
    await rm(directory, { recursive: true });
  }
}
