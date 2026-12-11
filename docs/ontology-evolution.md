# Ontology evolution

## Changes and layers

**Instance evolution** records work progress under its active release. Adding a decision, answering a question, or adding a V2 risk instance advances the work's context revision through the ordinary commit path.

**Domain and project evolution** changes the vocabulary or retrieval contract. Try three layers for now. L0 defines work identity, authority references, core relationships, and mandatory handoff guarantees. L1 adds reusable domain vocabulary such as delivery risks. L2 declares project-specific terms and operation policies. Imports point downward and pin dependency digests. Compose once into a resolved release manifest with namespaced definitions. An extension can add rules or require more mandatory context for its operations. Changing existing definitions, reducing applicable safeguards, or shadowing existing names requires review as a replacement contract.

**Core evolution** changes an L0 meaning or guarantee. It requires explicit core ownership, a compatibility and migration plan across affected releases, and review of any formal invariants the change invalidates. Revisit the layer boundaries once a second domain exercises actual reuse. The PoC composes a common Forma source plus an extension before compilation because the upstream default prelude exposes only bundled imports.

## Ontology Change Proposal

An agent can record a candidate against the exact release that exposed a gap and an affected work revision. It can attach evidence and propose changes. The candidate is an operational record with its own stable identity and lifecycle.

- **Gap and evidence** identifies the workflow, the failed or ambiguous operation, and supporting records with their revision bindings.
- **Reuse review and delta** lists local concepts and external standards searched. Record the precise identifiers, source/version, licensing notices, which options were adopted, mapped, extended, or rejected, and why. Record mapping direction and loss, proposed definitions, examples, and counterexamples.
- **Impact and compatibility** identifies affected entities, relations, named queries, retrieval guarantees, and existing instances. Record findings for the four compatibility dimensions below, including unknowns.
- **Migration and authorization** names source and target digests, transformations and preconditions, backfill or quarantine rules, recovery plan, and the roles required to approve and activate the result.
- **Expected benefit** describes the operational result to compare, such as a query that can distinguish supported delivery risks from general observations.

Search the active catalog and pending proposals before introducing new terms. Prefer extending a reusable relation when its existing meaning genuinely fits. Assign an owner to each namespace and record the intended meaning with positive and negative examples. Review duplicate concepts, divergent labels, and policy overlap when publishing. A validator can flag name collisions and shape overlap. A steward reviews conceptual equivalence and changes to meaning.

## Lifecycle and concurrency

1. **Detect the gap** in a specific operation. Keep the triggering work and revision, a concrete failure, and supporting evidence.
2. **Search local terms** in the active catalog and pending proposals for a definition or relationship that already serves the operation.
3. **Search external vocabularies** for relevant published terms and implementations. Start from the candidate sources in the [reuse investigation](research/ontology-reuse.md).
4. **Evaluate reuse, mapping, or extension** with representative facts and a non-example. Document direction, any loss, licenses, dependencies, and maintenance cost.
5. **Propose a new concept only where justified.** Record rejected alternatives and the reasons a local extension or term is needed. Concurrent proposals may share a base.
6. **Validate compatibility** across syntax, resolved imports, structural diffs, named query results, and migrations. Attach tooling and fixture versions.
7. **Authorize** the specific candidate digest and migration plan using delegated roles. A rebase needs fresh validation and approval where those inputs changed.
8. **Publish** immutable bytes, a release ID and content digest, dependency and mapping versions, evaluator versions, and the query contract. Git merge can supply review evidence. Publication and deployment authorization retain their own records.
9. **Activate** for an explicit scope and work. Verify authorization and compare the expected activation token and context head before switching.

### External dependency upgrades

For each reused artifact retain the canonical ontology IRI, version IRI or immutable source revision, artifact format, SHA-256, source and notices, and selected term IRIs. Pin the mapping and validation profile with the release. A full import also locks the resolved transitive closure and entailment regime. A pure vocabulary reference records the authoritative dated specification and the verified term, without loading the artifact. Resolve locked artifacts locally and preserve older bindings to reproduce historical projections.

Upgrade by proposing an explicit dependency diff. Review deprecated or redefined terms, added inference, import changes, cardinality and shape changes, and licensing changes. Rerun representative query and negative validation cases in the old and candidate profiles. Preserve the old dependency set for old revisions. Authorize and activate the changed release through the same process as a local ontology change.

A context revision binds its release ID and digest. An activation record has its own monotonic generation, even if a recovery plan points to an older release. The initial design proposes activation per work, with a scope policy defining eligible releases. This keeps one work's activation atomic while allowing a scope to roll out gradually. An environment-wide instantaneous cutover would require a different transaction boundary.

Prepare a candidate migration from the pinned old revision and validate its proposed output in isolation. Atomically insert or reference the new revision, advance the work head, and change the active binding together under a compare-and-swap on the old head and activation generation. If a competing activation or context commit wins, discard the staged result or revalidate it against the new head. A stale writer cannot append facts using its prior ontology. Old readers can still query historical revisions with their original release and evaluator.

A rollback after activation may require a reverse migration that preserves newer decisions and constraints. Restoring an earlier pointer could hide accepted work. Prefer a forward repair when changes cannot round-trip. Reproducibility requires the old facts, resolved release artifact, query rules, evaluator semantics, and the original effective-time inputs where applicable. External evidence availability has a separate retention policy.

## What compatibility means

- **Structural** covers declarations, value types, cardinality, and relation endpoints. The PoC compares all prior declarations exactly, including actions and queries. This conservative rule rejects even some harmless edits.
- **Query** covers inputs, row contracts, and the meaning of results. A syntactically valid query selecting resolved questions can change handoff behavior. An additive declaration can also alter results if new facts match a broad clause or invalidate a negated condition.
- **Data** covers old snapshots and the effect of migration. Validate the migrated facts against the new release, retain IDs and original provenance, and compare the outputs of named legacy queries. V1 data is kept under its original binding. V2 adds traceable risk records derived from V1 observations that have supporting evidence.
- **Semantic** asks whether the facts, terms, and policies still mean what their consumers rely on. Exact-shape comparisons and golden fixtures cannot establish this. The PoC assumes that a V1 observation explicitly categorized as a delivery risk can seed a V2 risk when linked evidence exists. Review whether that classification and the evidence are adequate in real operations.

The PoC simulates a version-bound migration by serializing and reloading a derived snapshot. It does not implement the publication registry, authorization, or a transactional activation store.
