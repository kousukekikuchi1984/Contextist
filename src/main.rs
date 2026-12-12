use std::{env, fs, io, path::Path, process::ExitCode};

use contextist::{
    Binding, Error, Head, Result, Store, export_provenance, export_rationale, handoff,
    handoff_from_ir,
};
use serde_json::json;

fn run(args: &[String]) -> Result<()> {
    let output = match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["init-db", database] => {
            Store::open(database)?;
            json!(null)
        }
        ["import", database, work, fixture] => {
            let mut store = Store::open(database)?;
            json!(store.import(work, serde_json::from_slice(&fs::read(fixture)?)?)?)
        }
        ["handoff", database, work] | ["handoff", database, work, _] => {
            let store = Store::open(database)?;
            let (head, snapshot) = store.read(work, revision(args.get(3).map(String::as_str))?)?;
            json!({ "generation": head.generation, "handoff": handoff(&snapshot, work)? })
        }
        ["export-prov", database, work, saved_revision, dataset] => {
            export_provenance(database, work, number(saved_revision, "revision")?, dataset)?
        }
        ["export-rationale", database, work, saved_revision, dataset] => {
            export_rationale(database, work, number(saved_revision, "revision")?, dataset)?
        }
        #[cfg(feature = "graph")]
        ["export-rdf", database, dataset] => {
            return contextist::export_rdf(Path::new(database), dataset, io::stdout().lock());
        }
        ["commit", database, work, request] => {
            let mut store = Store::open(database)?;
            json!(store.commit(work, &serde_json::from_slice(&fs::read(request)?)?)?)
        }
        ["commit-as", database, work, principal, request] => {
            let mut store = Store::open(database)?;
            json!(store.commit_as(
                work,
                principal,
                &serde_json::from_slice(&fs::read(request)?)?
            )?)
        }
        ["publish", database, id, digest, artifact] => {
            Store::open(database)?.publish(&binding(id, digest), &fs::read(artifact)?)?;
            json!(null)
        }
        ["approve", database, work, principal, id, digest] => {
            json!(Store::open(database)?.approve_activation(
                work,
                principal,
                &binding(id, digest)
            )?)
        }
        ["revoke", database, approval] => {
            Store::open(database)?.revoke_activation(number(approval, "approval")?)?;
            json!(null)
        }
        [
            "register-rationale-reason",
            database,
            work,
            issue,
            position,
            reason,
            explanation,
        ] => {
            Store::open(database)?.register_rationale_reason(
                work,
                issue,
                position,
                reason,
                explanation,
            )?;
            json!(null)
        }
        ["grant-rationale", database, work, issue, principal] => {
            json!(Store::open(database)?.grant_rationale(work, issue, principal)?)
        }
        ["revoke-rationale", database, grant] => {
            Store::open(database)?.revoke_rationale(number(grant, "rationale grant")?)?;
            json!(null)
        }
        [
            "prepare",
            database,
            work,
            principal,
            approval,
            rev,
            generation,
        ] => {
            let expected = Head {
                revision: number(rev, "revision")?,
                generation: number(generation, "generation")?,
            };
            json!(Store::open(database)?.prepare_activation(
                work,
                principal,
                number(approval, "approval")?,
                expected,
            )?)
        }
        ["check-ir", database, work, saved_revision, artifact] => {
            let store = Store::open(database)?;
            let (_, snapshot) = store.read(work, revision(Some(saved_revision))?)?;
            let compiled = handoff_from_ir(&snapshot, work, &fs::read(artifact)?)?;
            if compiled != handoff(&snapshot, work)? {
                return Err(Error::Invalid(
                    "compiled IR and native handoff differ".into(),
                ));
            }
            compiled
        }
        _ => {
            return Err(Error::Invalid(
                "Usage: contextist COMMAND DB ...\n\
             agent DB POLICY < REQUEST.json\n\
             init-db DB | import DB WORK FIXTURE | handoff DB WORK [REVISION]\n\
             export-prov DB WORK REVISION DATASET | export-rationale DB WORK REVISION DATASET\n\
             commit DB WORK REQUEST | commit-as DB WORK PRINCIPAL REQUEST\n\
             publish DB RELEASE DIGEST IR | approve DB WORK PRINCIPAL RELEASE DIGEST\n\
             revoke DB APPROVAL | prepare DB WORK PRINCIPAL APPROVAL REVISION GENERATION\n\
             register-rationale-reason DB WORK ISSUE POSITION REASON EXPLANATION\n\
             grant-rationale DB WORK ISSUE PRINCIPAL | revoke-rationale DB GRANT\n\
             check-ir DB WORK REVISION IR"
                    .into(),
            ));
        }
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn revision(value: Option<&str>) -> Result<Option<i64>> {
    value
        .map(|revision| number(revision, "revision"))
        .transpose()
}

fn number(value: &str, name: &str) -> Result<i64> {
    value
        .parse()
        .map_err(|_| Error::Invalid(format!("{name} must be an integer")))
}

fn binding(id: &str, digest: &str) -> Binding {
    Binding {
        id: id.into(),
        digest: digest.into(),
    }
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    if let [command, database, policy] = args.as_slice()
        && command == "agent"
    {
        let (success, response) =
            contextist::agent_response(Path::new(database), Path::new(policy), io::stdin().lock());
        println!("{response}");
        return if success {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
