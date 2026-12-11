import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { EntityId, KvTriples, Triples, ref, string } from "@triplex-build/triplex";
import { Effect } from "effect";
import { checkFormaSource } from "../scripts/check-model.ts";
import { makeOntologyRuntime } from "../src/index.ts";

const source = await readFile(new URL("provenance.lisp", import.meta.url), "utf8");
const options = { name: "contextist-provenance-alignment", version: "1" };
const model = checkFormaSource(source, options);
assert(model.ok && !model.diagnostics.length, JSON.stringify(model.diagnostics));
const imported = checkFormaSource('(import "http://www.w3.org/ns/prov-o")', options);
assert.equal(imported.ok, false, "external ontology imports are outside the pinned adapter");
assert.match(imported.diagnostics.map(({ message }) => message).join("\n"), /library|import/i);
const canonicalName = checkFormaSource("(define-entity http://www.w3.org/ns/prov#Entity)", options);
assert.equal(canonicalName.ok, false, "a canonical class IRI is not a Forma entity name");

const base = "https://example.org/contextist/";
const entities = [
  ["planner", "Agent", { ":agent/iri": string(base + "planner") }],
  ["operator", "Agent", { ":agent/iri": string(base + "operator") }],
  ["review", "Evidence", { ":evidence/iri": string(base + "review") }],
  ["evaluation", "DecisionActivity", {
    ":decision-activity/iri": string(base + "evaluation"),
    ":decision-activity/associated-with": ref(EntityId.make("planner")),
    ":decision-activity/used": ref(EntityId.make("review")),
  }],
  ["decision", "DecisionRecord", {
    ":decision-record/iri": string(base + "decision"),
    ":decision-record/generated-by": ref(EntityId.make("evaluation")),
    ":decision-record/authorized-by": ref(EntityId.make("operator")),
  }],
];
const runtime = makeOntologyRuntime(JSON.parse(JSON.stringify(model.ir)));
const rows = await Effect.runPromise(Effect.gen(function* () {
  const triples = yield* Triples;
  yield* triples.transact(entities.flatMap(([id, type, attributes]) =>
    Object.entries(attributes).map(([attribute, value]) => ({
      op: "assert", entityId: EntityId.make(id), entityType: type, attribute, value,
    }))));
  return (yield* runtime.query("decision-provenance")).results;
}).pipe(Effect.provide(KvTriples.layer)));
assert.equal(rows.length, 1);
assert.notEqual(rows[0]["?agent"], rows[0]["?authorizer"]);
console.log(JSON.stringify(rows));
