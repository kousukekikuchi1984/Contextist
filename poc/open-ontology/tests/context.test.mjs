import assert from "node:assert/strict";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { Effect } from "effect";
import { resume, withSnapshot } from "../context.mjs";
import { assertAdditive, compileRelease, releaseBinding, releases } from "../model.mjs";
import { migrateToV2, validateSnapshot } from "../snapshot.mjs";

const { v1, v2 } = releases;
const source = await readFile(new URL("../ontology/v1.lisp", import.meta.url), "utf8");
const fixture = new URL("../fixtures/context-v1.json", import.meta.url);
const readLegacy = async () => JSON.parse(await readFile(fixture, "utf8"));

test("V1 resumes work using explicit relationships, including the accounting freeze", async () => {
  const legacy = await readLegacy();
  const { mandatory, optional, revision, release } = await resume(legacy, v1, "catalog");
  assert.equal(revision, 4);
  assert.deepEqual(release, legacy.release);
  assert.deepEqual(mandatory.objectives.map((row) => row["?objective"]), ["objective-preview"]);
  assert.deepEqual(mandatory.constraints.map((row) => row["?constraint"]).sort(),
    ["constraint-rollout", "constraint-window"]);
  assert.match(mandatory.constraints.find((row) => row["?constraint"] === "constraint-window")["?text"],
    /accounting freeze/);
  assert.deepEqual(mandatory.decisions.map((row) => [row["?decision"], row["?objective"], row["?authorizer"]]),
    [["decision-sample", "objective-preview", "mira"]]);
  assert.deepEqual(mandatory.evidence, [{
    "?decision": "decision-sample", "?evidence": "evidence-review", "?source": "artifact:preview-review/4",
  }]);
  assert.deepEqual(mandatory.questions.map((row) => row["?question"]), ["question-owner"]);
  assert.equal(mandatory.checkpoint["?checkpoint"], "checkpoint-preview");
  assert.equal(mandatory.checkpoint["?revision"], 4);
  assert.match(mandatory.checkpoint["?nextStep"], /create a preview/);
  assert.deepEqual(optional.proposals.map((row) => row["?proposal"]), ["proposal-preview-url"]);
  assert.deepEqual(optional.observations.map((row) => row["?observation"]), ["observation-delay"]);

  const billing = await resume(legacy, v1, "billing");
  assert.deepEqual(billing.mandatory.constraints.map((row) => row["?constraint"]), ["constraint-billing"]);
  assert.deepEqual(billing.mandatory.decisions, []);
  assert.equal(billing.mandatory.checkpoint, null);
  assert.throws(() => resume(legacy, v1, "unknown"), /Unknown work/);
});

test("migrates the saved V1 data, reopens V2 and preserves legacy query results", async (t) => {
  const legacy = await readLegacy();
  const before = await resume(legacy, v1, "catalog");
  assertAdditive(v1, v2);

  const directory = await mkdtemp(join(tmpdir(), "contextist-tests-"));
  t.after(() => rm(directory, { recursive: true }));
  const output = join(directory, "context-v2.json");
  await writeFile(output, JSON.stringify(migrateToV2(legacy)), { flag: "wx" });
  const migrated = JSON.parse(await readFile(output, "utf8"));
  assert.equal(migrated.parent, legacy.revision);
  assert.equal(migrated.revision, 5);
  assert.deepEqual(migrated.entities.slice(0, legacy.entities.length), legacy.entities);
  assert.deepEqual(migrated.links.slice(0, legacy.links.length), legacy.links);
  assert.throws(() => validateSnapshot(legacy, v2), /binding mismatch/);
  assert.throws(() => validateSnapshot(migrated, v1), /binding mismatch/);

  const after = await resume(migrated, v2, "catalog");
  assert.deepEqual(after.mandatory, before.mandatory);
  assert.deepEqual(after.optional.proposals, before.optional.proposals);
  assert.deepEqual(after.optional.observations, before.optional.observations);
  assert.deepEqual(after.optional.deliveryRisks, [{
    "?risk": "risk-observation-delay", "?summary": "The supplier export may arrive after the preview window.",
    "?observation": "observation-delay", "?evidence": "evidence-review", "?source": "artifact:preview-review/4",
  }]);
  assert.deepEqual((await resume(migrated, v2, "billing")).optional.deliveryRisks, []);
  assert.deepEqual(await readLegacy(), legacy);
  assert.deepEqual(await resume(legacy, v1, "catalog"), before);
});

test("rejects invalid declarations and detects a valid but incompatible query edit", async () => {
  const legacy = await readLegacy();

  assert.throws(() => compileRelease(source + "\n(define-relation bad Work Missing)", "bad"),
    /\d+:1: Link bad has unknown endpoints Work -> Missing/);
  assert.throws(() => compileRelease(source + "\n(define-entity Work)", "bad"),
    /Duplicate ontology declaration Work/);
  const changed = compileRelease(source.replace(
    '["?question" ":open-question/state" "open"]',
    '["?question" ":open-question/state" "resolved"]',
  ), "changed");
  assert.throws(() => assertAdditive(v1, changed), /Changed queryTypes declaration: unresolved-questions/);
  const experimental = { ...legacy, release: releaseBinding(changed) };
  const { mandatory } = await resume(experimental, changed, "catalog");
  assert.deepEqual(mandatory.questions.map((row) => row["?question"]), ["question-format"]);

  // Simulate reusing the same human-readable version under a different digest.
  const rebound = compileRelease(source.replace('"open"', '"closed"'), "1");
  assert.equal(rebound.id, v1.id);
  assert.notEqual(rebound.digest, v1.digest);
  assert.throws(() => validateSnapshot(legacy, rebound), /binding mismatch/);
});

test("rejects invalid instance facts before loading and refuses a lossy migration", async () => {
  const legacy = await readLegacy();
  const malformed = structuredClone(legacy);
  delete malformed.entities.find(({ id }) => id === "constraint-window").fields[":constraint/text"];
  assert.throws(() => validateSnapshot(malformed, v1), /Missing required field/);
  malformed.entities = legacy.entities;
  malformed.links.push({ type: "supports", from: "decision-sample", to: "constraint-window" });
  assert.throws(() => validateSnapshot(malformed, v1), /Invalid relation endpoints/);
  malformed.links.pop();
  malformed.links.push({ type: "governed-by", from: "decision-sample", to: "constraint-billing" });
  assert.throws(() => validateSnapshot(malformed, v1), /Cross-work relation/);
  malformed.links.pop();
  malformed.links.push({ type: "supersedes", from: "decision-full", to: "decision-sample" });
  assert.throws(() => validateSnapshot(malformed, v1), /Supersession cycle/);

  const undocumented = structuredClone(legacy);
  undocumented.links = undocumented.links.filter(({ type }) => type !== "documented-by");
  assert.throws(() => migrateToV2(undocumented), /Cannot migrate undocumented delivery risk/);
  assert.deepEqual(await readLegacy(), legacy);
});

test("a typed action writes its facts together and rejects repeated command IDs", async () => {
  const legacy = await readLegacy();
  const result = await withSnapshot(legacy, v1, ({ runtime, query, triples }) => Effect.gen(function* () {
    const options = { actor: "agent-session-b", commandId: "handoff-observation", now: 1_800_000_000_000 };
    const input = { id: "observation-handoff", work: "catalog", text: "Preview approved for staging.", category: "progress" };
    const before = yield* query("observations", "catalog");
    const badInput = yield* Effect.exit(runtime.invoke("record-observation", { ...input, category: 42 }, options));
    const afterBadInput = yield* query("observations", "catalog");
    yield* runtime.invoke("record-observation", input, options);
    const repeated = yield* Effect.exit(runtime.invoke("record-observation",
      { ...input, text: "A repeated command must leave the earlier record intact." }, options));
    const after = yield* query("observations", "catalog");
    const receipt = yield* triples.transactionByCommand(options.commandId);
    return { before, badInput, afterBadInput, repeated, after, receipt };
  }));
  assert.deepEqual(result.afterBadInput, result.before);
  assert.equal(result.badInput._tag, "Failure");
  assert.equal(result.repeated._tag, "Failure");
  assert.match(String(result.repeated.cause), /CommandAlreadyCommitted/);
  assert.equal(result.receipt.actor, "agent-session-b");
  assert.equal(result.receipt.changes.length, 3);
  assert.deepEqual(result.after.find((row) => row["?observation"] === "observation-handoff"), {
    "?observation": "observation-handoff", "?category": "progress", "?text": "Preview approved for staging.",
  });
});

test("the plain action host does not enforce reference targets or single-valued fields", async () => {
  const legacy = await readLegacy();
  const result = await withSnapshot(legacy, v1, ({ runtime, triples }) => Effect.gen(function* () {
    const input = { id: "observation-probe", work: "absent-work", text: "First", category: "probe" };
    yield* runtime.invoke("record-observation", input, { commandId: "probe:first" });
    yield* runtime.invoke("record-observation", { ...input, text: "Second" }, { commandId: "probe:second" });
    return (yield* triples.queryAll({
      find: ["?work", "?text"],
      where: [["observation-probe", ":observation/work", "?work"],
        ["observation-probe", ":observation/text", "?text"]],
    })).results;
  }));
  assert.deepEqual(result.map((row) => [row["?work"], row["?text"]]).sort(),
    [["absent-work", "First"], ["absent-work", "Second"]]);
});
