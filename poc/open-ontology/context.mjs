import { EntityId, KvTriples, Triples, number, ref, string } from "@triplex-build/triplex";
import { Effect } from "effect";
import { makeOntologyRuntime } from "../src/index.ts";
import { validateSnapshot } from "./snapshot.mjs";

function snapshotOperations(snapshot, ir) {
  const objectTypes = new Map(ir.objectTypes.map((type) => [type.name, type]));
  const facts = snapshot.entities.flatMap(({ id, type, fields }) =>
    objectTypes.get(type).properties.filter(({ key }) => Object.hasOwn(fields, key))
      .map(({ key, valueType }) => {
        const value = fields[key];
        const encoded = valueType.kind === "ref" ? ref(EntityId.make(value))
          : valueType.kind === "number" ? number(value) : string(value);
        return { op: "assert", entityId: EntityId.make(id), entityType: type, attribute: key, value: encoded };
      }));
  for (const { type, from, to } of snapshot.links) {
    const id = `link:${type}:${from}:${to}`;
    const entityType = type.split("-").map((part) => part[0].toUpperCase() + part.slice(1)).join("") + "Link";
    for (const [direction, target] of [["from", from], ["to", to]]) {
      facts.push({
        op: "assert", entityId: EntityId.make(id), entityType,
        attribute: `:${type}/${direction}`, value: ref(EntityId.make(target)),
      });
    }
  }
  return facts;
}

export function withSnapshot(snapshot, release, use) {
  validateSnapshot(snapshot, release);
  const ir = JSON.parse(release.bytes);
  const runtime = makeOntologyRuntime(ir);
  const queries = new Map(ir.queryTypes.map(({ name, query }) => [name, query]));
  return Effect.runPromise(Effect.gen(function* () {
    const triples = yield* Triples;
    yield* triples.transact(snapshotOperations(snapshot, ir));
    return yield* use({
      runtime, triples,
      query(name, workId) {
        const query = queries.get(name);
        if (!query) throw new Error(`Unknown query: ${name}`);
        // Bind the named query to a validated Work key with a literal value.
        return Effect.map(runtime.query({
          ...query, where: [["?work", ":work/key", workId], ...query.where],
        }), (response) => response.results);
      },
    });
  }).pipe(Effect.provide(KvTriples.layer)));
}

export function resume(snapshot, release, workId) {
  if (!snapshot.entities.some(({ id, type }) => type === "Work" && id === workId)) {
    throw new Error(`Unknown work: ${workId}`);
  }
  return withSnapshot(snapshot, release, ({ query }) => Effect.gen(function* () {
    const objectives = yield* query("objectives", workId);
    const constraints = yield* query("constraints", workId);
    const decisions = yield* query("active-decisions", workId);
    const evidence = yield* query("decision-evidence", workId);
    const questions = yield* query("unresolved-questions", workId);
    const checkpoints = yield* query("checkpoints", workId);
    const proposals = yield* query("proposals", workId);
    const observations = yield* query("observations", workId);
    return {
      workId, revision: snapshot.revision, release: snapshot.release,
      mandatory: {
        objectives, constraints, decisions, questions,
        evidence: evidence.filter((row) => decisions.some((decision) => row["?decision"] === decision["?decision"])),
        checkpoint: checkpoints[0] ?? null,
      },
      optional: {
        proposals, observations,
        ...(release.id === "contextist@2" ? { deliveryRisks: yield* query("delivery-risks", workId) } : {}),
      },
    };
  }));
}
