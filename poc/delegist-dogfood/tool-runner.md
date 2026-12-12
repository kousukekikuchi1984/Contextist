# Tool-only handoff preflight

The Grok Bot host stopped before registration or dispatch. Its sessions share a Unix account with a general shell and passwordless sudo, and the host cannot assign different tools per session. The live trial database and reservation were untouched. The preflight below exercises an alternative boundary in a disposable environment.

## Boundary

The host broker owns the SQLite database, both Contextist policies, and an atomic reservation directory under private state. It starts A and B as separate fixture processes. Each gets one inherited local connection. The broker fixes the identity when creating that connection and selects the Contextist policy itself. The protocol carries neither a host path nor a caller identity. Both roles can use the scoped Contextist tool, and A can also reserve the single attempt. The broker has no dispatch path or Delegist executable.

Use a host whose administrator boundary is independent of the Grok Bot shell. On Linux this probe runs its trusted host driver as root in the CI guest and drops the fixture processes to different non-root UIDs with empty supplementary groups and `no_new_privs`. On macOS it runs the fixture processes under a sandbox that denies access to the protected trial directory. The fixtures send only the tool protocol. These checks cover access to the specific host state in this experiment.

## Reproduce

```sh
cargo build --locked
# macOS
python3 -B poc/delegist-dogfood/verify_tool_runner.py target/debug/contextist
# Disposable Linux CI worker
sudo -n /usr/bin/python3 -B poc/delegist-dogfood/verify_tool_runner.py target/debug/contextist
```

The check prepares its own temporary database and reservation. A saves a checkpoint and a synthetic evidence reference. B starts as a separate process and retrieves both from Contextist. B's attempts to access another work, activate a release, start a shell tool, reserve a dispatch, or claim A's role are rejected. Two parallel A requests yield one reservation, and a fresh broker instance rejects another attempt against the same protected state. The probe attempts to read and write the protected database, policies, and reservation from both processes.

The local macOS run passed all 16 direct access checks, recorded exactly one disposable reservation, and performed zero Delegist invocations. The existing agent-operations suite also passed its four tests.

## Live checks still open

- Grok Bot skill loading, per-session tool registration, and real A/B identity binding on a host that enforces these permissions.
- Real one-shot dispatch under that deployed boundary, including receipt capture and reconciliation when an execution result is missing.
- An independent verifier and a fresh Grok Bot session that reads the saved live evidence and persists its verdict, with zero conversation transfer.

Keep the live trial counter unused while validating the intended host. The fixture checkpoint, evidence, and reservation are test data. [Live trial acceptance criteria](live-handoff.md)
