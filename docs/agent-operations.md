# Contextist agent protocol 1

Build with `cargo build --locked`. The agent entry point handles one UTF-8 JSON request on stdin and writes one JSON reply to stdout. Close stdin after the request. Exit status is 0 when `ok` is true and 1 for a protocol error. The existing administrative commands retain their interfaces.

```sh
printf '%s\n' '{"protocol":1,"operation":{"op":"list_work"}}' |
  contextist agent /path/to/experiment.db /path/to/operator-policy.json
```

## Deployment boundary

An operator controls the database path and a policy file containing a principal and an explicit work allowlist. Grant `read` for discovery and historical/current context, `initialize` for a new work with that ID, `plan` for objectives and constraints, and `update` for evidence, observations, questions, and checkpoints. A mutation also requires `read` on the work.

```json
{"principal":"review-agent","work":{"delegist-handoff":["read","update"]}}
```

Expose a fixed entry point named `contextist-agent` through the host's tool broker. The host must choose the identity and bind the executable, database, and policy paths. For a host with a restricted subprocess tool, the operator can use this fixed invocation inside that boundary:

```sh
exec /opt/contextist/bin/contextist agent /var/lib/contextist/experiment.db /etc/contextist/review-agent.json
```

The host is responsible for authenticating the caller, isolating the process, protecting these paths, and denying agent access to raw SQLite and administrator commands. A shell that can reach the same database or replace the policy bypasses those deployment restrictions. The agent protocol takes no actor field. Its allowlist rejects typed privileged commits before opening the store. The trusted administrative interface handles policy provisioning, release publication, approvals, grants, rationale outcomes, and decision confirmation. No network service is required.

## Requests

Every message wraps an operation in `{"protocol":1,"operation":{...}}`.

- `list_work` returns visible initialized work IDs, titles, and heads.
- `initialize` accepts `work`, `title`, and `command_id`. It starts at revision 1, generation 1, bound to the native V1 release. Repeat the exact request with the same principal and command ID to retrieve its original result.
- `read` accepts `work` and optional `revision` and `supplemental_limit`. The default is the head and 20 supplemental rows. A limit of 0 requests only mandatory context. The returned head belongs to the selected revision.
- `read_evidence` accepts `work`, an evidence `id`, and an optional `revision`. Use it to resolve a specific reference even when the supplemental budget omitted it.
- `commit` accepts `work`, `expected` (`revision`, `generation`), `command_id`, and a `change` object. Each accepted write appends one revision. All changes require the authorized head and its activation generation.

Supported change objects:

```json
{"type":"register_objective","id":"goal","text":"Verify the handoff."}
{"type":"register_constraint","id":"constraint","text":"Reconcile before dispatch."}
{"type":"register_evidence","id":"contract","source":"https://example.org/pinned-artifact"}
{"type":"record_observation","id":"observed","text":"The contract defines receipt states.","category":"progress","evidence":"contract"}
{"type":"register_question","id":"verifier","text":"Which acceptance check should run first?"}
{"type":"resolve_question","id":"verifier"}
{"type":"save_checkpoint","id":"handoff","next_step":"Check the acceptance result."}
```

Use a saved same-work evidence ID in an observation, or omit it. A checkpoint ID may be reused to update the current checkpoint while older revisions retain their prior checkpoint. Register objectives, constraints, and evidence as new IDs.

A trusted operator can confirm a decision through `commit-as DB WORK PRINCIPAL REQUEST.json` with the normal expected head and actor, using `{"type":"confirm_decision","id":"decision","text":"Approved action","objective":"goal","evidence":"contract"}`. This requires a same-work objective and evidence and records the operator as authorizer. Proposal submission and decision supersession through the agent interface are candidates for a later increment. Registering and resolving questions is part of this increment because open questions are needed at handoff.

## Replies and retry

A successful reply is `{"protocol":1,"ok":true,"result":...}`. An error reply has `ok:false` and an `error` object with `code`, `message`, and `retryable`. The stable codes are `invalid_request`, `invalid_policy`, `forbidden`, `not_found`, `already_exists`, `invalid_change`, `stale`, `command_conflict`, `busy`, and `internal`.

For `stale`, use the returned `expected` and `current` heads to reread and reconcile. A modified request needs a new command ID. For `busy` or a lost response, use the same principal, command ID, and payload for an exact retry while the operation remains authorized. The stored receipt, revision, and head are committed atomically. A receipt retains the caller principal and typed mutation for audit. The PROV-O export continues to describe the observation receipt path.

The `read` result includes the release, full `mandatory` context, separate `supplemental` sections, and per-section `omissions.supplemental` counts. Supplemental output is limited to 100 rows at most and 32 KiB of compact serialized row bytes, excluding JSON framing. Rows are considered in order of observations, evidence references, proposals, then delivery risks. The native handoff query determines row order within a section. Rows too large for the remaining budget are omitted whole. Mandatory constraints, active decisions, their citations, questions, and the checkpoint are returned in full.

## GrokBot handoff

The portable [Contextist Skill](../skills/contextist/SKILL.md) requires a host that can load skill text, invoke the fixed local entry point with JSON on stdin, and return its stdout and exit status. Register that single invocation under the host's local tool configuration if the deployed GrokBot supports it. Validate deployment isolation before granting it access to the experimental database.

No accessible GrokBot CLI, app, or configured skill directory was found in the development environment. The subprocess proxy verifies the Contextist contract. Skill loading and restricted subprocess execution on the intended GrokBot host remain unverified.
