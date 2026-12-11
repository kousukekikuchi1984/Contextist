# ADR 0001 · Ontology foundation for Contextist

**Status** Rust baseline exercised in a local prototype. Production adoption remains open.

## Decision under consideration

Use Open Ontology as an executable reference. Take a small native Rust core with explicit version and transaction semantics forward as the baseline (C). Keep build-time Forma compilation with a Contextist-owned artifact profile (B) as a bounded interoperability experiment. Use an explicit PROV-O export profile to reuse provenance vocabulary and keep decision authority and handoff semantics in the native operational contract. The repository does not commit to a production ontology language or store.

## Alternatives

### A · Open Ontology in the runtime

Forma, the TypeScript DSL, first-class relations, named Datalog, and atomic action plans provide the richest working surface immediately. The application controls its agent integration, but the ontology evaluator depends on Node, Effect, and a compatible Triplex host. A Rust service would need a sidecar or language boundary. The tested in-memory host and its model checker leave persistence, authorization, mandatory context policy, and activation to the application. The local transaction and idempotency behavior is useful, while a formal refinement argument would have to cover both the adapter and host. Upstream is pre-release and the pinned checkout patches Triplex for Effect compatibility.

### B · Open Ontology at build time, Rust at runtime

Compile Forma offline and lower a small, explicitly versioned subset of the JSON IR to native types, relation declarations, and a restricted query profile. Node and pnpm are build tools. Preserve authoring ergonomics and executable TypeScript fixtures while keeping persistence and concurrency native. Expect work on schema validation at the artifact boundary, normalization, Datalog semantics, error mapping, and cross-runtime test vectors. A small profile is easier to specify in Lean and evolve with a compatibility policy. Upstream additions can be useful when deliberately mapped. The cost is maintaining the mapping and catching upstream drift. The milestone tested a Rust reader for the two pinned releases. It exercised a query-only profile against the same saved data and compared the results with Triplex.

### C · Open Ontology as a reference, native Rust core

Start with work-scoped typed records and a few explicit joins or parameterized queries. A single transactional store can enforce compare-and-swap and the version binding. This has the smallest runtime footprint and the fewest semantic layers to model. The initial vocabulary and query language would be less expressive and extension authors would have fewer facilities. Add a declarative artifact once a second domain shows that changing vocabulary without rebuilding the service is worth the cost. Long-term maintenance rests with Contextist and does not depend on upstream release cadence.

### D · Defer graph tooling and use a scoped relational schema

Use transactional tables and versioned SQL views as the ontology-facing interface. This is a concrete variant of C and a practical control for B. It trades portable Datalog and author-friendly declarations for familiar operations, efficient indexed reads, and fewer dependencies. Schema and data migration still need to respect per-work version bindings and historical queries. Choose storage after comparing it against those requirements.

### E · RDF/OWL and SHACL at an interoperability boundary

A versioned RDF projection preserves canonical IRIs and permits profile validation and selected entailments where a partner requires them. Test explicit mappings with SHACL and pinned fixtures before depending on a reasoner. As a production store, a full RDF runtime would also need proven work isolation, atomic release activation, historical consistency, and an explicit policy for how inferred facts enter transactional operations. Those requirements and the maintenance of external import closures make it a heavier default. Preferring E as an exchange boundary can coexist with C. [Reuse and interoperability evidence](../research/ontology-reuse.md)

## Milestone results

The Rust prototype reopens work from SQLite, rejects stale writers, and activates a migrated snapshot atomically. Tests cover retries, separate process reads, write and activation races, and rollback after an injected SQL failure. The pinned V1 and V2 handoffs matched across the native query plans, the limited IR adapter, and Triplex. The native runtime still ships without Node or Triplex. The experiment does not establish cross-runtime parity for other releases or general Datalog. [Milestone instructions and limits](../durable-rust.md)

Revisit the choice once a second domain tests reuse, the mandatory inclusion policy has a precise contract, and the build-time profile's maintenance cost is measurable. Remaining choices include the persistence schema, the reusable layer boundary, the language for applicability rules, and who may authorize semantic changes. See the [source investigation](../research/open-ontology.md) and [evolution design](../ontology-evolution.md).
