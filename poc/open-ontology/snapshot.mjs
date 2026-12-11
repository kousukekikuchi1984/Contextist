import { assertAdditive, releaseBinding, releases } from "./model.mjs";

function ensure(condition, message) {
  if (!condition) throw new Error(message);
}

function scope(entity) {
  if (entity.type === "Work") return entity.id;
  return Object.entries(entity.fields).find(([key]) => key.endsWith("/work"))?.[1];
}

// Validates the subset used by these releases, prior to loading any facts.
export function validateSnapshot(snapshot, release) {
  ensure(snapshot.release?.id === release.id && snapshot.release?.digest === release.digest,
    "Snapshot ontology binding mismatch");
  ensure(Number.isSafeInteger(snapshot.revision) && snapshot.revision > 0 &&
    snapshot.parent === snapshot.revision - 1, "Invalid snapshot revision");
  const ir = JSON.parse(release.bytes);
  const types = new Map(ir.objectTypes.map((type) => [type.name, type]));
  const relations = new Map(ir.linkTypes.map((type) => [type.name, type]));
  const entities = new Map(snapshot.entities.map((entity) => [entity.id, entity]));
  ensure(entities.size === snapshot.entities.length, "Duplicate entity ID");
  for (const { id, type, fields } of snapshot.entities) {
    ensure(typeof id === "string" && /^[a-z][a-z0-9-]*$/.test(id), `Invalid entity ID: ${id}`);
    const schema = types.get(type);
    ensure(schema, `Unknown entity type: ${type}`);
    for (const key of Object.keys(fields)) {
      ensure(schema.properties.some((property) => property.key === key), `Unknown field: ${id} ${key}`);
    }
    for (const { key, required, cardinality, valueType } of schema.properties) {
      const present = Object.hasOwn(fields, key);
      ensure(present || !required, `Missing required field: ${id} ${key}`);
      if (!present) continue;
      const value = fields[key];
      ensure(cardinality === "one", `Unsupported cardinality: ${key}`);
      switch (valueType.kind) {
        case "ref":
          ensure(entities.get(value)?.type === valueType.target, `Invalid reference: ${id} ${key}`);
          break;
        case "string":
          ensure(typeof value === "string", `Invalid string: ${id} ${key}`);
          break;
        case "number":
          ensure(Number.isFinite(value), `Invalid number: ${id} ${key}`);
          break;
        default:
          throw new Error(`Unsupported property type: ${key}`);
      }
    }
    if (type === "Work") ensure(fields[":work/key"] === id, `Invalid work key: ${id}`);
    if (type === "Checkpoint") {
      const revision = fields[":checkpoint/revision"];
      ensure(Number.isSafeInteger(revision) && revision > 0 && revision <= snapshot.revision,
        `Invalid checkpoint revision: ${id}`);
    }
    if (type === "OpenQuestion") {
      ensure(["open", "resolved"].includes(fields[":open-question/state"]), `Invalid question state: ${id}`);
    }
  }

  const seen = new Set();
  const outgoing = new Map();
  for (const { type, from, to } of snapshot.links) {
    const relation = relations.get(type);
    const source = entities.get(from);
    const target = entities.get(to);
    ensure(relation && source?.type === relation.from && target?.type === relation.to,
      `Invalid relation endpoints: ${type} ${from} → ${to}`);
    ensure(relation.properties.length === 0, `Unsupported relation properties: ${type}`);
    ensure(target.type === "Actor" || scope(source) === scope(target), `Cross-work relation: ${type}`);
    const key = JSON.stringify([type, from, to]);
    ensure(!seen.has(key), `Duplicate relation: ${key}`);
    seen.add(key);
    const byType = outgoing.get(from) ?? new Map();
    const targets = byType.get(type) ?? new Set();
    targets.add(to);
    byType.set(type, targets);
    outgoing.set(from, byType);
  }

  const visited = new Set();
  const visiting = new Set();
  function visitDecision(id) {
    if (visited.has(id)) return;
    ensure(!visiting.has(id), `Supersession cycle: ${id}`);
    const links = outgoing.get(id);
    ensure(links?.has("supports") && links.has("authorized-by"), `Incomplete confirmed decision: ${id}`);
    visiting.add(id);
    for (const prior of links.get("supersedes") ?? []) visitDecision(prior);
    visiting.delete(id);
    visited.add(id);
  }
  for (const { id, type } of snapshot.entities) {
    if (type === "Decision") visitDecision(id);
  }
}

export function migrateToV2(snapshot) {
  const { v1, v2 } = releases;
  validateSnapshot(snapshot, v1);
  assertAdditive(v1, v2);
  const next = structuredClone(snapshot);
  next.parent = snapshot.revision;
  next.revision = snapshot.revision + 1;
  next.release = releaseBinding(v2);
  for (const { id, type, fields } of snapshot.entities) {
    if (type !== "Observation" || fields[":observation/category"] !== "delivery-risk") continue;
    const evidence = snapshot.links.filter((link) => link.type === "documented-by" && link.from === id);
    ensure(evidence.length > 0, `Cannot migrate undocumented delivery risk: ${id}`);
    const risk = `risk-${id}`;
    next.entities.push({
      id: risk, type: "DeliveryRisk", fields: {
        ":delivery-risk/work": fields[":observation/work"],
        ":delivery-risk/summary": fields[":observation/text"],
      },
    });
    next.links.push({ type: "derived-from", from: risk, to: id });
    for (const { to } of evidence) next.links.push({ type: "substantiated-by", from: risk, to });
  }
  validateSnapshot(next, v2);
  return next;
}
