#![cfg(feature = "service")]

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Command, Stdio},
};

use contextist::{Change, Head, Request, Store};
use serde_json::{Value, json};

const WORK: &str = "delegist-live-handoff";
const TOKEN: &str = "local-test-token-not-for-real-connections";

fn fixture(directory: &Path) {
    let mut store = Store::open(directory.join("contextist.db")).unwrap();
    let mut commit = |work, expected, command_id: &str, change| {
        store
            .commit_as(
                work,
                "operator",
                &Request {
                    expected,
                    command_id: command_id.into(),
                    actor: "operator".into(),
                    change,
                },
            )
            .unwrap()
    };
    let empty = Head {
        revision: 0,
        generation: 0,
    };
    let other_head = commit(
        "other-work",
        empty,
        "other-init",
        Change::InitializeWork {
            title: "Other".into(),
        },
    );
    commit(
        "other-work",
        other_head,
        "other-probe",
        Change::RegisterEvidence {
            id: "probe".into(),
            source: "fixture:private".into(),
        },
    );
    let head = commit(
        WORK,
        empty,
        "init",
        Change::InitializeWork {
            title: "Handoff".into(),
        },
    );
    let head = commit(
        WORK,
        head,
        "probe",
        Change::RegisterEvidence {
            id: "probe".into(),
            source: "fixture:probe".into(),
        },
    );
    let head = commit(
        WORK,
        head,
        "observation",
        Change::RecordObservation {
            id: "observed".into(),
            text: "Checked the evidence.".into(),
            category: "progress".into(),
            evidence: Some("probe".into()),
        },
    );
    commit(
        WORK,
        head,
        "checkpoint",
        Change::SaveCheckpoint {
            id: "handoff".into(),
            next_step: "Verify evidence probe.".into(),
        },
    );
    fs::write(
        directory.join("policy.json"),
        json!({
            "principal": "reader", "work": {WORK: ["read"]},
        })
        .to_string(),
    )
    .unwrap();
    fs::write(directory.join("token"), TOKEN).unwrap();
}

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(directory: &Path, graph: bool) -> (Server, String) {
    let mut server = Server(
        Command::new(env!("CARGO_BIN_EXE_contextist-service"))
            .args([
                "--bind",
                "127.0.0.1:0",
                if graph { "--rdf" } else { "--db" },
            ])
            .arg(directory.join(if graph {
                "contextist.nq"
            } else {
                "contextist.db"
            }))
            .arg("--policy")
            .arg(directory.join("policy.json"))
            .arg("--token-file")
            .arg(directory.join("token"))
            .stderr(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut line = String::new();
    BufReader::new(server.0.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let address = line
        .trim()
        .strip_prefix("Contextist listening on ")
        .unwrap_or_else(|| panic!("server failed: {line}"));
    (server, format!("http://{address}"))
}

fn post(base: &str, path: &str, body: Value, headers: &[&str]) -> (u16, Value) {
    let mut command = Command::new("curl");
    command
        .args([
            "--silent",
            "--show-error",
            "--max-time",
            "5",
            "--noproxy",
            "*",
        ])
        .args([
            "--write-out",
            "\n%{http_code}",
            "--header",
            "Content-Type: application/json",
        ])
        .args([
            "--header",
            "Accept: application/json, text/event-stream",
            "--data-binary",
            "@-",
        ]);
    for header in headers {
        command.args(["--header", header]);
    }
    let mut child = command
        .arg(format!("{base}{path}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(body.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let output = String::from_utf8(output.stdout).unwrap();
    let (body, status) = output.rsplit_once('\n').unwrap();
    (
        status.parse().unwrap(),
        serde_json::from_str(body).unwrap_or_else(|_| json!(body)),
    )
}

#[test]
fn mcp_read_contract_is_equivalent_across_sqlite_and_rdf() {
    let directory = tempfile::tempdir().unwrap();
    let directory = directory.path();
    fixture(directory);
    let database = directory.join("contextist.db");
    let mut rdf = Vec::new();
    contextist::export_rdf(&database, "service-fixture", &mut rdf).unwrap();
    let provenance = contextist::export_provenance(&database, WORK, 3, "service-fixture").unwrap();
    let nodes = provenance["@graph"].as_array().unwrap();
    let evidence_iri = nodes
        .iter()
        .find_map(|node| node["ctx:documentedBy"]["@id"].as_str())
        .unwrap();
    let revision_iri = nodes
        .iter()
        .find(|node| node["ctx:mappingVersion"] == 1)
        .unwrap()["@id"]
        .as_str()
        .unwrap();
    let rdf_text = std::str::from_utf8(&rdf).unwrap();
    assert!(
        rdf_text
            .lines()
            .any(|line| line.contains(&format!("<{evidence_iri}>"))
                && line.ends_with(&format!("<{revision_iri}> .")))
    );
    fs::write(directory.join("contextist.nq"), &rdf).unwrap();

    assert_eq!(verify_mcp(directory, false), verify_mcp(directory, true));
}

fn verify_mcp(directory: &Path, graph: bool) -> Vec<Value> {
    let policy = fs::read(directory.join("policy.json")).unwrap();
    let (_server, base) = start(directory, graph);
    let token = format!("Authorization: Bearer {TOKEN}");
    let headers = [token.as_str(), "MCP-Protocol-Version: 2025-11-25"];
    assert_eq!(post(&base, "/mcp", json!({}), &[]).0, 401);
    assert_eq!(
        post(
            &base,
            "/mcp",
            json!({}),
            &["Authorization: Bearer incorrect"]
        )
        .0,
        401
    );
    assert_eq!(
        post(
            &base,
            "/mcp",
            json!({}),
            &[&token, "Host: unexpected.example"]
        )
        .0,
        400
    );
    assert_eq!(
        post(
            &base,
            "/mcp",
            json!({}),
            &[&token, "Origin: https://unexpected.example"]
        )
        .0,
        403
    );

    let rpc = |method, params| {
        let (status, reply) = post(
            &base,
            "/mcp",
            json!({
                "jsonrpc": "2.0", "id": 1, "method": method, "params": params,
            }),
            &headers,
        );
        assert_eq!(status, 200, "{reply}");
        reply
    };
    let initialized = rpc(
        "initialize",
        json!({
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "contextist-test", "version": "1"},
        }),
    );
    assert_eq!(
        initialized["result"]["protocolVersion"], "2025-11-25",
        "{initialized}"
    );
    assert_eq!(initialized["result"]["serverInfo"]["name"], "contextist");
    assert_eq!(
        post(
            &base,
            "/mcp",
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            &headers
        )
        .0,
        202
    );
    let tools = rpc("tools/list", json!({}));
    let mut names: Vec<_> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["list_work", "read", "read_evidence"]);
    let call = |name, arguments| rpc("tools/call", json!({"name": name, "arguments": arguments}));
    let list = call("list_work", json!({}));
    let works = list["result"]["structuredContent"]["works"]
        .as_array()
        .unwrap();
    assert_eq!(works.len(), 1);
    assert_eq!(works[0]["work"], WORK);
    let latest = call("read", json!({"work": WORK}));
    let latest = &latest["result"]["structuredContent"];
    assert_eq!(latest["head"]["revision"], 4);
    assert_eq!(
        latest["mandatory"]["checkpoint"]["?nextStep"],
        "Verify evidence probe."
    );
    let historical = call("read", json!({"work": WORK, "revision": 2}));
    let historical = &historical["result"]["structuredContent"];
    assert_eq!(historical["head"]["revision"], 2);
    assert!(historical["mandatory"]["checkpoint"].is_null());
    let evidence = call(
        "read_evidence",
        json!({"work": WORK, "id": "probe", "revision": 2}),
    );
    let evidence = &evidence["result"]["structuredContent"]["evidence"];
    assert_eq!(evidence["?source"], "fixture:probe");
    for denied in [
        call(
            "read_evidence",
            json!({"work": WORK, "id": "probe", "revision": 1}),
        ),
        call(
            "read_evidence",
            json!({"work": WORK, "id": "probe", "revision": 999}),
        ),
    ] {
        assert_eq!(
            denied["result"]["structuredContent"]["error"]["code"],
            "not_found"
        );
    }
    let denied = call(
        "read_evidence",
        json!({"work": "other-work", "id": "probe"}),
    );
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "forbidden"
    );
    let denied = call("read", json!({"work": "other-work"}));
    assert_eq!(denied["result"]["isError"], true);
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "forbidden"
    );
    for denied in [
        call("read", json!({"work": WORK, "role": "operator"})),
        call("list_work", json!({"op": "commit"})),
        call("commit", json!({"work": WORK})),
    ] {
        assert!(
            denied.get("error").is_some() || denied["result"]["isError"] == true,
            "{denied}"
        );
    }

    // A preceding MCP exchange and a caller-supplied session header grant no permission.
    assert_eq!(
        post(
            &base,
            "/mcp",
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {"name": "read", "arguments": {"work": WORK}},
            }),
            &[
                "Mcp-Session-Id: guessed",
                "MCP-Protocol-Version: 2025-11-25"
            ]
        )
        .0,
        401
    );

    fs::write(
        directory.join("policy.json"),
        r#"{"principal":"reader","work":{}}"#,
    )
    .unwrap();
    let denied = call("read", json!({"work": WORK, "revision": 2}));
    assert_eq!(
        denied["result"]["structuredContent"]["error"]["code"],
        "forbidden"
    );
    let denied = call("list_work", json!({}));
    assert_eq!(denied["result"]["structuredContent"]["works"], json!([]));
    fs::write(directory.join("policy.json"), policy).unwrap();
    vec![list, latest.clone(), historical.clone(), evidence.clone()]
}

#[test]
fn read_protocol_neither_creates_nor_migrates_a_database() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("policy.json"),
        json!({
            "principal": "reader", "work": {WORK: ["read", "initialize", "update"]},
        })
        .to_string(),
    )
    .unwrap();
    fs::write(directory.path().join("token"), TOKEN).unwrap();
    let (_server, base) = start(directory.path(), false);
    let token = format!("Authorization: Bearer {TOKEN}");
    let database = directory.path().join("contextist.db");
    let list = || {
        post(
            &base,
            "/mcp",
            json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "list_work"}}),
            &[&token, "MCP-Protocol-Version: 2025-11-25"],
        )
        .1
    };

    assert_eq!(
        list()["result"]["structuredContent"]["error"]["code"],
        "internal"
    );
    assert!(!database.exists());

    // Create a valid SQLite file with schema version 0, without Contextist tables.
    let connection = rusqlite::Connection::open(&database).unwrap();
    connection
        .execute_batch("CREATE TABLE unrelated (id INTEGER);")
        .unwrap();
    let original = fs::read(&database).unwrap();
    assert_eq!(
        list()["result"]["structuredContent"]["error"]["code"],
        "invalid_change"
    );
    assert_eq!(fs::read(&database).unwrap(), original);
    assert_eq!(
        connection
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        0
    );

    let (_, denied) = contextist::agent_read_response(
        &contextist::SqliteReader(database.clone()),
        &directory.path().join("policy.json"),
        json!({"protocol": 1, "operation": {"op": "initialize", "work": WORK,
            "title": "Handoff", "command_id": "unexpected"}})
        .to_string()
        .as_bytes(),
    );
    assert_eq!(denied["error"]["code"], "forbidden");
    assert_eq!(fs::read(&database).unwrap(), original);
}
