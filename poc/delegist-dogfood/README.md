# Delegist handoff dogfood

This scenario follows a real Delegist development concern, preserving the host's independent acceptance and receipt reconciliation contract across orchestrator sessions. The [pinned Delegist architecture](https://github.com/kousukekikuchi1984/Delegist/blob/a4bec13f0796244c5f3dc04aaa355b908369875c89699f5fc39cf24ba57b462f/docs/architecture.md) was inspected in the local checkout. It documents the interpretation of completed, failed, unknown, and missing receipts. The working objective, constraint, and open question apply that contract to this dogfood. The operator decision, checkpoints, and replacement-agent progress in [the scenario](scenario.json) are explicitly synthetic. The proxy does not claim a Delegist run or import a past execution receipt.

Run from the Contextist repository root:

```sh
cargo test --locked --test agent_operations -- --nocapture
```

The integration test creates a separate temporary SQLite database. It invokes Agent A using its planning and update policy, records an evidence reference to the pinned document, and has a trusted proxy operator record the synthetic decision. Agent A saves a checkpoint and exits. Agent B has a different policy and invokes only the saved work protocol. It discovers the visible work, reads the current context, records its progress, updates the checkpoint, and reads the historical context from before its update. The test guarantees the temporary database stays separate from both workspaces' existing data.

## Verification report

- Independent CLI processes exercised initialization, discovery, scope filtering, checkpoint replacement, historical reads, and exact retries. A stale Agent A write was rejected. The pre-handoff revision remained reproducible.
- The mandatory context retained the objective, constraint, trusted fixture decision and evidence, open question, and checkpoint while supplemental data exceeded row and byte budgets. Omission counts identified how many rows were excluded.
- The agent boundary rejected attempts at initialization without privileges, activation, decision confirmation, unauthorized planning, foreign work reads, and identity injection. Invalid evidence and duplicate work/command requests left the head unchanged. An injected receipt failure rolled back initialization and allowed a retry.
- The new [Lean model](../../formal/AgentOperations.lean) checks initialization and checkpoint admission and mandatory preservation over an abstract state. The existing Veil model describes the shared transaction and receipt behavior. The Rust tests independently exercise the actual CLI and SQLite path.

The proxy authenticates neither an external agent nor an operating-system caller. The deployment must enforce the protected process and file boundary described in the [agent protocol](../../docs/agent-operations.md#deployment-boundary). A live GrokBot skill load, tool binding, and external delegated execution remain unverified.

The next milestone is one operator-supervised GrokBot run with a protected wrapper against an experimental Delegist work item. Record one independently verified real execution receipt, stop the first agent session, and have a replacement resume through the same protocol using only the saved work context.

See the [live handoff preflight and runbook](live-handoff.md) for the isolated setup, current blockers, and acceptance evidence for the first live trial.
