use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Change, Error, Result, require};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    V1,
    V2,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub id: String,
    pub digest: String,
}

impl Release {
    pub fn binding(self) -> Binding {
        let (id, digest) = match self {
            Self::V1 => (
                "contextist@1",
                "sha256:3ce4622a660ff0d7c1fa624d1451c3ee756a66863082fb0844f30a2d2e08dc57",
            ),
            Self::V2 => (
                "contextist@2",
                "sha256:4039d5168bd2adb1cd5b7530d3a64af76e2d3ef39bc1c2fd74be7e9491c13bc8",
            ),
        };
        Binding {
            id: id.into(),
            digest: digest.into(),
        }
    }

    pub(crate) fn identify(binding: &Binding) -> Result<Self> {
        [Self::V1, Self::V2]
            .into_iter()
            .find(|release| release.binding() == *binding)
            .ok_or_else(|| {
                crate::Error::Invalid("unknown ontology release or mismatched digest".into())
            })
    }
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
enum Kind {
    Work,
    Actor,
    Objective,
    Constraint,
    Decision,
    Evidence,
    Proposal,
    Observation,
    OpenQuestion,
    Checkpoint,
    DeliveryRisk,
}

#[derive(Clone, Copy)]
enum Field {
    Text,
    Work,
    Revision,
    QuestionState,
}

impl Kind {
    fn fields(self) -> &'static [(&'static str, Field)] {
        use Field::*;
        match self {
            Self::Work => &[(":work/key", Text), (":work/title", Text)],
            Self::Actor => &[(":actor/name", Text)],
            Self::Objective => &[(":objective/work", Work), (":objective/text", Text)],
            Self::Constraint => &[(":constraint/work", Work), (":constraint/text", Text)],
            Self::Decision => &[(":decision/work", Work), (":decision/text", Text)],
            Self::Evidence => &[(":evidence/work", Work), (":evidence/source", Text)],
            Self::Proposal => &[(":proposal/work", Work), (":proposal/text", Text)],
            Self::Observation => &[
                (":observation/work", Work),
                (":observation/text", Text),
                (":observation/category", Text),
            ],
            Self::OpenQuestion => &[
                (":open-question/work", Work),
                (":open-question/text", Text),
                (":open-question/state", QuestionState),
            ],
            Self::Checkpoint => &[
                (":checkpoint/work", Work),
                (":checkpoint/revision", Revision),
                (":checkpoint/next-step", Text),
            ],
            Self::DeliveryRisk => &[
                (":delivery-risk/work", Work),
                (":delivery-risk/summary", Text),
            ],
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Entity {
    id: String,
    #[serde(rename = "type")]
    kind: Kind,
    fields: BTreeMap<String, Value>,
}

impl Entity {
    fn work(&self) -> Option<&str> {
        if self.kind == Kind::Work {
            return Some(&self.id);
        }
        self.kind
            .fields()
            .iter()
            .find(|(_, field)| matches!(field, Field::Work))
            .and_then(|(key, _)| self.fields.get(*key)?.as_str())
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "kebab-case")]
enum Relation {
    Supports,
    GovernedBy,
    SupportedBy,
    Supersedes,
    ProposedBy,
    AuthorizedBy,
    Confirms,
    DocumentedBy,
    DerivedFrom,
    SubstantiatedBy,
}

impl Relation {
    fn endpoints(self) -> (Kind, Kind) {
        use Kind::*;
        match self {
            Self::Supports => (Decision, Objective),
            Self::GovernedBy => (Decision, Constraint),
            Self::SupportedBy => (Decision, Evidence),
            Self::Supersedes => (Decision, Decision),
            Self::ProposedBy => (Proposal, Actor),
            Self::AuthorizedBy => (Decision, Actor),
            Self::Confirms => (Decision, Proposal),
            Self::DocumentedBy => (Observation, Evidence),
            Self::DerivedFrom => (DeliveryRisk, Observation),
            Self::SubstantiatedBy => (DeliveryRisk, Evidence),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Supports => "supports",
            Self::GovernedBy => "governed-by",
            Self::SupportedBy => "supported-by",
            Self::Supersedes => "supersedes",
            Self::ProposedBy => "proposed-by",
            Self::AuthorizedBy => "authorized-by",
            Self::Confirms => "confirms",
            Self::DocumentedBy => "documented-by",
            Self::DerivedFrom => "derived-from",
            Self::SubstantiatedBy => "substantiated-by",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Link {
    #[serde(rename = "type")]
    relation: Relation,
    from: String,
    to: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub(crate) revision: i64,
    pub(crate) parent: i64,
    pub(crate) release: Binding,
    entities: Vec<Entity>,
    links: Vec<Link>,
}

impl Snapshot {
    pub(crate) fn new_work(work: &str, title: &str) -> Result<Self> {
        require(!title.trim().is_empty(), || "work title is required".into())?;
        let snapshot = Self {
            revision: 1,
            parent: 0,
            release: Release::V1.binding(),
            entities: vec![Entity {
                id: work.into(),
                kind: Kind::Work,
                fields: BTreeMap::from([
                    (":work/key".into(), json!(work)),
                    (":work/title".into(), json!(title)),
                ]),
            }],
            links: Vec::new(),
        };
        snapshot.validate_work(work)?;
        Ok(snapshot)
    }

    pub(crate) fn work_title(&self, work: &str) -> &str {
        self.entities
            .iter()
            .find(|entity| entity.kind == Kind::Work && entity.id == work)
            .and_then(|entity| entity.fields[":work/title"].as_str())
            .expect("validated work snapshot")
    }

    pub(crate) fn evidence_references(&self) -> Vec<Value> {
        let mut evidence: Vec<_> = self
            .entities
            .iter()
            .filter(|entity| entity.kind == Kind::Evidence)
            .collect();
        evidence.sort_by_key(|entity| &entity.id);
        evidence.into_iter().map(evidence_row).collect()
    }

    pub(crate) fn evidence_reference(&self, id: &str) -> Option<Value> {
        self.entities
            .iter()
            .find(|entity| entity.kind == Kind::Evidence && entity.id == id)
            .map(evidence_row)
    }

    pub(crate) fn observation_evidence(&self, id: &str) -> Vec<&str> {
        let mut evidence: Vec<_> = self
            .links
            .iter()
            .filter(|link| link.relation == Relation::DocumentedBy && link.from == id)
            .map(|link| link.to.as_str())
            .collect();
        evidence.sort_unstable();
        evidence
    }

    pub(crate) fn apply_operation(
        &mut self,
        work: &str,
        principal: &str,
        revision: i64,
        change: &Change,
    ) -> Result<()> {
        let (id, kind, fields) = match change {
            Change::RegisterObjective { id, text } => (
                id,
                Kind::Objective,
                BTreeMap::from([
                    (":objective/work".into(), json!(work)),
                    (":objective/text".into(), record_text(text)?),
                ]),
            ),
            Change::RegisterConstraint { id, text } => (
                id,
                Kind::Constraint,
                BTreeMap::from([
                    (":constraint/work".into(), json!(work)),
                    (":constraint/text".into(), record_text(text)?),
                ]),
            ),
            Change::RegisterEvidence { id, source } => (
                id,
                Kind::Evidence,
                BTreeMap::from([
                    (":evidence/work".into(), json!(work)),
                    (":evidence/source".into(), record_text(source)?),
                ]),
            ),
            Change::RegisterQuestion { id, text } => (
                id,
                Kind::OpenQuestion,
                BTreeMap::from([
                    (":open-question/work".into(), json!(work)),
                    (":open-question/text".into(), record_text(text)?),
                    (":open-question/state".into(), json!("open")),
                ]),
            ),
            Change::ResolveQuestion { id } => {
                let question = self
                    .entities
                    .iter_mut()
                    .find(|entity| entity.id == *id && entity.kind == Kind::OpenQuestion)
                    .ok_or_else(|| Error::Invalid(format!("unknown question {id}")))?;
                require(question.fields[":open-question/state"] == "open", || {
                    format!("question {id} is already resolved")
                })?;
                question
                    .fields
                    .insert(":open-question/state".into(), json!("resolved"));
                return Ok(());
            }
            Change::SaveCheckpoint { id, next_step } => {
                let fields = BTreeMap::from([
                    (":checkpoint/work".into(), json!(work)),
                    (":checkpoint/revision".into(), json!(revision)),
                    (":checkpoint/next-step".into(), record_text(next_step)?),
                ]);
                if let Some(existing) = self.entities.iter_mut().find(|entity| entity.id == *id) {
                    require(existing.kind == Kind::Checkpoint, || {
                        format!("{id} is not a checkpoint")
                    })?;
                    existing.fields = fields;
                    return Ok(());
                }
                (id, Kind::Checkpoint, fields)
            }
            Change::ConfirmDecision {
                id,
                text,
                objective,
                evidence,
            } => {
                require(valid_id(principal), || {
                    "a canonical actor ID is required for decision confirmation".into()
                })?;
                if !self.entities.iter().any(|entity| entity.id == principal) {
                    self.entities.push(Entity {
                        id: principal.into(),
                        kind: Kind::Actor,
                        fields: BTreeMap::from([(":actor/name".into(), json!(principal))]),
                    });
                }
                for (relation, to) in [
                    (Relation::Supports, objective.as_str()),
                    (Relation::SupportedBy, evidence.as_str()),
                    (Relation::AuthorizedBy, principal),
                ] {
                    self.links.push(Link {
                        relation,
                        from: id.clone(),
                        to: to.into(),
                    });
                }
                (
                    id,
                    Kind::Decision,
                    BTreeMap::from([
                        (":decision/work".into(), json!(work)),
                        (":decision/text".into(), record_text(text)?),
                    ]),
                )
            }
            _ => return Err(Error::Invalid("unsupported operational change".into())),
        };
        self.entities.push(Entity {
            id: id.clone(),
            kind,
            fields,
        });
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<Release> {
        let release = Release::identify(&self.release)?;
        require(
            self.revision > 0 && self.parent == self.revision - 1,
            || "invalid snapshot revision or parent".into(),
        )?;
        let entities: BTreeMap<_, _> = self.entities.iter().map(|e| (e.id.as_str(), e)).collect();
        require(entities.len() == self.entities.len(), || {
            "duplicate entity ID".into()
        })?;
        for entity in &self.entities {
            require(valid_id(&entity.id), || {
                format!("invalid entity ID {}", entity.id)
            })?;
            require(
                release == Release::V2 || entity.kind != Kind::DeliveryRisk,
                || "delivery risks require V2".into(),
            )?;
            let schema = entity.kind.fields();
            require(entity.fields.len() == schema.len(), || {
                format!("unexpected field count on {}", entity.id)
            })?;
            for (key, field) in schema {
                let valid = entity.fields.get(*key).is_some_and(|value| match field {
                    Field::Text => value.is_string(),
                    Field::Work => value
                        .as_str()
                        .and_then(|id| entities.get(id))
                        .is_some_and(|e| e.kind == Kind::Work),
                    Field::Revision => value
                        .as_i64()
                        .is_some_and(|rev| (1..=self.revision).contains(&rev)),
                    Field::QuestionState => matches!(value.as_str(), Some("open" | "resolved")),
                });
                require(valid, || {
                    format!("invalid or missing {key} on {}", entity.id)
                })?;
            }
            if entity.kind == Kind::Work {
                require(entity.fields[":work/key"] == entity.id, || {
                    format!("invalid work key {}", entity.id)
                })?;
            }
        }

        let mut edges = BTreeSet::new();
        let mut outgoing = BTreeMap::<&str, BTreeMap<Relation, Vec<&str>>>::new();
        for link in &self.links {
            let (from_kind, to_kind) = link.relation.endpoints();
            let from = entities.get(link.from.as_str());
            let to = entities.get(link.to.as_str());
            require(
                from.is_some_and(|e| e.kind == from_kind) && to.is_some_and(|e| e.kind == to_kind),
                || format!("invalid endpoints for {}", link.relation.name()),
            )?;
            require(
                to_kind == Kind::Actor || from.and_then(|e| e.work()) == to.and_then(|e| e.work()),
                || format!("cross-work relation {}", link.relation.name()),
            )?;
            require(edges.insert((link.relation, &link.from, &link.to)), || {
                format!("duplicate relation {}", link.relation.name())
            })?;
            outgoing
                .entry(&link.from)
                .or_default()
                .entry(link.relation)
                .or_default()
                .push(&link.to);
        }
        self.validate_decisions(&outgoing)?;
        Ok(release)
    }

    fn validate_decisions(
        &self,
        outgoing: &BTreeMap<&str, BTreeMap<Relation, Vec<&str>>>,
    ) -> Result<()> {
        let decisions: Vec<_> = self
            .entities
            .iter()
            .filter(|e| e.kind == Kind::Decision)
            .collect();
        let mut incoming: BTreeMap<_, usize> =
            decisions.iter().map(|e| (e.id.as_str(), 0)).collect();
        for decision in &decisions {
            let id = decision.id.as_str();
            let links = outgoing.get(id);
            require(
                links.is_some_and(|links| {
                    links.contains_key(&Relation::Supports)
                        && links.contains_key(&Relation::AuthorizedBy)
                }),
                || format!("incomplete confirmed decision {id}"),
            )?;
            for prior in links
                .and_then(|links| links.get(&Relation::Supersedes))
                .into_iter()
                .flatten()
            {
                *incoming
                    .get_mut(prior)
                    .expect("validated decision endpoint") += 1;
            }
        }
        let mut ready: Vec<_> = incoming
            .iter()
            .filter_map(|(&id, &count)| (count == 0).then_some(id))
            .collect();
        let mut visited = 0;
        while let Some(id) = ready.pop() {
            visited += 1;
            for prior in outgoing[id]
                .get(&Relation::Supersedes)
                .into_iter()
                .flatten()
            {
                let count = incoming
                    .get_mut(prior)
                    .expect("validated decision endpoint");
                *count -= 1;
                if *count == 0 {
                    ready.push(prior);
                }
            }
        }
        require(visited == decisions.len(), || "supersession cycle".into())
    }

    pub(crate) fn select(mut self, work: &str) -> Result<Self> {
        self.validate()?;
        require(
            self.entities
                .iter()
                .any(|e| e.kind == Kind::Work && e.id == work),
            || format!("unknown work {work}"),
        )?;
        let owned: BTreeSet<_> = self
            .entities
            .iter()
            .filter(|e| e.work() == Some(work))
            .map(|e| e.id.clone())
            .collect();
        self.links.retain(|link| owned.contains(&link.from));
        let actors: BTreeSet<_> = self
            .links
            .iter()
            .filter(|link| link.relation.endpoints().1 == Kind::Actor)
            .map(|link| link.to.as_str())
            .collect();
        self.entities
            .retain(|e| owned.contains(&e.id) || actors.contains(e.id.as_str()));
        Ok(self)
    }

    pub(crate) fn validate_work(&self, work: &str) -> Result<Release> {
        let release = self.validate()?;
        require(
            self.entities
                .iter()
                .any(|e| e.kind == Kind::Work && e.id == work)
                && self
                    .entities
                    .iter()
                    .all(|e| e.kind == Kind::Actor || e.work() == Some(work)),
            || format!("snapshot is outside work {work}"),
        )?;
        Ok(release)
    }

    pub(crate) fn add_observation(
        &mut self,
        work: &str,
        id: &str,
        text: &str,
        category: &str,
        evidence: Option<&str>,
    ) {
        self.entities.push(Entity {
            id: id.into(),
            kind: Kind::Observation,
            fields: BTreeMap::from([
                (":observation/work".into(), json!(work)),
                (":observation/text".into(), json!(text)),
                (":observation/category".into(), json!(category)),
            ]),
        });
        if let Some(evidence) = evidence {
            self.links.push(Link {
                relation: Relation::DocumentedBy,
                from: id.into(),
                to: evidence.into(),
            });
        }
    }

    pub(crate) fn has_recorded_observation(&self, id: &str, evidence: Option<&str>) -> bool {
        self.entities
            .iter()
            .any(|entity| entity.kind == Kind::Observation && entity.id == id)
            && self
                .links
                .iter()
                .filter(|link| link.relation == Relation::DocumentedBy && link.from == id)
                .map(|link| link.to.as_str())
                .eq(evidence)
    }

    pub(crate) fn has_issue(&self, id: &str) -> bool {
        self.entities
            .iter()
            .any(|entity| entity.kind == Kind::OpenQuestion && entity.id == id)
    }

    pub(crate) fn validate_rationale_pair(&self, issue: &str, position: &str) -> Result<()> {
        require(self.has_issue(issue), || {
            format!("unknown rationale issue {issue}")
        })?;
        require(
            self.entities
                .iter()
                .any(|entity| entity.kind == Kind::Proposal && entity.id == position),
            || format!("unknown rationale position {position}"),
        )
    }

    pub(crate) fn migrate(&mut self) -> Result<()> {
        require(Release::identify(&self.release)? == Release::V1, || {
            "activation only supports V1 to V2".into()
        })?;
        let mut risks = Vec::new();
        let mut links = Vec::new();
        for observation in self.entities.iter().filter(|e| {
            e.kind == Kind::Observation && e.fields[":observation/category"] == "delivery-risk"
        }) {
            let id = format!("risk-{}", observation.id);
            let evidence: Vec<_> = self
                .links
                .iter()
                .filter(|link| {
                    link.relation == Relation::DocumentedBy && link.from == observation.id
                })
                .collect();
            require(!evidence.is_empty(), || {
                format!(
                    "cannot migrate undocumented delivery risk {}",
                    observation.id
                )
            })?;
            risks.push(Entity {
                id: id.clone(),
                kind: Kind::DeliveryRisk,
                fields: BTreeMap::from([
                    (
                        ":delivery-risk/work".into(),
                        observation.fields[":observation/work"].clone(),
                    ),
                    (
                        ":delivery-risk/summary".into(),
                        observation.fields[":observation/text"].clone(),
                    ),
                ]),
            });
            links.push(Link {
                relation: Relation::DerivedFrom,
                from: id.clone(),
                to: observation.id.clone(),
            });
            links.extend(evidence.into_iter().map(|link| Link {
                relation: Relation::SubstantiatedBy,
                from: id.clone(),
                to: link.to.clone(),
            }));
        }
        self.entities.extend(risks);
        self.links.extend(links);
        self.release = Release::V2.binding();
        Ok(())
    }

    pub(crate) fn facts(&self) -> Vec<(String, String, Value)> {
        let mut facts: Vec<_> = self
            .entities
            .iter()
            .flat_map(|e| {
                e.fields
                    .iter()
                    .map(|(key, value)| (e.id.clone(), key.clone(), value.clone()))
            })
            .collect();
        for link in &self.links {
            let name = link.relation.name();
            let id = format!("link:{name}:{}:{}", link.from, link.to);
            facts.push((id.clone(), format!(":{name}/from"), json!(link.from)));
            facts.push((id, format!(":{name}/to"), json!(link.to)));
        }
        facts
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    let mut bytes = id.bytes();
    bytes.next().is_some_and(|byte| byte.is_ascii_lowercase())
        && bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

fn record_text(value: &str) -> Result<Value> {
    require(!value.trim().is_empty(), || {
        "record text or reference is required".into()
    })?;
    Ok(json!(value))
}

fn evidence_row(entity: &Entity) -> Value {
    json!({ "?evidence": entity.id, "?source": entity.fields[":evidence/source"] })
}
