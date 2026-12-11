# ADR 0001 · Ontology foundation for Contextist

**Status** Proposed for the next experiment

## Decision under consideration

Use Open Ontology as an executable reference. Take a small native Rust core with explicit version and transaction semantics forward as the baseline (C). Keep build-time Forma compilation with a Contextist-owned artifact profile (B) as a bounded interoperability experiment. The repository does not commit to a production ontology language or store.

## Alternatives

### A · Open Ontology in the runtime

Forma, the TypeScript DSL, first-class relations, named Datalog, and atomic action plans provide the richest working surface immediately. The application controls its agent integration, but the ontology evaluator depends on Node, Effect, and a compatible Triplex host. A Rust service would need a sidecar or language boundary. The tested in-memory host and its model checker leave persistence, authorization, mandatory context policy, and activation to the application. The local transaction and idempotency behavior is useful, while a formal refinement argument would have to cover both the adapter and host. Upstream is pre-release and the pinned checkout patches Triplex for Effect compatibility.

### B · Open Ontology at build time, Rust at runtime

Compile Forma offline and lower a small, explicitly versioned subset of the JSON IR to native types, relation declarations, and a restricted query profile. Node and pnpm are build tools. Preserve authoring ergonomics and executable TypeScript fixtures while keeping persistence and concurrency native. Expect work on schema validation at the artifact boundary, normalization, Datalog semantics, error mapping, and cross-runtime test vectors. A small profile is easier to specify in Lean and evolve with a compatibility policy. Upstream additions can be useful when deliberately mapped. The cost is maintaining the mapping and catching upstream drift. No Rust IR reader or equivalent evaluator was tested in this phase.

### C · Open Ontology as a reference, native Rust core

Start with work-scoped typed records and a few explicit joins or parameterized queries. A single transactional store can enforce compare-and-swap and the version binding. This has the smallest runtime footprint and the fewest semantic layers to model. The initial vocabulary and query language would be less expressive and extension authors would have fewer facilities. Add a declarative artifact once a second domain shows that changing vocabulary without rebuilding the service is worth the cost. Long-term maintenance rests with Contextist and does not depend on upstream release cadence.

### D · Defer graph tooling and use a scoped relational schema

Use transactional tables and versioned SQL views as the ontology-facing interface. This is a concrete variant of C and a practical control for B. It trades portable Datalog and author-friendly declarations for familiar operations, efficient indexed reads, and fewer dependencies. Schema and data migration still need to respect per-work version bindings and historical queries. Choose storage after comparing it against those requirements.

## Next milestone and exit criteria

Implement one durable Rust work stream with explicit revision/release bindings, two competing writers, a version-bound handoff read, and an atomic migration and activation. Reuse the V1/V2 fixture and expected query outputs as conformance cases. Test stale writes, retries, reopen after process restart, and injected failures at the transaction boundary. In parallel, the build-time hypothesis can be tested in the same milestone by decoding the subset of the pinned JSON IR that covers these fixtures and comparing its behavior with native queries.

Revisit the choice once a second domain tests reuse, the mandatory inclusion policy has a precise contract, and the build-time profile's maintenance cost is measurable. Remaining choices include the persistence schema, the reusable layer boundary, the language for applicability rules, and who may authorize semantic changes. See the [source investigation](../research/open-ontology.md) and [evolution design](../ontology-evolution.md).
