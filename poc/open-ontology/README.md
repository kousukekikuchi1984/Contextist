# Open Ontology proof of concept

Run these commands from the Contextist repository root with Git, Node 22+, and pnpm 10.11.0.

```sh
git clone https://github.com/bjacobso/open-ontology.git /tmp/contextist-open-ontology
git -C /tmp/contextist-open-ontology checkout --detach c8a95ffd4ba4e337d191396b53c2010a5a61c268
(cd /tmp/contextist-open-ontology && pnpm install --frozen-lockfile --ignore-scripts)

sh poc/open-ontology/run.sh /tmp/contextist-open-ontology test
sh poc/open-ontology/run.sh /tmp/contextist-open-ontology demo
sh poc/open-ontology/run.sh /tmp/contextist-open-ontology releases
```

Use any writable checkout path in place of `/tmp/contextist-open-ontology`. The runner stages the PoC in a temporary subdirectory of that checkout so Node resolves its locked dependencies. It removes the staged files on exit. Tested on macOS with Node 25.9.0 and pnpm 10.11.0. No remote service or credentials are used by the PoC.

## What to expect

- V1 reads [context revision 4](fixtures/context-v1.json) under its stored release ID and SHA-256 digest. The catalog handoff includes operational objectives, both applicable constraints, the active decision and its evidence, the unresolved question, and the latest checkpoint. Another work in the same fixture has its own context. The accounting freeze is included even though the decision has no link to it and the checkpoint is about reviewing a catalog preview.
- V2 compiles [the V1 model](ontology/v1.lisp) plus [a delivery-risk extension](ontology/v2-extension.lisp). The migration derives a risk from a categorized observation, retains its evidence and lineage, and writes revision 5 under the V2 release binding. The demo and tests read the resulting file and query it through a fresh in-memory host. The legacy fixture stays readable under V1. The demo prints both handoffs.
- Tests compare mandatory handoff results and existing supplemental queries across the migration. They also exercise malformed declarations and facts, write validation and command deduplication, and a syntactically valid query edit that would return resolved questions during handoff.

The release digest is over the exact UTF-8 JSON IR produced by the pinned compiler, with no trailing newline. The `releases` command prints the identifiers. The fixture and migration carry those bindings explicitly. The local host serves one snapshot per load. The file round-trip verifies data transformation and reload. Production durability, write concurrency, authorization, and atomic activation remain unverified. See the [technical investigation](../../docs/research/open-ontology.md) for the tested upstream boundaries.

The [PROV-O alignment experiment](../ontology-reuse/README.md) compares a provenance query with an RDF projection and exercises SHACL and OWL-RL separately.
