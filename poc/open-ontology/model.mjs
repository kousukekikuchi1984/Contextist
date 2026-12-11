import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";
import { isDeepStrictEqual } from "node:util";
import { checkFormaSource } from "../scripts/check-model.ts";

const v1 = await readFile(new URL("ontology/v1.lisp", import.meta.url), "utf8");
const extension = await readFile(new URL("ontology/v2-extension.lisp", import.meta.url), "utf8");

export function compileRelease(source, version) {
  const checked = checkFormaSource(source, { name: "contextist", version });
  if (!checked.ok || checked.diagnostics.length) {
    throw new Error(checked.diagnostics.map(({ line, col, message }) =>
      `${line ?? "?"}:${col ?? "?"}: ${message}`).join("\n"));
  }
  const bytes = JSON.stringify(checked.ir);
  return {
    id: `contextist@${version}`,
    digest: `sha256:${createHash("sha256").update(bytes).digest("hex")}`,
    bytes,
  };
}

export const releases = Object.freeze({
  v1: Object.freeze(compileRelease(v1, "1")),
  v2: Object.freeze(compileRelease(v1 + "\n" + extension, "2")),
});

export function releaseBinding({ id, digest }) {
  return { id, digest };
}

// A conservative check for this additive experiment, over exact declaration shapes.
export function assertAdditive(previous, candidate) {
  const oldIR = JSON.parse(previous.bytes);
  const newIR = JSON.parse(candidate.bytes);
  for (const group of ["objectTypes", "linkTypes", "actionTypes", "queryTypes"]) {
    const declarations = new Map(newIR[group].map((item) => [item.name, item]));
    for (const item of oldIR[group]) {
      if (!isDeepStrictEqual(item, declarations.get(item.name))) {
        throw new Error(`Changed ${group} declaration: ${item.name}`);
      }
    }
  }
}
