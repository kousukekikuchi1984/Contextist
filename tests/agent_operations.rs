use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use serde_json::{Value, json};
use tempfile::TempDir;

const WORK: &str = "delegist-handoff";

struct Dogfood {
    _dir: TempDir,
    db: PathBuf,
    a: PathBuf,
    b: PathBuf,
}

impl Dogfood {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("delegist-experiment.db");
        let a = dir.path().join("agent-a.json");
        let b = dir.path().join("agent-b.json");
        fs::write(
            &a,
            json!({
                "principal": "agent-a",
                "work": {
                    WORK: ["read", "initialize", "plan", "update"],
                    "private-work": ["read", "initialize"]
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            &b,
            json!({
                "principal": "agent-b", "work": { WORK: ["read", "update"] }
            })
            .to_string(),
        )
        .unwrap();
        Self {
            _dir: dir,
            db,
            a,
            b,
        }
    }

    fn agent(&self, policy: &Path, operation: Value) -> Value {
        self.message(policy, json!({ "protocol": 1, "operation": operation }))
    }

    fn message(&self, policy: &Path, message: Value) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_contextist"))
            .arg("agent")
            .arg(&self.db)
            .arg(policy)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(message.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let response: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(response["protocol"], 1);
        assert_eq!(response["ok"], output.status.success());
        response
    }

    fn write(&self, policy: &Path, head: &Value, id: &str, change: Value) -> Value {
        success(self.agent(policy, commit(head, id, change)))["head"].clone()
    }

    fn read(&self, policy: &Path, revision: Value, limit: usize) -> Value {
        success(self.agent(
            policy,
            json!({
                "op": "read", "work": WORK, "revision": revision, "supplemental_limit": limit
            }),
        ))
    }

    fn steward_decision(&self, head: Value, text: &Value) -> Value {
        let request = self._dir.path().join("trusted-decision.json");
        fs::write(&request, json!({
            "expected": head, "command_id": "record-synthetic-decision", "actor": "dogfood-steward",
            "change": { "type": "confirm_decision", "id": "verify-before-dispatch", "text": text,
                        "objective": "operational-handoff", "evidence": "delegist-contract" }
        }).to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_contextist"))
            .arg("commit-as")
            .arg(&self.db)
            .args([WORK, "dogfood-steward"])
            .arg(request)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

fn commit(head: &Value, command: &str, change: Value) -> Value {
    json!({ "op": "commit", "work": WORK, "expected": head, "command_id": command, "change": change })
}

fn success(response: Value) -> Value {
    assert_eq!(response["ok"], true, "{response}");
    response["result"].clone()
}

fn failure(response: Value, code: &str) -> Value {
    assert_eq!(response["ok"], false, "{response}");
    assert_eq!(response["error"]["code"], code, "{response}");
    response["error"].clone()
}

fn initialize(title: &Value, id: &str) -> Value {
    json!({ "op": "initialize", "work": WORK, "title": title, "command_id": id })
}

#[test]
fn separate_agents_resume_delegist_from_saved_state_and_limit_supplemental_context() {
    let run = Dogfood::new();
    let scenario: Value =
        serde_json::from_str(include_str!("../poc/delegist-dogfood/scenario.json")).unwrap();
    assert!(
        success(run.agent(&run.a, json!({ "op": "list_work" })))["works"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let initial = initialize(&scenario["title"], "initialize");
    let head = success(run.agent(&run.a, initial.clone()))["head"].clone();
    assert_eq!(head, json!({ "revision": 1, "generation": 1 }));
    assert_eq!(success(run.agent(&run.a, initial))["head"], head);
    failure(
        run.agent(&run.a, initialize(&scenario["title"], "initialize-again")),
        "already_exists",
    );
    success(run.agent(&run.a, json!({
        "op": "initialize", "work": "private-work", "title": "Other work", "command_id": "private-init"
    })));

    let head = run.write(
        &run.a,
        &head,
        "objective",
        json!({
            "type": "register_objective", "id": "operational-handoff", "text": scenario["objective"]
        }),
    );
    let head = run.write(
        &run.a,
        &head,
        "constraint",
        json!({
            "type": "register_constraint", "id": "reconcile-unknown", "text": scenario["constraint"]
        }),
    );
    let head = run.write(&run.a, &head, "evidence", json!({
        "type": "register_evidence", "id": "delegist-contract", "source": scenario["source"]["locator"]
    }));
    let head = run.write(&run.a, &head, "observation", json!({
        "type": "record_observation", "id": "contract-reviewed", "text": scenario["source"]["observation"],
        "category": "progress", "evidence": "delegist-contract"
    }));
    let head = run.write(
        &run.a,
        &head,
        "question",
        json!({
            "type": "register_question", "id": "host-verifier", "text": scenario["question"]
        }),
    );
    let head = run.steward_decision(head, &scenario["synthetic_dogfood"]["decision"]);
    let a_finished = run.write(&run.a, &head, "checkpoint-a", json!({
        "type": "save_checkpoint", "id": "handoff", "next_step": scenario["synthetic_dogfood"]["checkpoint"]
    }));

    // Agent B receives only the work policy and Contextist replies. Agent A's last process has exited.
    let discovered = success(run.agent(&run.b, json!({ "op": "list_work" })));
    let works = discovered["works"].as_array().unwrap();
    assert_eq!(works.len(), 1);
    assert_eq!(works[0]["work"], WORK);
    let recovered = run.read(&run.b, Value::Null, 20);
    assert_eq!(recovered["head"], a_finished);
    assert_eq!(
        recovered["mandatory"]["checkpoint"]["?nextStep"],
        scenario["synthetic_dogfood"]["checkpoint"]
    );
    assert_eq!(
        recovered["mandatory"]["objectives"][0]["?text"],
        scenario["objective"]
    );
    assert_eq!(
        recovered["mandatory"]["constraints"][0]["?text"],
        scenario["constraint"]
    );
    assert_eq!(
        recovered["mandatory"]["decisions"][0]["?authorizer"],
        "dogfood-steward"
    );
    assert_eq!(
        recovered["mandatory"]["questions"][0]["?text"],
        scenario["question"]
    );
    assert_eq!(
        recovered["mandatory"]["evidence"][0]["?source"],
        scenario["source"]["locator"]
    );
    assert_eq!(
        recovered["supplemental"]["observations"][0]["evidenceIds"],
        json!(["delegist-contract"])
    );

    let progress = commit(
        &recovered["head"],
        "progress-b",
        json!({
            "type": "record_observation", "id": "verifier-draft", "text": scenario["synthetic_dogfood"]["replacement_progress"],
            "category": "progress", "evidence": "delegist-contract"
        }),
    );
    let b_progress = success(run.agent(&run.b, progress.clone()))["head"].clone();
    assert_eq!(
        success(run.agent(&run.b, progress.clone()))["head"],
        b_progress
    );
    let stale = failure(
        run.agent(
            &run.a,
            commit(
                &a_finished,
                "late-a",
                json!({
                    "type": "save_checkpoint", "id": "handoff", "next_step": "Outdated next step."
                }),
            ),
        ),
        "stale",
    );
    assert_eq!(stale["current"], b_progress);
    assert_eq!(stale["expected"], a_finished);
    let b_finished = run.write(&run.b, &b_progress, "checkpoint-b", json!({
        "type": "save_checkpoint", "id": "handoff", "next_step": scenario["synthetic_dogfood"]["next_checkpoint"]
    }));
    let before_growth = run.read(&run.b, Value::Null, 20);
    assert_eq!(
        before_growth["supplemental"]["observations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        before_growth["mandatory"]["checkpoint"]["?nextStep"],
        scenario["synthetic_dogfood"]["next_checkpoint"]
    );

    run.write(
        &run.b,
        &b_finished,
        "oversized-note",
        json!({
            "type": "record_observation", "id": "oversized-note", "text": "x".repeat(40_000),
            "category": "progress"
        }),
    );
    let bounded = run.read(&run.b, Value::Null, 1);
    assert_eq!(
        bounded["supplemental"]["observations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(bounded["omissions"]["supplemental"]["observations"], 2);
    assert_eq!(bounded["mandatory"], before_growth["mandatory"]);
    let byte_bounded = run.read(&run.b, Value::Null, 100);
    assert_eq!(byte_bounded["omissions"]["supplemental"]["observations"], 1);
    assert_eq!(byte_bounded["mandatory"], before_growth["mandatory"]);
    assert_eq!(success(run.agent(&run.b, progress))["head"], b_progress);
    let evidence = success(run.agent(&run.b, json!({
        "op": "read_evidence", "work": WORK, "id": "delegist-contract", "revision": a_finished["revision"]
    })));
    assert_eq!(
        evidence["evidence"]["?source"],
        scenario["source"]["locator"]
    );
    let receipts = rusqlite::Connection::open(&run.db).unwrap();
    let principals: (String, String) = receipts.query_row(
        "SELECT
         (SELECT json_extract(request, '$.actor') FROM receipts WHERE work = ?1 AND command_id = 'observation'),
         (SELECT json_extract(request, '$.actor') FROM receipts WHERE work = ?1 AND command_id = 'progress-b')",
        [WORK], |row| Ok((row.get(0)?, row.get(1)?)),
    ).unwrap();
    assert_eq!(principals, ("agent-a".into(), "agent-b".into()));
    assert_eq!(
        run.read(&run.b, a_finished["revision"].clone(), 20),
        recovered
    );
    run.write(
        &run.b,
        &byte_bounded["head"],
        "resolve-verifier",
        json!({
            "type": "resolve_question", "id": "host-verifier"
        }),
    );
    assert_eq!(
        run.read(&run.b, Value::Null, 0)["mandatory"]["questions"],
        json!([])
    );
}

#[test]
fn agent_policy_rejects_privilege_and_identity_bypass_before_writing() {
    let run = Dogfood::new();
    let head = json!({ "revision": 1, "generation": 1 });
    failure(
        run.agent(&run.b, initialize(&json!("Forbidden init"), "unauthorized")),
        "forbidden",
    );
    for (id, change) in [
        ("activate", json!({ "type": "activate", "preparation": 1 })),
        (
            "confirm",
            json!({
                "type": "confirm_decision", "id": "example", "text": "Forbidden",
                "objective": "work-goal", "evidence": "evidence-ref"
            }),
        ),
        (
            "plan",
            json!({ "type": "register_constraint", "id": "policy", "text": "Forbidden" }),
        ),
    ] {
        failure(run.agent(&run.b, commit(&head, id, change)), "forbidden");
    }
    failure(
        run.agent(&run.b, json!({ "op": "read", "work": "private-work" })),
        "forbidden",
    );
    failure(
        run.agent(&run.a, json!({ "op": "publish", "work": WORK })),
        "invalid_request",
    );
    let mut forged = commit(
        &head,
        "forged",
        json!({
            "type": "record_observation", "id": "claim", "text": "Forged", "category": "progress"
        }),
    );
    forged["actor"] = json!("dogfood-steward");
    failure(run.agent(&run.b, forged), "invalid_request");
    assert!(!run.db.exists());
}

#[test]
fn invalid_changes_and_command_conflicts_leave_the_head_unchanged() {
    let run = Dogfood::new();
    let head =
        success(run.agent(&run.a, initialize(&json!("Delegist"), "first-init")))["head"].clone();
    failure(
        run.agent(&run.a, initialize(&json!("Different title"), "first-init")),
        "command_conflict",
    );
    for (id, change) in [
        (
            "missing-evidence",
            json!({
                "type": "record_observation", "id": "review", "text": "An observation", "category": "review",
                "evidence": "no-such-evidence"
            }),
        ),
        (
            "overwrite-work",
            json!({
                "type": "save_checkpoint", "id": WORK, "next_step": "Do not overwrite the work."
            }),
        ),
    ] {
        failure(
            run.agent(&run.a, commit(&head, id, change)),
            "invalid_change",
        );
    }
    assert_eq!(run.read(&run.a, Value::Null, 0)["head"], head);
}

#[test]
fn initialization_receipt_failure_leaves_no_work_and_can_be_retried() {
    let run = Dogfood::new();
    success(run.agent(&run.a, json!({ "op": "list_work" })));
    let connection = rusqlite::Connection::open(&run.db).unwrap();
    connection
        .execute_batch(
            "CREATE TRIGGER fail_agent_init BEFORE INSERT ON receipts
         WHEN NEW.command_id = 'rollback-init'
         BEGIN SELECT RAISE(ABORT, 'injected initialization receipt failure'); END;",
        )
        .unwrap();
    let request = initialize(&json!("Delegist"), "rollback-init");
    failure(run.agent(&run.a, request.clone()), "internal");
    assert_eq!(
        success(run.agent(&run.a, json!({ "op": "list_work" })))["works"],
        json!([])
    );
    let saved: i64 = connection
        .query_row("SELECT count(*) FROM revisions", [], |row| row.get(0))
        .unwrap();
    assert_eq!(saved, 0);
    connection
        .execute_batch("DROP TRIGGER fail_agent_init")
        .unwrap();
    let committed = success(run.agent(&run.a, request.clone()));
    assert_eq!(committed["head"]["revision"], 1);
    assert_eq!(success(run.agent(&run.a, request)), committed);
}
