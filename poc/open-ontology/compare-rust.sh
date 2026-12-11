#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
  echo "Usage: sh compare-rust.sh <pinned Open Ontology checkout>" >&2
  exit 2
fi

upstream=$(CDPATH= cd -- "$1" && pwd)
poc=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
cd -- "$poc/../.."
scratch=$(mktemp -d "${TMPDIR:-/tmp}/contextist-parity.XXXXXX")
trap 'rm -rf -- "$scratch"' EXIT

sh "$poc/run.sh" "$upstream" demo > "$scratch/triplex.json"
sh "$poc/run.sh" "$upstream" ir-v1 > "$scratch/v1.json"
sh "$poc/run.sh" "$upstream" ir-v2 > "$scratch/v2.json"

run_rust() {
  cargo run --locked --quiet -- "$@"
}

db="$scratch/store.db"
v2_digest=sha256:4039d5168bd2adb1cd5b7530d3a64af76e2d3ef39bc1c2fd74be7e9491c13bc8
run_rust import "$db" catalog "$poc/fixtures/context-v1.json" > "$scratch/head.json"
run_rust check-ir "$db" catalog 4 "$scratch/v1.json" > "$scratch/before.json"
run_rust publish "$db" contextist@2 "$v2_digest" "$scratch/v2.json" > /dev/null
approval=$(run_rust approve "$db" catalog local-operator contextist@2 "$v2_digest")
preparation=$(run_rust prepare "$db" catalog local-operator "$approval" 4 1)
cat > "$scratch/activate.json" <<JSON
{"expected":{"revision":4,"generation":1},"command_id":"parity-activate","actor":"local-operator","change":{"type":"activate","preparation":$preparation}}
JSON
run_rust commit-as "$db" catalog local-operator "$scratch/activate.json" > "$scratch/head.json"
run_rust check-ir "$db" catalog 5 "$scratch/v2.json" > "$scratch/after.json"

node - "$scratch" <<'JS'
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const read = (name) => JSON.parse(readFileSync(join(process.argv[2], name + ".json"), "utf8"));
const triplex = read("triplex");

function normalize(value) {
  if (Array.isArray(value)) {
    return value.map(normalize).sort((a, b) => JSON.stringify(a).localeCompare(JSON.stringify(b)));
  }
  if (value && typeof value === "object") {
    return Object.fromEntries(Object.keys(value).sort().map((key) => [key, normalize(value[key])]));
  }
  return value;
}

for (const key of ["before", "after"]) {
  assert.deepEqual(normalize(read(key)), normalize(triplex[key]));
}
assert.deepEqual(read("before").mandatory, read("after").mandatory);
console.log("V1 and V2 handoffs match across native Rust queries, the compiled IR adapter, and Triplex.");
JS
