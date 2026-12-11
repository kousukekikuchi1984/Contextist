use std::{cmp::Ordering, collections::BTreeMap};

use serde_json::{Value, json};

use crate::{Error, Release, Result, Snapshot};

type Row = BTreeMap<String, Value>;
type Fact = (String, String, Value);

#[derive(Clone, Debug)]
pub(crate) enum Clause {
    Match([String; 3]),
    Not(Vec<[String; 3]>),
}

pub(crate) struct Plan {
    pub find: Vec<String>,
    pub clauses: Vec<Clause>,
    pub order: Vec<(String, bool)>,
}

#[derive(Clone, Copy)]
enum Query {
    Objectives,
    Constraints,
    Decisions,
    Evidence,
    Questions,
    Checkpoints,
    Proposals,
    Observations,
    Risks,
}

impl Query {
    fn name(self) -> &'static str {
        match self {
            Self::Objectives => "objectives",
            Self::Constraints => "constraints",
            Self::Decisions => "active-decisions",
            Self::Evidence => "decision-evidence",
            Self::Questions => "unresolved-questions",
            Self::Checkpoints => "checkpoints",
            Self::Proposals => "proposals",
            Self::Observations => "observations",
            Self::Risks => "delivery-risks",
        }
    }

    fn plan(self) -> Plan {
        let (find, patterns): (&[&str], &[[&str; 3]]) = match self {
            Self::Objectives => (
                &["?objective", "?text"],
                &[
                    ["?objective", ":objective/work", "?work"],
                    ["?objective", ":objective/text", "?text"],
                ],
            ),
            Self::Constraints => (
                &["?constraint", "?text"],
                &[
                    ["?constraint", ":constraint/work", "?work"],
                    ["?constraint", ":constraint/text", "?text"],
                ],
            ),
            Self::Decisions => (
                &["?decision", "?text", "?objective", "?authorizer"],
                &[
                    ["?decision", ":decision/work", "?work"],
                    ["?decision", ":decision/text", "?text"],
                    ["?support", ":supports/from", "?decision"],
                    ["?support", ":supports/to", "?objective"],
                    ["?authorization", ":authorized-by/from", "?decision"],
                    ["?authorization", ":authorized-by/to", "?authorizer"],
                ],
            ),
            Self::Evidence => (
                &["?decision", "?evidence", "?source"],
                &[
                    ["?decision", ":decision/work", "?work"],
                    ["?support", ":supported-by/from", "?decision"],
                    ["?support", ":supported-by/to", "?evidence"],
                    ["?evidence", ":evidence/source", "?source"],
                ],
            ),
            Self::Questions => (
                &["?question", "?text"],
                &[
                    ["?question", ":open-question/work", "?work"],
                    ["?question", ":open-question/state", "open"],
                    ["?question", ":open-question/text", "?text"],
                ],
            ),
            Self::Checkpoints => (
                &["?checkpoint", "?revision", "?nextStep"],
                &[
                    ["?checkpoint", ":checkpoint/work", "?work"],
                    ["?checkpoint", ":checkpoint/revision", "?revision"],
                    ["?checkpoint", ":checkpoint/next-step", "?nextStep"],
                ],
            ),
            Self::Proposals => (
                &["?proposal", "?text", "?proposer"],
                &[
                    ["?proposal", ":proposal/work", "?work"],
                    ["?proposal", ":proposal/text", "?text"],
                    ["?authorship", ":proposed-by/from", "?proposal"],
                    ["?authorship", ":proposed-by/to", "?proposer"],
                ],
            ),
            Self::Observations => (
                &["?observation", "?text", "?category"],
                &[
                    ["?observation", ":observation/work", "?work"],
                    ["?observation", ":observation/text", "?text"],
                    ["?observation", ":observation/category", "?category"],
                ],
            ),
            Self::Risks => (
                &["?risk", "?summary", "?observation", "?evidence", "?source"],
                &[
                    ["?risk", ":delivery-risk/work", "?work"],
                    ["?risk", ":delivery-risk/summary", "?summary"],
                    ["?origin", ":derived-from/from", "?risk"],
                    ["?origin", ":derived-from/to", "?observation"],
                    ["?support", ":substantiated-by/from", "?risk"],
                    ["?support", ":substantiated-by/to", "?evidence"],
                    ["?evidence", ":evidence/source", "?source"],
                ],
            ),
        };
        let mut clauses: Vec<_> = patterns
            .iter()
            .map(|pattern| Clause::Match(pattern.map(str::to_owned)))
            .collect();
        match self {
            Self::Decisions => clauses.push(Clause::Not(vec![
                ["?edge", ":supersedes/to", "?decision"].map(str::to_owned),
            ])),
            Self::Proposals => clauses.push(Clause::Not(vec![
                ["?confirmation", ":confirms/to", "?proposal"].map(str::to_owned),
            ])),
            _ => {}
        }
        let order = if matches!(self, Self::Checkpoints) {
            vec![("?revision".into(), true), ("?checkpoint".into(), false)]
        } else {
            Vec::new()
        };
        Plan {
            find: find.iter().map(|term| (*term).into()).collect(),
            clauses,
            order,
        }
    }
}

fn join(facts: &[Fact], rows: Vec<Row>, [entity, attribute, value]: &[String; 3]) -> Vec<Row> {
    let mut result = Vec::new();
    for row in rows {
        for (id, _, stored) in facts.iter().filter(|(_, key, _)| key == attribute) {
            let mut candidate = row.clone();
            let terms = [(entity, Value::String(id.clone())), (value, stored.clone())];
            if terms.into_iter().all(|(term, value)| {
                if !term.starts_with('?') {
                    return value == term.as_str();
                }
                candidate
                    .entry(term.clone())
                    .or_insert_with(|| value.clone())
                    == &value
            }) {
                result.push(candidate);
            }
        }
    }
    result
}

fn evaluate(plan: &Plan, facts: &[Fact], work: &str) -> Result<Vec<Row>> {
    let mut rows = vec![BTreeMap::from([("?work".into(), json!(work))])];
    for clause in &plan.clauses {
        match clause {
            Clause::Match(pattern) => rows = join(facts, rows, pattern),
            Clause::Not(patterns) => rows.retain(|row| {
                patterns
                    .iter()
                    .fold(vec![row.clone()], |rows, pattern| {
                        join(facts, rows, pattern)
                    })
                    .is_empty()
            }),
        }
    }
    let mut projected = Vec::<Row>::new();
    for row in rows {
        let projection = plan
            .find
            .iter()
            .map(|name| {
                row.get(name)
                    .cloned()
                    .map(|value| (name.clone(), value))
                    .ok_or_else(|| Error::Invalid(format!("unbound query variable {name}")))
            })
            .collect::<Result<Row>>()?;
        projected.push(projection);
    }
    projected.sort_by(|left, right| {
        for (variable, descending) in &plan.order {
            let (a, b) = (&left[variable], &right[variable]);
            let order = match (a.as_i64(), b.as_i64()) {
                (Some(a), Some(b)) => a.cmp(&b),
                _ => a.as_str().cmp(&b.as_str()),
            };
            if order != Ordering::Equal {
                return if *descending { order.reverse() } else { order };
            }
        }
        // Stable ordering for the query's set of projected rows.
        left.iter()
            .map(|(key, value)| (key, value.to_string()))
            .cmp(right.iter().map(|(key, value)| (key, value.to_string())))
    });
    projected.dedup();
    Ok(projected)
}

pub fn handoff(snapshot: &Snapshot, work: &str) -> Result<Value> {
    render(snapshot, work, None)
}

pub(crate) fn render(
    snapshot: &Snapshot,
    work: &str,
    compiled: Option<&BTreeMap<String, Plan>>,
) -> Result<Value> {
    let release = snapshot.validate_work(work)?;
    let facts = snapshot.facts();
    let run = |query: Query| {
        if let Some(plans) = compiled {
            let plan = plans
                .get(query.name())
                .ok_or_else(|| Error::Invalid(format!("IR missing query {}", query.name())))?;
            evaluate(plan, &facts, work)
        } else {
            evaluate(&query.plan(), &facts, work)
        }
    };

    let decisions = run(Query::Decisions)?;
    let mut evidence = run(Query::Evidence)?;
    evidence.retain(|row| {
        decisions
            .iter()
            .any(|decision| decision["?decision"] == row["?decision"])
    });
    let mut supplemental = json!({
        "proposals": run(Query::Proposals)?,
        "observations": run(Query::Observations)?,
    });
    if release == Release::V2 {
        supplemental["deliveryRisks"] = json!(run(Query::Risks)?);
    }
    Ok(json!({
        "workId": work,
        "revision": snapshot.revision,
        "release": snapshot.release,
        "mandatory": {
            "objectives": run(Query::Objectives)?,
            "constraints": run(Query::Constraints)?,
            "decisions": decisions,
            "evidence": evidence,
            "questions": run(Query::Questions)?,
            "checkpoint": run(Query::Checkpoints)?.first(),
        },
        "optional": supplemental,
    }))
}
