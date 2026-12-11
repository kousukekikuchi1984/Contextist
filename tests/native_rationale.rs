use std::{fs, path::PathBuf, sync::Barrier, thread};

use contextist::{
    Change, Error, Head, OutcomeStatus, OutcomeUpdate, Release, Request, Store, export_provenance,
    export_rationale,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use tempfile::{TempDir, tempdir};

const WORK: &str = "billing";
const POSITION: &str = "reviewed-invoice-sample";
const REVIEW: &str = "review-procedure";
const CLOSE: &str = "month-end-close";
const REVIEWER: &str = "billing-review-lead";
const CLOSER: &str = "billing-close-lead";
const SOURCE: Head = Head {
    revision: 5,
    generation: 1,
};
const ACCEPTED: OutcomeStatus = OutcomeStatus::Accepted;
const REJECTED: OutcomeStatus = OutcomeStatus::Rejected;

struct Billing {
    _dir: TempDir,
    path: PathBuf,
    store: Store,
    review_grant: i64,
    close_grant: i64,
}

impl Billing {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let path = dir.path().join("context.db");
        let mut store = Store::open(&path).unwrap();
        let case: Value =
            serde_json::from_str(include_str!("../poc/decision-rationale/billing.json")).unwrap();
        let mut snapshot: Value = serde_json::from_str(include_str!(
            "../poc/open-ontology/fixtures/context-v1.json"
        ))
        .unwrap();
        store
            .import("catalog", serde_json::from_value(snapshot.clone()).unwrap())
            .unwrap();
        let catalog: Request = serde_json::from_str(include_str!(
            "../poc/decision-rationale/observe-review.json"
        ))
        .unwrap();
        assert_eq!(store.commit("catalog", &catalog).unwrap(), SOURCE);
        let entities = snapshot["entities"].as_array_mut().unwrap();
        entities.push(case["native_evidence"].clone());
        entities.push(json!({
            "id": case["position"]["id"], "type": "Proposal",
            "fields": {":proposal/work": WORK, ":proposal/text": case["position"]["label"]}
        }));
        let issues = case["issues"].as_array().unwrap();
        for issue in issues {
            entities.push(json!({
                "id": issue["id"], "type": "OpenQuestion",
                "fields": {
                    ":open-question/work": WORK, ":open-question/text": issue["label"],
                    ":open-question/state": "open"
                }
            }));
        }
        store
            .import(WORK, serde_json::from_value(snapshot).unwrap())
            .unwrap();
        let observation = serde_json::from_value(case["observation_request"].clone()).unwrap();
        assert_eq!(store.commit(WORK, &observation).unwrap(), SOURCE);
        for issue in issues {
            for reason in issue["arguments"].as_array().unwrap() {
                store
                    .register_rationale_reason(
                        WORK,
                        issue["id"].as_str().unwrap(),
                        POSITION,
                        reason["id"].as_str().unwrap(),
                        reason["claim"].as_str().unwrap(),
                    )
                    .unwrap();
            }
        }
        let review_grant = store.grant_rationale(WORK, REVIEW, REVIEWER).unwrap();
        let close_grant = store.grant_rationale(WORK, CLOSE, CLOSER).unwrap();
        Self {
            _dir: dir,
            path,
            store,
            review_grant,
            close_grant,
        }
    }

    fn review(&self, id: &str, base: Head, status: OutcomeStatus, reason: &str) -> Request {
        request(
            id,
            base,
            REVIEW,
            status,
            reason,
            REVIEWER,
            self.review_grant,
        )
    }

    fn record_initial(&mut self) -> Head {
        let review = self.review("initial-review", SOURCE, ACCEPTED, "known-cases");
        let head = self.store.commit_as(WORK, REVIEWER, &review).unwrap();
        let close = request(
            "initial-close",
            head,
            CLOSE,
            REJECTED,
            "partial-ledger",
            CLOSER,
            self.close_grant,
        );
        self.store.commit_as(WORK, CLOSER, &close).unwrap()
    }
}

fn request(
    id: &str,
    expected: Head,
    issue: &str,
    status: OutcomeStatus,
    reason: &str,
    actor: &str,
    grant: i64,
) -> Request {
    Request {
        expected,
        command_id: id.into(),
        actor: actor.into(),
        change: Change::RecordOutcome {
            outcome: OutcomeUpdate {
                issue: issue.into(),
                position: POSITION.into(),
                status,
                reason: reason.into(),
                evidence: "evidence-billing-review".into(),
                source_revision: SOURCE.revision,
                grant,
            },
        },
    }
}

#[test]
fn issue_scoped_outcomes_survive_reopen_and_activation() {
    let mut billing = Billing::new();
    assert!(
        billing
            .store
            .read_rationale(WORK, SOURCE.revision)
            .unwrap()
            .outcomes
            .is_empty()
    );
    let base = billing.record_initial();
    let before = billing.store.read_rationale(WORK, base.revision).unwrap();
    let update = billing.review("update-review", base, REJECTED, "missing-credit-notes");
    let next = billing.store.commit_as(WORK, REVIEWER, &update).unwrap();
    let after = billing.store.read_rationale(WORK, next.revision).unwrap();
    assert_eq!(before.outcomes.len(), 2);
    assert_eq!(after.outcomes.len(), 2);
    assert_eq!(before.outcomes[0], after.outcomes[0]);
    assert_eq!(before.outcomes[0].issue, CLOSE);
    assert_eq!(before.outcomes[1].issue, REVIEW);
    assert_eq!(before.outcomes[1].status, ACCEPTED);
    assert_eq!(after.outcomes[1].status, REJECTED);
    assert_eq!(after.outcomes[1].position, before.outcomes[0].position);
    assert_eq!(after.outcomes[1].reason, "missing-credit-notes");
    assert_eq!(after.outcomes[1].principal, REVIEWER);
    assert_eq!(after.outcomes[1].grant, billing.review_grant);
    assert_eq!(after.outcomes[1].source_revision, SOURCE.revision);
    assert_eq!(after.outcomes[1].revision, next.revision);
    assert!(
        billing
            .store
            .read_rationale("catalog", SOURCE.revision)
            .unwrap()
            .outcomes
            .is_empty()
    );
    let old_export = export_rationale(&billing.path, WORK, base.revision, "billing-test").unwrap();

    let release = Release::V2.binding();
    billing
        .store
        .publish(
            &release,
            include_bytes!("../poc/open-ontology/fixtures/contextist-v2.ir.json"),
        )
        .unwrap();
    let approval = billing
        .store
        .approve_activation(WORK, "operator", &release)
        .unwrap();
    let preparation = billing
        .store
        .prepare_activation(WORK, "operator", approval, next)
        .unwrap();
    let activation = Request {
        expected: next,
        command_id: "activate-billing".into(),
        actor: "operator".into(),
        change: Change::Activate { preparation },
    };
    let latest = billing
        .store
        .commit_as(WORK, "operator", &activation)
        .unwrap();
    drop(billing.store);

    let mut reopened = Store::open(&billing.path).unwrap();
    assert_eq!(
        reopened.read_rationale(WORK, base.revision).unwrap(),
        before
    );
    assert_eq!(reopened.read_rationale(WORK, next.revision).unwrap(), after);
    let activated = reopened.read_rationale(WORK, latest.revision).unwrap();
    assert_eq!(activated.release, release);
    assert_eq!(activated.outcomes, after.outcomes);
    assert_eq!(
        export_rationale(&billing.path, WORK, base.revision, "billing-test").unwrap(),
        old_export
    );
}

#[test]
fn revocation_blocks_new_writes_and_preserves_exact_receipt_replay() {
    let mut billing = Billing::new();
    let first = billing.review("approve", SOURCE, ACCEPTED, "known-cases");
    let head = billing.store.commit_as(WORK, REVIEWER, &first).unwrap();
    assert_eq!(
        billing
            .store
            .grant_rationale(WORK, REVIEW, REVIEWER)
            .unwrap(),
        billing.review_grant
    );
    let mut separate = Store::open(&billing.path).unwrap();
    separate.revoke_rationale(billing.review_grant).unwrap();
    let new_grant = separate.grant_rationale(WORK, REVIEW, REVIEWER).unwrap();
    assert_ne!(new_grant, billing.review_grant);
    let before = billing.store.read_rationale(WORK, head.revision).unwrap();
    let old_grant = billing.review("after-revocation", head, REJECTED, "missing-credit-notes");
    assert!(matches!(
        billing.store.commit_as(WORK, REVIEWER, &old_grant),
        Err(Error::RationaleUnauthorized(_))
    ));
    assert_eq!(
        billing.store.commit_as(WORK, REVIEWER, &first).unwrap(),
        head
    );
    assert!(matches!(
        billing.store.commit_as(WORK, CLOSER, &first),
        Err(Error::Unauthorized(_))
    ));
    let mut different = billing.review("approve", SOURCE, REJECTED, "missing-credit-notes");
    assert!(matches!(
        billing.store.commit_as(WORK, REVIEWER, &different),
        Err(Error::CommandReuse(_))
    ));
    assert_eq!(
        billing.store.read_rationale(WORK, head.revision).unwrap(),
        before
    );
    assert_eq!(billing.store.read(WORK, None).unwrap().0, head);
    different.command_id = "with-new-grant".into();
    different.expected = head;
    if let Change::RecordOutcome { outcome } = &mut different.change {
        outcome.grant = new_grant;
    }
    assert_eq!(
        billing
            .store
            .commit_as(WORK, REVIEWER, &different)
            .unwrap()
            .revision,
        head.revision + 1
    );
}

#[test]
fn stale_head_rev_and_generation_each_block_an_outcome_update() {
    let mut billing = Billing::new();
    let head = billing.record_initial();
    let before = billing.store.read_rationale(WORK, head.revision).unwrap();
    for expected in [
        SOURCE,
        Head {
            revision: head.revision,
            generation: head.generation + 1,
        },
    ] {
        let stale = billing.review("stale-outcome", expected, REJECTED, "missing-credit-notes");
        assert!(matches!(billing.store.commit_as(WORK, REVIEWER, &stale),
            Err(Error::Stale { current, .. }) if current == head));
    }
    assert_eq!(
        billing.store.read_rationale(WORK, head.revision).unwrap(),
        before
    );
    assert_eq!(billing.store.read(WORK, None).unwrap().0, head);
}

#[test]
fn reasons_grants_and_evidence_must_match_the_outcome_scope() {
    let mut billing = Billing::new();
    let other_reviewer = request(
        "other-reviewer",
        SOURCE,
        REVIEW,
        ACCEPTED,
        "known-cases",
        CLOSER,
        billing.close_grant,
    );
    assert!(matches!(
        billing.store.commit_as(WORK, CLOSER, &other_reviewer),
        Err(Error::RationaleUnauthorized(_))
    ));
    let other_reason = billing.review("wrong-reason", SOURCE, REJECTED, "partial-ledger");
    assert!(
        billing
            .store
            .commit_as(WORK, REVIEWER, &other_reason)
            .unwrap_err()
            .to_string()
            .contains("reason does not belong")
    );
    let mut foreign = billing.review("foreign-evidence", SOURCE, REJECTED, "missing-credit-notes");
    let Change::RecordOutcome { outcome } = &mut foreign.change else {
        unreachable!()
    };
    outcome.evidence = "evidence-review".into(); // Exists in the catalog observation at revision 5.
    assert!(
        billing
            .store
            .commit_as(WORK, REVIEWER, &foreign)
            .unwrap_err()
            .to_string()
            .contains("evidence must come from the observation")
    );
    let valid = billing.review("no-self-grant", SOURCE, ACCEPTED, "known-cases");
    assert!(matches!(
        billing.store.commit(WORK, &valid),
        Err(Error::RationaleUnauthorized(_))
    ));
    assert!(
        billing
            .store
            .register_rationale_reason(WORK, REVIEW, POSITION, "known-cases", "Changed claim.")
            .is_err()
    );
    assert_eq!(billing.store.read(WORK, None).unwrap().0, SOURCE);
    assert!(
        billing
            .store
            .read_rationale(WORK, SOURCE.revision)
            .unwrap()
            .outcomes
            .is_empty()
    );
}

#[test]
fn concurrent_outcome_updates_from_one_head_create_one_version() {
    let mut billing = Billing::new();
    let base = billing.record_initial();
    let first = billing.review("race-a", base, REJECTED, "missing-credit-notes");
    let second = billing.review("race-b", base, ACCEPTED, "known-cases");
    let barrier = Barrier::new(2);
    let path = &billing.path;
    let compete = |request: Request| {
        let mut store = Store::open(path).unwrap();
        barrier.wait();
        store.commit_as(WORK, REVIEWER, &request)
    };
    let (a, b) = thread::scope(|scope| {
        let a = scope.spawn(|| compete(first));
        let b = scope.spawn(|| compete(second));
        (a.join().unwrap(), b.join().unwrap())
    });
    let (winner, stale, status, command_id) = match (a, b) {
        (Ok(winner), Err(Error::Stale { current, .. })) => (winner, current, REJECTED, "race-a"),
        (Err(Error::Stale { current, .. }), Ok(winner)) => (winner, current, ACCEPTED, "race-b"),
        results => panic!("expected one commit and one stale write: {results:?}"),
    };
    assert_eq!(stale, winner);
    assert_eq!(winner.revision, base.revision + 1);
    let read = billing.store.read_rationale(WORK, winner.revision).unwrap();
    assert_eq!(read.outcomes[1].status, status);
    assert_eq!(read.outcomes[1].revision, winner.revision);
    let connection = Connection::open(path).unwrap();
    let writes: i64 = connection
        .query_row(
            "SELECT count(*) FROM rationale_outcomes WHERE work = 'billing' AND revision > ?1",
            [base.revision],
            |row| row.get(0),
        )
        .unwrap();
    let receipt: String = connection
        .query_row(
            "SELECT command_id FROM receipts WHERE work = 'billing' AND revision = ?1",
            [winner.revision],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(writes, 1);
    assert_eq!(receipt, command_id);
}

#[test]
fn failed_receipt_insert_rolls_back_outcome_revision_and_head() {
    let mut billing = Billing::new();
    let head = billing.record_initial();
    let before = billing.store.read_rationale(WORK, head.revision).unwrap();
    let injector = Connection::open(&billing.path).unwrap();
    injector
        .execute_batch(
            "CREATE TRIGGER fail_rationale_receipt BEFORE INSERT ON receipts
         WHEN NEW.command_id = 'rollback-outcome'
         BEGIN SELECT RAISE(ABORT, 'injected rationale receipt failure'); END;",
        )
        .unwrap();
    let update = billing.review("rollback-outcome", head, REJECTED, "missing-credit-notes");
    assert!(
        billing
            .store
            .commit_as(WORK, REVIEWER, &update)
            .unwrap_err()
            .to_string()
            .contains("injected rationale receipt failure")
    );
    drop(billing.store);

    let mut reopened = Store::open(&billing.path).unwrap();
    assert_eq!(reopened.read(WORK, None).unwrap().0, head);
    assert_eq!(
        reopened.read_rationale(WORK, head.revision).unwrap(),
        before
    );
    assert!(matches!(
        reopened.read_rationale(WORK, head.revision + 1),
        Err(Error::NotFound { .. })
    ));
    let writes: i64 = injector
        .query_row(
            "SELECT count(*) FROM rationale_outcomes WHERE work = 'billing' AND revision > ?1",
            [head.revision],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(writes, 0);
    injector
        .execute_batch("DROP TRIGGER fail_rationale_receipt")
        .unwrap();
    let new = reopened.commit_as(WORK, REVIEWER, &update).unwrap();
    assert_eq!(new.revision, head.revision + 1);
}

#[test]
fn historical_outcomes_and_reason_text_are_immutable() {
    let mut billing = Billing::new();
    let head = billing.record_initial();
    let before = billing.store.read_rationale(WORK, head.revision).unwrap();
    let connection = Connection::open(&billing.path).unwrap();
    for statement in [
        "UPDATE rationale_outcomes SET accepted = 0",
        "DELETE FROM rationale_outcomes",
        "UPDATE rationale_reasons SET explanation = 'Rewritten'",
        "DELETE FROM rationale_reasons",
    ] {
        assert!(connection.execute(statement, []).is_err(), "{statement}");
    }
    assert_eq!(
        billing.store.read_rationale(WORK, head.revision).unwrap(),
        before
    );
}

#[test]
fn version_two_history_is_available_before_and_after_migration() {
    let billing = Billing::new();
    let provenance =
        export_provenance(&billing.path, WORK, SOURCE.revision, "billing-test").unwrap();
    drop(billing.store);
    let legacy = Connection::open(&billing.path).unwrap();
    legacy
        .execute_batch(
            "DROP TABLE rationale_outcomes;
         DROP TABLE rationale_grants;
         DROP TABLE rationale_reasons;
         PRAGMA user_version = 2;",
        )
        .unwrap();
    drop(legacy);
    let db_before = fs::read(&billing.path).unwrap();
    let rationale = export_rationale(&billing.path, WORK, SOURCE.revision, "billing-test").unwrap();
    assert_eq!(fs::read(&billing.path).unwrap(), db_before);
    assert_eq!(rationale["@graph"].as_array().unwrap().len(), 1);
    let mut migrated = Store::open(&billing.path).unwrap();
    assert!(
        migrated
            .read_rationale(WORK, SOURCE.revision)
            .unwrap()
            .outcomes
            .is_empty()
    );
    assert_eq!(
        export_rationale(&billing.path, WORK, SOURCE.revision, "billing-test").unwrap(),
        rationale
    );
    assert_eq!(
        export_provenance(&billing.path, WORK, SOURCE.revision, "billing-test").unwrap(),
        provenance
    );
}
