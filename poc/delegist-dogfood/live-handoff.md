# GrokBot and Delegist live handoff

## Preflight result

**Blocked before delegation.** No configured GrokBot host was available in the local CLI, desktop app, or connected browser inventory. Delegist `0.1.0-alpha.1` ran its local diagnostics on macOS arm64, but `doctor` returned exit 1 and reported that the pinned `codex-acp` 2.13.0 launcher was missing on the local tool path. The diagnostic left provider authentication and live inference unchecked.

The preflight created a separate, owner-only directory with an empty live SQLite database and two policy files scoped to `delegist-live-handoff`. Using a separate disposable probe database, the actual Contextist CLI accepted work initialization under Agent A's policy. Agent B could discover the work and save a checkpoint. Its exact retry returned the original commit. The probe rejected initialization by Agent B, a foreign work read, and an activation request. These results establish the local protocol behavior with two capability policies. The deployed host still has to enforce identity and file isolation.

This preflight issued **zero `delegist run` invocations**. Live skill loading, host enforcement, Delegist dispatch, and a genuine replacement GrokBot session saving its verification remain unverified. [Previously verified subprocess proxy](README.md#verification-report)

## Reproduce the preflight

```sh
cargo build --locked
python3 poc/delegist-dogfood/live-preflight.py target/debug/contextist /absolute/path/to/delegist
```

The command prints the path of a fresh run directory and writes `preflight.json` there. A successful preflight exit records local preparation and policy checks. Read the adapter's `doctor` status separately. The live database remains empty and the subprocess policy checks use a different database. Keep the run directory and both policies under the operator's account. [Contextist deployment boundary](../../docs/agent-operations.md#deployment-boundary)

## First live trial

1. On the intended GrokBot host, load the Contextist and Delegist skills and pin the Contextist binary, Delegist binary, adapter, and read-only Delegist checkout. Supply each GrokBot identity a host-controlled fixed Contextist invocation with its own policy. Check that the host can pass JSON on stdin, close stdin, and return stdout and exit status. Exercise allowed discovery, an unrelated-work denial, and a privileged-operation denial. Verify that direct database, policy, and administrative CLI access is blocked by the host. Provision the pinned adapter and verify provider readiness under the execution identity. [Contextist skill](../../skills/contextist/SKILL.md) · [Delegist runtime provisioning](https://github.com/kousukekikuchi1984/Delegist/blob/a4bec13f0796244c5f3dc04aaa355b908369875c89699f5fc39cf24ba57b462f/docs/distribution.md#runtime-provisioning-and-containers)
2. Give Agent A the sole dispatch capability. The host binds a fixed task ID, read-only checkout and prompt. The prompt asks the worker to identify where Delegist defines the host's action for a completed or missing receipt. Before spawning Delegist, the broker atomically reserves the one attempt by creating a directory under the protected run directory, and refuses a request if it already exists. The reservation remains consumed after any launch failure, timeout, or loss of the result. The broker captures stdout and the process exit status in operator-owned storage. Agent A saves the receipt reference, execution ID when available, work revision, and a checkpoint for independent verification, then closes its session. [Delegist receipt contract](https://github.com/kousukekikuchi1984/Delegist/blob/a4bec13f0796244c5f3dc04aaa355b908369875c89699f5fc39cf24ba57b462f/docs/architecture.md#evidence-and-replies)
3. Start Agent B in a fresh GrokBot session with the work ID and its own role. The broker gives it Contextist and a bounded, read-only evidence lookup for this trial. B discovers the current head, reads the checkpoint and evidence reference, then checks the finding against the pinned source using the operator's independent verifier. It saves the verdict and verifier evidence as an observation, and advances the checkpoint. If the receipt is missing or the status is unknown, B instead saves a reconciliation checkpoint covering the process, checkout, and resulting artifacts.

Record the tool versions, reservation count, process exit and receipt status, before and after Contextist revisions, verdict/evidence reference, and any operator intervention. The successful handoff requires one dispatch, a fresh session with no transferred conversation, and a saved independent verdict tied to the original receipt and pinned source. Preserve the historical pre-handoff revision so the operator can inspect what B received.

The [tool-only preflight](tool-runner.md) exercises the host boundary and reservation without dispatch when the intended Grok Bot host cannot isolate the two sessions.
