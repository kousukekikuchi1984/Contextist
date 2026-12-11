use std::{fs, path::Path, process::Command, sync::Barrier, thread};

use contextist::{
    Binding, Change, Error, Head, Release, Request, Snapshot, Store, handoff, handoff_from_ir,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::{TempDir, tempdir};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/poc/open-ontology/fixtures/context-v1.json"
);
const V2_IR_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/poc/open-ontology/fixtures/contextist-v2.ir.json"
);
const V2_IR: &[u8] = include_bytes!("../poc/open-ontology/fixtures/contextist-v2.ir.json");
const V1: Head = Head {
    revision: 4,
    generation: 1,
};
const V2: Head = Head {
    revision: 5,
    generation: 2,
};

fn fixture() -> Snapshot {
    serde_json::from_slice(&fs::read(FIXTURE).unwrap()).unwrap()
}

fn seeded() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let mut store = Store::open(dir.path().join("context.db")).unwrap();
    assert_eq!(store.import("catalog", fixture()).unwrap(), V1);
    (dir, store)
}

fn observation(id: &str, expected: Head) -> Request {
    Request {
        expected,
        command_id: id.into(),
        actor: "planner".into(),
        change: Change::RecordObservation {
            id: id.into(),
            text: "The preview sample is ready.".into(),
            category: "progress".into(),
            evidence: Some("evidence-review".into()),
        },
    }
}

fn approve(store: &mut Store, work: &str, principal: &str) -> i64 {
    let target = Release::V2.binding();
    store.publish(&target, V2_IR).unwrap();
    store.approve_activation(work, principal, &target).unwrap()
}

fn activation(expected: Head, preparation: i64) -> Request {
    Request {
        expected,
        command_id: "activate-v2".into(),
        actor: "operator".into(),
        change: Change::Activate { preparation },
    }
}

fn read(store: &Store, work: &str, revision: Option<i64>) -> Value {
    handoff(&store.read(work, revision).unwrap().1, work).unwrap()
}

fn cli(path: &Path, arguments: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_contextist"))
        .arg(arguments[0])
        .arg(path)
        .args(&arguments[1..])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn separate_processes_reopen_v1_and_v2_and_reproduce_the_old_handoff() {
    let dir = tempdir().unwrap();
    let db = dir.path().join("context.db");
    let request = dir.path().join("activate.json");

    let before = cli(&db, &["import", "catalog", FIXTURE]);
    assert_eq!(before, json!(V1));
    let before = cli(&db, &["handoff", "catalog"]);
    let mandatory = &before["handoff"]["mandatory"];
    assert_eq!(mandatory["constraints"].as_array().unwrap().len(), 2);
    assert!(
        mandatory["constraints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["?constraint"] == "constraint-window")
    );
    assert_eq!(mandatory["decisions"][0]["?decision"], "decision-sample");
    assert_eq!(mandatory["checkpoint"]["?checkpoint"], "checkpoint-preview");
    assert_eq!(mandatory["questions"][0]["?question"], "question-owner");
    assert_eq!(mandatory["evidence"][0]["?evidence"], "evidence-review");

    let target = Release::V2.binding();
    cli(&db, &["publish", &target.id, &target.digest, V2_IR_PATH]);
    let approval = cli(
        &db,
        &["approve", "catalog", "operator", &target.id, &target.digest],
    );
    let preparation = cli(
        &db,
        &[
            "prepare",
            "catalog",
            "operator",
            &approval.to_string(),
            "4",
            "1",
        ],
    );
    fs::write(
        &request,
        serde_json::to_vec(&activation(V1, preparation.as_i64().unwrap())).unwrap(),
    )
    .unwrap();
    let activated = cli(
        &db,
        &[
            "commit-as",
            "catalog",
            "operator",
            request.to_str().unwrap(),
        ],
    );
    assert_eq!(activated, json!(V2));
    let after = cli(&db, &["handoff", "catalog"]);
    assert_eq!(after["handoff"]["mandatory"], *mandatory);
    assert_eq!(
        after["handoff"]["optional"]["deliveryRisks"],
        json!([{
            "?risk": "risk-observation-delay",
            "?summary": "The supplier export may arrive after the preview window.",
            "?observation": "observation-delay",
            "?evidence": "evidence-review",
            "?source": "artifact:preview-review/4",
        }])
    );
    assert_eq!(after["handoff"]["release"], json!(Release::V2.binding()));
    assert_eq!(cli(&db, &["handoff", "catalog", "4"]), before);
}

#[test]
fn competing_writers_cannot_both_commit_the_same_head() {
    let (dir, _) = seeded();
    let path = dir.path().join("context.db");
    let barrier = Barrier::new(2);
    let (first, second) = thread::scope(|scope| {
        let a = scope.spawn(|| {
            let mut store = Store::open(&path).unwrap();
            barrier.wait();
            store.commit("catalog", &observation("observation-a", V1))
        });
        let b = scope.spawn(|| {
            let mut store = Store::open(&path).unwrap();
            barrier.wait();
            store.commit("catalog", &observation("observation-b", V1))
        });
        (a.join().unwrap(), b.join().unwrap())
    });
    let winner = Head {
        revision: 5,
        generation: 1,
    };
    assert!(
        matches!((&first, &second), (Ok(_), Err(Error::Stale { current, .. })) |
        (Err(Error::Stale { current, .. }), Ok(_)) if *current == winner)
    );
    let store = Store::open(&path).unwrap();
    assert_eq!(store.read("catalog", None).unwrap().0, winner);
    assert_eq!(
        read(&store, "catalog", None)["optional"]["observations"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn write_and_activation_race_on_the_same_head() {
    let (dir, mut store) = seeded();
    let approval = approve(&mut store, "catalog", "operator");
    let preparation = store
        .prepare_activation("catalog", "operator", approval, V1)
        .unwrap();
    let path = dir.path().join("context.db");
    let barrier = Barrier::new(2);
    let (written, activated) = thread::scope(|scope| {
        let write = scope.spawn(|| {
            let mut store = Store::open(&path).unwrap();
            barrier.wait();
            store.commit("catalog", &observation("observation-racing", V1))
        });
        let activate = scope.spawn(|| {
            let mut store = Store::open(&path).unwrap();
            barrier.wait();
            store.commit_as("catalog", "operator", &activation(V1, preparation))
        });
        (write.join().unwrap(), activate.join().unwrap())
    });
    let mut store = Store::open(&path).unwrap();
    match (written, activated) {
        (Ok(written), Err(Error::Stale { current, .. })) => {
            assert_eq!(written, current);
            assert_eq!(
                written,
                Head {
                    revision: 5,
                    generation: 1
                }
            );
            let fresh = store
                .prepare_activation("catalog", "operator", approval, current)
                .unwrap();
            let migrated = store
                .commit_as("catalog", "operator", &activation(current, fresh))
                .unwrap();
            assert_eq!(
                migrated,
                Head {
                    revision: 6,
                    generation: 2
                }
            );
            assert_eq!(
                read(&store, "catalog", None)["optional"]["observations"]
                    .as_array()
                    .unwrap()
                    .len(),
                2
            );
        }
        (Err(Error::Stale { current, .. }), Ok(activated)) => {
            assert_eq!(activated, V2);
            assert_eq!(current, V2);
            assert_eq!(
                read(&store, "catalog", None)["optional"]["observations"]
                    .as_array()
                    .unwrap()
                    .len(),
                1
            );
        }
        results => panic!("expected one stale writer, got {results:?}"),
    }
    assert_eq!(
        read(&store, "catalog", None)["release"],
        json!(Release::V2.binding())
    );
}

#[test]
fn retries_return_the_original_receipt_and_reject_reused_keys() {
    let (_dir, mut store) = seeded();
    let approval = approve(&mut store, "catalog", "operator");
    let preparation = store
        .prepare_activation("catalog", "operator", approval, V1)
        .unwrap();
    let activate = activation(V1, preparation);
    assert_eq!(
        store.commit_as("catalog", "operator", &activate).unwrap(),
        V2
    );
    let update = observation("observation-after", V2);
    let next = Head {
        revision: 6,
        generation: 2,
    };
    assert_eq!(store.commit("catalog", &update).unwrap(), next);
    assert_eq!(
        store.commit_as("catalog", "operator", &activate).unwrap(),
        V2
    );
    assert_eq!(store.commit("catalog", &update).unwrap(), next);
    let mut different = update;
    different.actor = "different-planner".into();
    assert!(matches!(
        store.commit("catalog", &different),
        Err(Error::CommandReuse(_))
    ));
    let wrong_generation = observation(
        "observation-stale",
        Head {
            revision: 6,
            generation: 1,
        },
    );
    assert!(
        matches!(store.commit("catalog", &wrong_generation), Err(Error::Stale { current, .. }) if current == next)
    );
    assert_eq!(store.read("catalog", None).unwrap().0, next);
}

#[test]
fn failed_receipt_insert_rolls_back_the_revision_and_activation() {
    let (dir, mut store) = seeded();
    let path = dir.path().join("context.db");
    let injector = rusqlite::Connection::open(&path).unwrap();
    injector
        .execute_batch(
            "CREATE TRIGGER fail_receipt BEFORE INSERT ON receipts
         BEGIN SELECT RAISE(ABORT, 'injected receipt failure'); END;",
        )
        .unwrap();
    let approval = approve(&mut store, "catalog", "operator");
    let preparation = store
        .prepare_activation("catalog", "operator", approval, V1)
        .unwrap();
    let request = activation(V1, preparation);
    let error = store
        .commit_as("catalog", "operator", &request)
        .unwrap_err();
    assert!(error.to_string().contains("injected receipt failure"));
    drop(store);

    let mut store = Store::open(&path).unwrap();
    assert_eq!(store.read("catalog", None).unwrap().0, V1);
    assert!(matches!(
        store.read("catalog", Some(5)),
        Err(Error::NotFound { .. })
    ));
    assert_eq!(
        read(&store, "catalog", None)["release"],
        json!(Release::V1.binding())
    );
    injector.execute_batch("DROP TRIGGER fail_receipt").unwrap();
    assert_eq!(
        store.commit_as("catalog", "operator", &request).unwrap(),
        V2
    );
}

#[test]
fn scope_and_failed_migration_leave_other_work_and_history_intact() {
    let (_dir, mut store) = seeded();
    store.import("billing", fixture()).unwrap();
    let billing = read(&store, "billing", None);
    assert_eq!(
        billing["mandatory"]["constraints"][0]["?constraint"],
        "constraint-billing"
    );
    assert!(
        billing["mandatory"]["decisions"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(matches!(
        store.commit("billing", &observation("observation-foreign", V1)),
        Err(Error::Invalid(_))
    ));
    assert_eq!(read(&store, "billing", None), billing);

    let mut risky = observation("observation-undocumented", V1);
    risky.change = Change::RecordObservation {
        id: "observation-undocumented".into(),
        text: "A possible delay.".into(),
        category: "delivery-risk".into(),
        evidence: None,
    };
    let inserted = store.commit("catalog", &risky).unwrap();
    let approval = approve(&mut store, "catalog", "operator");
    assert!(
        store
            .prepare_activation("catalog", "operator", approval, inserted)
            .unwrap_err()
            .to_string()
            .contains("undocumented")
    );
    assert_eq!(store.read("catalog", None).unwrap().0, inserted);
    assert_eq!(read(&store, "billing", None), billing);
    assert_eq!(
        read(&store, "catalog", Some(4))["optional"]["observations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn rejects_substituted_release_digests_and_ir_bytes() {
    let mut fixture: Value = serde_json::from_slice(&fs::read(FIXTURE).unwrap()).unwrap();
    fixture["release"]["digest"] = json!("sha256:substitution");
    let (_dir, mut store) = seeded();
    assert!(matches!(
        store.import("billing", serde_json::from_value(fixture).unwrap()),
        Err(Error::Invalid(_))
    ));
    let (_, snapshot) = store.read("catalog", None).unwrap();
    assert!(
        handoff_from_ir(&snapshot, "catalog", b"{}")
            .unwrap_err()
            .to_string()
            .contains("digest")
    );
}

#[test]
fn registry_rejects_unpublished_or_rebound_releases() {
    let (dir, mut store) = seeded();
    let release = Release::V2.binding();
    assert!(matches!(
        store.approve_activation("catalog", "operator", &release),
        Err(Error::Unpublished(_))
    ));
    assert!(store.publish(&release, b"{}").is_err());
    let changed = [V2_IR, b"\n"].concat();
    let rebound = Binding {
        id: release.id.clone(),
        digest: format!("sha256:{:x}", Sha256::digest(&changed)),
    };
    assert!(matches!(
        store.publish(&rebound, &changed),
        Err(Error::Invalid(_))
    ));
    store.publish(&release, V2_IR).unwrap();
    store.publish(&release, V2_IR).unwrap();

    assert!(matches!(
        store.publish(&rebound, &changed),
        Err(Error::ReleaseConflict(_))
    ));
    assert!(matches!(
        store.approve_activation("catalog", "operator", &rebound),
        Err(Error::Unpublished(_))
    ));
    let inspect = rusqlite::Connection::open(dir.path().join("context.db")).unwrap();
    let artifact: Vec<u8> = inspect
        .query_row("SELECT artifact FROM ontology_releases", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(artifact, V2_IR);
    assert!(
        inspect
            .execute("DELETE FROM ontology_releases", [])
            .is_err()
    );
}

#[test]
fn revocation_and_scope_checks_match_the_activation_trace() {
    let (_dir, mut store) = seeded();
    store.import("billing", fixture()).unwrap();
    let approval = approve(&mut store, "catalog", "operator");
    assert!(matches!(
        store.prepare_activation("billing", "operator", approval, V1),
        Err(Error::Unauthorized(_))
    ));
    assert!(matches!(
        store.prepare_activation("catalog", "other", approval, V1),
        Err(Error::Unauthorized(_))
    ));
    let staged = store
        .prepare_activation("catalog", "operator", approval, V1)
        .unwrap();
    assert_eq!(
        store
            .prepare_activation("catalog", "operator", approval, V1)
            .unwrap(),
        staged
    );
    let stale_approval = activation(V1, staged);

    assert!(matches!(
        store.commit_as("billing", "operator", &stale_approval),
        Err(Error::Unauthorized(_))
    ));
    assert!(matches!(
        store.commit_as("catalog", "other", &stale_approval),
        Err(Error::Unauthorized(_))
    ));
    let another_principal = Request {
        actor: "other".into(),
        ..activation(V1, staged)
    };
    assert!(matches!(
        store.commit_as("catalog", "other", &another_principal),
        Err(Error::Unauthorized(_))
    ));
    assert!(matches!(
        store.commit("catalog", &stale_approval),
        Err(Error::Unauthorized(_))
    ));
    store.revoke_activation(approval).unwrap();
    assert!(matches!(
        store.commit_as("catalog", "operator", &stale_approval),
        Err(Error::Unauthorized(_))
    ));
    let renewed = approve(&mut store, "catalog", "operator");
    assert_ne!(approval, renewed);
    assert!(matches!(
        store.commit_as("catalog", "operator", &stale_approval),
        Err(Error::Unauthorized(_))
    ));
    assert_eq!(store.read("catalog", None).unwrap().0, V1);
    assert_eq!(store.read("billing", None).unwrap().0, V1);
    assert!(matches!(
        store.read("catalog", Some(5)),
        Err(Error::NotFound { .. })
    ));

    let fresh = store
        .prepare_activation("catalog", "operator", renewed, V1)
        .unwrap();
    let request = activation(V1, fresh);
    assert_eq!(
        store.commit_as("catalog", "operator", &request).unwrap(),
        V2
    );
    store.revoke_activation(renewed).unwrap();
    assert_eq!(
        store.commit_as("catalog", "operator", &request).unwrap(),
        V2
    );
    assert!(matches!(
        store.commit_as("catalog", "other", &request),
        Err(Error::Unauthorized(_))
    ));
    assert!(matches!(
        store.read("catalog", Some(6)),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn handing_a_stale_preparation_a_fresh_request_token_does_not_rebase_it() {
    let (_dir, mut store) = seeded();
    let approval = approve(&mut store, "catalog", "operator");
    let staged = store
        .prepare_activation("catalog", "operator", approval, V1)
        .unwrap();
    let current = store
        .commit("catalog", &observation("observation-later", V1))
        .unwrap();
    let request = activation(current, staged);
    assert!(matches!(store.commit_as("catalog", "operator", &request),
        Err(Error::Stale { expected: V1, current: actual }) if actual == current));
    assert_eq!(store.read("catalog", None).unwrap().0, current);
    assert!(matches!(
        store.read("catalog", Some(6)),
        Err(Error::NotFound { .. })
    ));
}

#[test]
fn two_preparations_compete_for_one_head() {
    let (dir, mut store) = seeded();
    let operator = approve(&mut store, "catalog", "operator");
    let steward = approve(&mut store, "catalog", "steward");
    let first = store
        .prepare_activation("catalog", "operator", operator, V1)
        .unwrap();
    let second = store
        .prepare_activation("catalog", "steward", steward, V1)
        .unwrap();
    let path = dir.path().join("context.db");
    let barrier = Barrier::new(2);
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| {
            let mut gate = Store::open(&path).unwrap();
            barrier.wait();
            gate.commit_as("catalog", "operator", &activation(V1, first))
        });
        let b = scope.spawn(|| {
            let mut gate = Store::open(&path).unwrap();
            let mut request = activation(V1, second);
            request.command_id = "second-activation".into();
            request.actor = "steward".into();
            barrier.wait();
            gate.commit_as("catalog", "steward", &request)
        });
        (a.join().unwrap(), b.join().unwrap())
    });
    assert!(matches!(
        (a, b),
        (Ok(V2), Err(Error::Stale { current: V2, .. }))
            | (Err(Error::Stale { current: V2, .. }), Ok(V2))
    ));
    assert_eq!(store.read("catalog", None).unwrap().0, V2);
    assert!(matches!(
        store.read("catalog", Some(6)),
        Err(Error::NotFound { .. })
    ));
}
