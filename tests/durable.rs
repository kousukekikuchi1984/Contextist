use std::{fs, path::Path, process::Command, sync::Barrier, thread};

use contextist::{
    Change, Error, Head, Release, Request, Snapshot, Store, handoff, handoff_from_ir,
};
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/poc/open-ontology/fixtures/context-v1.json"
);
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

fn activation(expected: Head) -> Request {
    Request {
        expected,
        command_id: "activate-v2".into(),
        actor: "operator".into(),
        change: Change::ActivateV2,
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
    fs::write(&request, serde_json::to_vec(&activation(V1)).unwrap()).unwrap();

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

    let activated = cli(&db, &["commit", "catalog", request.to_str().unwrap()]);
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
    let (dir, _) = seeded();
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
            store.commit("catalog", &activation(V1))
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
            let migrated = store.commit("catalog", &activation(current)).unwrap();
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
    let activate = activation(V1);
    assert_eq!(store.commit("catalog", &activate).unwrap(), V2);
    let update = observation("observation-after", V2);
    let next = Head {
        revision: 6,
        generation: 2,
    };
    assert_eq!(store.commit("catalog", &update).unwrap(), next);
    assert_eq!(store.commit("catalog", &activate).unwrap(), V2);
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
    let request = activation(V1);
    let error = store.commit("catalog", &request).unwrap_err();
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
    assert_eq!(store.commit("catalog", &request).unwrap(), V2);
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
    assert!(
        store
            .commit("catalog", &activation(inserted))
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
