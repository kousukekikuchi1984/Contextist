---
name: contextist
description: Persist work context and resume from a Contextist revision across agent sessions.
---

# Contextist work continuity

## MCP

Use the configured Contextist MCP connection. The host supplies its credential outside this skill.

1. Discover tools with `tools/list`, then use `list_work` and `read`. Read the whole `mandatory` bundle and note the head and any supplemental omissions. A replacement session uses the work ID, saved context and checkpoint.
2. If authorized, use `create_work` for the assigned ID, then `register_objective` and `register_constraint`. Register evidence references before linking them from `record_observation`. Record a fact as an observation, a proposed action as a proposal, and an authorized choice as a decision. The MCP write tools cover observations and checkpoints. Escalate privileged decisions to the operator.
3. Save the next concrete action and needed IDs with `save_checkpoint` before handing off. For each update use the latest `head` as `expected` and a distinct `command_id`. After an ambiguous response, resend the same call with the same command ID. After `stale`, read the new head and reconsider the change before sending a new command. Treat `forbidden` as a permission boundary.

## Local CLI

Use the host-provided `contextist-agent` command. Send one JSON object on stdin, close stdin, and read the JSON reply on stdout. Every request has `{"protocol":1,"operation":{...}}`. The host supplies your identity and work permissions.

1. Call `{"op":"list_work"}` and select the work identified by the user. Call `{"op":"read","work":"WORK","supplemental_limit":12}` at session start, after a conflict, or before resuming a checkpoint. Read the full `mandatory` context and heed `omissions.supplemental`. Set `revision` to a saved number for history. Use the latest head for new writes.
2. If authorized to initialize a new work, use `{"op":"initialize","work":"WORK","title":"TITLE","command_id":"ID"}`. Record objectives and constraints under the plan grant. Write one typed change under `{"op":"commit","work":"WORK","expected":{"revision":N,"generation":G},"command_id":"ID","change":{...}}`.
3. Register verifiable references with `register_evidence` (`id`, `source`) and material findings with `record_observation` (`id`, `text`, `category`, optional `evidence` ID). Use `{"op":"read_evidence","work":"WORK","id":"EVIDENCE"}` for a specific reference. A proposal is a recommendation. A decision requires a trusted operator's authorization.
4. Use `register_question` (`id`, `text`) for blockers requiring an answer and `resolve_question` (`id`) after recording the answer. Use `save_checkpoint` (`id`, `next_step`) before interruption, handoff, or waiting on delegated work. Include the next concrete action and the referenced IDs a replacement can look up.
5. On `stale`, reread the latest context, reconcile changes, and use a new command ID if the request changes. For an unknown result or `busy`, retry the identical request with the same command ID after checking for external side effects. Examine `command_conflict` as a reused ID for different content. Stop on `forbidden` and route privileged needs to the operator.
6. For externally delegated work, record the task reference and a verified receipt or artifact. Independently check completion against the objective. Reconcile the work tree, artifacts, and external state after failed, missing, or unknown receipts before another dispatch.
7. If available concepts cannot express an operational fact, record the work revision, the concrete gap, and evidence as an observation. Report the gap and candidate concepts to the ontology steward.

On restart, work from the current saved mandatory context and checkpoint. Retrieve a historical revision when investigating a prior decision or handoff.
