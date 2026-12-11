use std::{env, fs, process::ExitCode};

use contextist::{Error, Result, Store, handoff, handoff_from_ir};
use serde_json::json;

fn run() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    let output = match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["import", database, work, fixture] => {
            let mut store = Store::open(database)?;
            json!(store.import(work, serde_json::from_slice(&fs::read(fixture)?)?)?)
        }
        ["handoff", database, work] | ["handoff", database, work, _] => {
            let store = Store::open(database)?;
            let (head, snapshot) = store.read(work, revision(args.get(3).map(String::as_str))?)?;
            json!({ "generation": head.generation, "handoff": handoff(&snapshot, work)? })
        }
        ["commit", database, work, request] => {
            let mut store = Store::open(database)?;
            json!(store.commit(work, &serde_json::from_slice(&fs::read(request)?)?)?)
        }
        ["check-ir", database, work, saved_revision, artifact] => {
            let store = Store::open(database)?;
            let (_, snapshot) = store.read(work, revision(Some(saved_revision))?)?;
            let compiled = handoff_from_ir(&snapshot, work, &fs::read(artifact)?)?;
            if compiled != handoff(&snapshot, work)? {
                return Err(Error::Invalid("compiled IR and native handoff differ".into()));
            }
            compiled
        }
        _ => return Err(Error::Invalid(
            "Usage: contextist import DB WORK FIXTURE | handoff DB WORK [REVISION] | commit DB WORK REQUEST | check-ir DB WORK REVISION IR".into()
        )),
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn revision(value: Option<&str>) -> Result<Option<i64>> {
    value
        .map(|revision| {
            revision
                .parse()
                .map_err(|_| Error::Invalid("revision must be an integer".into()))
        })
        .transpose()
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
