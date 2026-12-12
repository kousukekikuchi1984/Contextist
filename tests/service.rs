#![cfg(feature = "service")]

use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStderr, ChildStdout, Command, Stdio},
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

struct Server(Child, BufReader<ChildStderr>, ChildStdout);

impl Server {
    fn stop_and_check_secrets(mut self, secrets: &[&str]) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
        let mut output = String::new();
        self.1.read_to_string(&mut output).unwrap();
        self.2.read_to_string(&mut output).unwrap();
        assert!(
            secrets.iter().all(|secret| !output.contains(secret)),
            "server exposed a credential"
        );
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(directory: &Path, graph: bool) -> (Server, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_contextist-service"));
    command
        .args([if graph { "--rdf" } else { "--db" }])
        .arg(directory.join(if graph {
            "contextist.nq"
        } else {
            "contextist.db"
        }))
        .arg("--policy")
        .arg(directory.join("policy.json"))
        .arg("--token-file")
        .arg(directory.join("token"));
    start_server(command)
}

fn start_server(mut command: Command) -> (Server, String) {
    let mut child = command
        .args(["--bind", "127.0.0.1:0"])
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stderr = BufReader::new(child.stderr.take().unwrap());
    let stdout = child.stdout.take().unwrap();
    let mut server = Server(child, stderr, stdout);
    let mut line = String::new();
    server.1.read_line(&mut line).unwrap();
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
    let mut header_file = tempfile::NamedTempFile::new().unwrap();
    for header in headers {
        writeln!(header_file, "{header}").unwrap();
    }
    if !headers.is_empty() {
        command
            .arg("--header")
            .arg(format!("@{}", header_file.path().display()));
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
    for secret in headers
        .iter()
        .filter_map(|header| header.strip_prefix("Authorization: Bearer "))
    {
        assert!(!body.contains(secret), "HTTP response exposed a credential");
    }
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

struct PrivateRun {
    _directory: tempfile::TempDir,
    auth: PathBuf,
    work: PathBuf,
}

impl PrivateRun {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let auth_dir = directory.path().join("auth");
        let work = directory.path().join("work.db");
        Store::open(&work).unwrap();
        let run = Self {
            _directory: directory,
            auth: auth_dir.join("auth.db"),
            work,
        };
        admin(
            Command::new(env!("CARGO_BIN_EXE_contextist-service"))
                .args(["auth", "init"])
                .arg(auth_dir),
        );
        run
    }

    fn admin(&self, subcommand: &str, args: &[&str]) -> String {
        admin(
            Command::new(env!("CARGO_BIN_EXE_contextist-service"))
                .args(["auth", subcommand])
                .arg(&self.auth)
                .args(args),
        )
    }

    fn principal(&self, id: &str, permissions: &[&str]) -> String {
        self.admin("create-principal", &[id]);
        let mut grant = vec![id, WORK];
        grant.extend(permissions);
        self.admin("grant", &grant);
        self.admin("issue", &[id])
    }

    fn credential_id(&self, principal: &str) -> i64 {
        let metadata: Value = serde_json::from_str(&self.admin("tokens", &[principal])).unwrap();
        let latest = metadata["tokens"].as_array().unwrap().last().unwrap();
        assert_eq!(
            latest.as_object().unwrap().len(),
            4,
            "unexpected credential metadata"
        );
        latest["id"].as_i64().unwrap()
    }

    fn server(&self) -> (Server, String) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_contextist-service"));
        command
            .arg("--auth-db")
            .arg(&self.auth)
            .arg("--db")
            .arg(&self.work)
            .arg("--write");
        start_server(command)
    }
}

fn admin(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(output.status.success(), "auth administration failed");
    assert!(
        output.stderr.is_empty(),
        "unexpected auth administration diagnostics"
    );
    String::from_utf8(output.stdout).unwrap().trim().into()
}

struct Client<'a> {
    base: &'a str,
    token: &'a str,
}

impl Client<'_> {
    fn post(&self, mut request: Value) -> (u16, Value) {
        request["jsonrpc"] = json!("2.0");
        post(
            self.base,
            "/mcp",
            request,
            &[
                &format!("Authorization: Bearer {}", self.token),
                "MCP-Protocol-Version: 2025-11-25",
            ],
        )
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let (status, reply) = self.post(json!({"id":1, "method":method, "params":params}));
        assert_eq!(status, 200);
        reply
    }

    fn initialize(&self) {
        let reply = self.rpc(
            "initialize",
            json!({
                "protocolVersion":"2025-11-25", "capabilities":{},
                "clientInfo":{"name":"private-continuity-test","version":"1"},
            }),
        );
        assert_eq!(reply["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(
            self.post(json!({"method":"notifications/initialized"})).0,
            202
        );
    }

    fn call(&self, name: &str, arguments: Value) -> Value {
        self.rpc("tools/call", json!({"name":name,"arguments":arguments}))
    }

    fn ok(&self, name: &str, arguments: Value) -> Value {
        let reply = self.call(name, arguments);
        let result = &reply["result"];
        assert!(
            result.is_object() && result["isError"] != true,
            "{name}: {reply}"
        );
        result["structuredContent"].clone()
    }
}

fn denied(reply: Value, expected: &str) -> Value {
    assert_eq!(reply["result"]["isError"], true);
    let error = reply["result"]["structuredContent"]["error"].clone();
    assert_eq!(error["code"], expected, "{error}");
    error
}

fn mutation(expected: &Value, command_id: &str, fields: Value) -> Value {
    let mut args = json!({"work":WORK,"expected":expected,"command_id":command_id});
    args.as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    args
}

#[test]
fn private_mcp_handoff_persists_authority_history_and_receipts_after_restart() {
    let run = PrivateRun::new();
    let a_token = run.principal("agent-a", &["read", "initialize", "plan", "update"]);
    let b_token = run.principal("agent-b", &["read", "update"]);
    assert!(
        a_token != b_token,
        "principals received identical credentials"
    );
    let a_id = run.credential_id("agent-a").to_string();

    let (server, base) = run.server();
    let a_head = {
        let agent_a = Client {
            base: &base,
            token: &a_token,
        };
        agent_a.initialize();
        let tools = agent_a.rpc("tools/list", json!({}));
        let write = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == "save_checkpoint")
            .unwrap();
        assert_eq!(write["annotations"]["readOnlyHint"], false);
        assert_eq!(
            write["inputSchema"]["properties"]["expected"]["required"],
            json!(["revision", "generation"])
        );
        let initial =
            json!({"work":WORK,"title":"Check the invoice calculation", "command_id":"init"});
        let created = agent_a.ok("create_work", initial.clone());
        assert_eq!(created["status"], "committed");
        assert_eq!(created["id"], WORK);
        assert_eq!(agent_a.ok("create_work", initial)["status"], "replayed");
        let mut head = created["head"].clone();
        for (tool, id, fields) in [
            (
                "register_objective",
                "invoice-correctness",
                json!({"id":"invoice-correctness","text":"Check the invoice total."}),
            ),
            (
                "register_constraint",
                "use-saved-input",
                json!({"id":"use-saved-input","text":"Use the saved fee schedule."}),
            ),
            (
                "register_evidence",
                "fee-schedule",
                json!({"id":"fee-schedule","source":"fixture:fee-schedule"}),
            ),
            (
                "record_observation",
                "prepared-input",
                json!({"id":"prepared-input","text":"The fee schedule is available.","category":"progress","evidence":"fee-schedule"}),
            ),
            (
                "register_question",
                "question",
                json!({"id":"question","text":"Was the total independently checked?"}),
            ),
        ] {
            head = agent_a.ok(tool, mutation(&head, id, fields))["head"].clone();
        }
        let decision = Store::open(&run.work)
            .unwrap()
            .commit_as(
                WORK,
                "steward",
                &Request {
                    expected: serde_json::from_value(head).unwrap(),
                    command_id: "trusted-decision".into(),
                    actor: "steward".into(),
                    change: Change::ConfirmDecision {
                        id: "check-total".into(),
                        text: "Recalculate before approval.".into(),
                        objective: "invoice-correctness".into(),
                        evidence: "fee-schedule".into(),
                    },
                },
            )
            .unwrap();
        agent_a.ok("save_checkpoint", mutation(&json!(decision), "handoff", json!({
            "id":"checkpoint","next_step":"Read fee-schedule and recalculate the invoice total.",
        })))["head"].clone()
    };
    server.stop_and_check_secrets(&[&a_token, &b_token]);

    let (server, base) = run.server();
    let agent_b = Client {
        base: &base,
        token: &b_token,
    };
    agent_b.initialize();
    assert_eq!(agent_b.ok("list_work", json!({}))["works"][0]["work"], WORK);
    let saved = agent_b.ok("read", json!({"work":WORK,"supplemental_limit":0}));
    assert_eq!(saved["head"], a_head);
    let mandatory = &saved["mandatory"];
    assert_eq!(
        mandatory["objectives"][0]["?objective"],
        "invoice-correctness"
    );
    assert_eq!(
        mandatory["constraints"][0]["?constraint"],
        "use-saved-input"
    );
    assert_eq!(mandatory["decisions"][0]["?decision"], "check-total");
    assert_eq!(mandatory["evidence"][0]["?evidence"], "fee-schedule");
    assert_eq!(mandatory["questions"][0]["?question"], "question");
    assert_eq!(
        mandatory["checkpoint"]["?nextStep"],
        "Read fee-schedule and recalculate the invoice total."
    );
    let evidence = agent_b.ok("read_evidence", json!({"work":WORK,"id":"fee-schedule"}));
    assert_eq!(evidence["evidence"]["?source"], "fixture:fee-schedule");
    let observed = mutation(
        &a_head,
        "verified-total",
        json!({
            "id":"verified-total","text":"The recalculated total matches.","category":"progress","evidence":"fee-schedule",
        }),
    );
    let b_head = agent_b.ok("record_observation", observed.clone())["head"].clone();
    let resolved = agent_b.ok(
        "resolve_question",
        mutation(&b_head, "resolve", json!({"id":"question"})),
    );
    let advanced = agent_b.ok(
        "save_checkpoint",
        mutation(
            &resolved["head"],
            "finish",
            json!({
                "id":"checkpoint","next_step":"Provide the checked total to the operator.",
            }),
        ),
    );
    let replay = agent_b.ok("record_observation", observed.clone());
    assert_eq!(replay["status"], "replayed");
    assert_eq!(replay["head"], b_head);
    let mut changed = observed;
    changed["text"] = json!("Different content");
    denied(
        agent_b.call("record_observation", changed),
        "command_conflict",
    );
    let stale_request = mutation(
        &a_head,
        "stale",
        json!({"id":"checkpoint","next_step":"Old action"}),
    );
    let stale_a = Client {
        base: &base,
        token: &a_token,
    };
    assert_eq!(
        denied(stale_a.call("save_checkpoint", stale_request), "stale")["current"],
        advanced["head"]
    );

    let sqlite = rusqlite::Connection::open(&run.work).unwrap();
    let mut provenance = Vec::new();
    for (command, actor) in [("prepared-input", "agent-a"), ("verified-total", "agent-b")] {
        let (request, revision): (String, i64) = sqlite
            .query_row(
                "SELECT request, revision FROM receipts WHERE work = ?1 AND command_id = ?2",
                [WORK, command],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Request>(&request).unwrap().actor,
            actor
        );
        let graph =
            contextist::export_provenance(&run.work, WORK, revision, "private-test").unwrap();
        provenance.push((revision, graph));
    }
    assert_ne!(
        associated_actor(&provenance[0].1),
        associated_actor(&provenance[1].1)
    );
    drop(sqlite);
    let original = fs::read(&run.work).unwrap();
    run.admin("revoke", &[&a_id]);
    assert_eq!(stale_a.post(json!({"id":5,"method":"tools/list"})).0, 401);
    let b_id = run.credential_id("agent-b").to_string();
    let replacement = run.admin("rotate", &[&b_id]);
    assert!(
        replacement != b_token,
        "rotation returned the old credential"
    );
    assert_eq!(agent_b.post(json!({"id":6,"method":"tools/list"})).0, 401);
    let rotated = Client {
        base: &base,
        token: &replacement,
    };
    assert_eq!(
        rotated.ok("read", json!({"work":WORK}))["head"],
        advanced["head"]
    );
    assert_eq!(
        rotated.ok(
            "read",
            json!({"work":WORK,"revision":a_head["revision"],"supplemental_limit":0})
        ),
        saved,
    );
    assert_eq!(fs::read(&run.work).unwrap(), original);
    for (revision, graph) in provenance {
        assert_eq!(
            contextist::export_provenance(&run.work, WORK, revision, "private-test").unwrap(),
            graph
        );
    }
    let continued = rotated.ok("record_observation", mutation(&advanced["head"], "continued", json!({
        "id":"continued","text":"The replacement credential can continue.","category":"progress",
    })));
    assert_eq!(continued["status"], "committed");
    server.stop_and_check_secrets(&[&a_token, &b_token, &replacement]);
}

fn associated_actor(graph: &Value) -> &str {
    graph["@graph"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|node| node["prov:wasAssociatedWith"]["@id"].as_str())
        .unwrap()
}

#[test]
fn private_mcp_rejects_unauthorized_or_partial_writes_at_the_transport_boundary() {
    let run = PrivateRun::new();
    let writer_token = run.principal("writer", &["read", "initialize", "update"]);
    let reader_token = run.principal("reader", &["read"]);
    let expired = run.admin("issue", &["reader", "--ttl-seconds", "3600"]);
    let expired_id = run.credential_id("reader");
    let auth = rusqlite::Connection::open(&run.auth).unwrap();
    let expiry: (i64, i64) = auth
        .query_row(
            "SELECT issued_at, expires_at FROM credentials WHERE id = ?1",
            [expired_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(expiry.1 - expiry.0, 3600);
    auth.execute(
        "UPDATE credentials SET expires_at = 1 WHERE id = ?1",
        [expired_id],
    )
    .unwrap();
    drop(auth);
    for secret in [&writer_token, &reader_token, &expired] {
        assert!(
            !fs::read(&run.auth)
                .unwrap()
                .windows(secret.len())
                .any(|window| window == secret.as_bytes())
        );
    }

    let mut store = Store::open(&run.work).unwrap();
    let foreign = store
        .commit_as(
            "foreign-work",
            "steward",
            &Request {
                expected: Head {
                    revision: 0,
                    generation: 0,
                },
                command_id: "foreign-initialize".into(),
                actor: "steward".into(),
                change: Change::InitializeWork {
                    title: "Foreign".into(),
                },
            },
        )
        .unwrap();
    store
        .commit_as(
            "foreign-work",
            "steward",
            &Request {
                expected: foreign,
                command_id: "foreign-evidence".into(),
                actor: "steward".into(),
                change: Change::RegisterEvidence {
                    id: "foreign-only".into(),
                    source: "fixture:foreign".into(),
                },
            },
        )
        .unwrap();
    drop(store);

    let (server, base) = run.server();
    let writer = Client {
        base: &base,
        token: &writer_token,
    };
    let reader = Client {
        base: &base,
        token: &reader_token,
    };
    let (missing, _) = post(
        &base,
        "/mcp",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
        &[],
    );
    assert_eq!(missing, 401);
    for invalid in ["wrong", &expired] {
        assert_eq!(
            Client {
                base: &base,
                token: invalid
            }
            .post(json!({"id":1,"method":"tools/list"}))
            .0,
            401
        );
    }
    let head = writer.ok(
        "create_work",
        json!({"work":WORK,"title":"Trial","command_id":"create"}),
    )["head"]
        .clone();
    assert_eq!(
        reader.ok("list_work", json!({}))["works"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    denied(
        writer.call("read", json!({"work":"foreign-work"})),
        "forbidden",
    );
    let checkpoint = mutation(
        &head,
        "rollback-checkpoint",
        json!({"id":"checkpoint","next_step":"Continue safely."}),
    );
    denied(
        reader.call("save_checkpoint", checkpoint.clone()),
        "forbidden",
    );
    let mut outside = checkpoint.clone();
    outside["work"] = json!("foreign-work");
    denied(writer.call("save_checkpoint", outside), "forbidden");
    let mut impersonate = checkpoint.clone();
    impersonate["actor"] = json!("reader");
    assert_eq!(
        writer.call("save_checkpoint", impersonate)["error"]["code"],
        -32602
    );
    let mut malformed = checkpoint.clone();
    malformed["expected"]["revision"] = json!("1");
    assert_eq!(
        writer.call("save_checkpoint", malformed)["error"]["code"],
        -32602
    );
    for unexpected in ["issue", "grant", "confirm_decision", "activate", "commit"] {
        assert_eq!(
            writer.call(unexpected, json!({"work":WORK}))["error"]["code"],
            -32602
        );
    }
    for id in ["foreign-only", "missing"] {
        denied(
            writer.call(
                "record_observation",
                mutation(
                    &head,
                    "bad-evidence",
                    json!({
                        "id":"attempt","text":"Probe","category":"progress","evidence":id,
                    }),
                ),
            ),
            "invalid_change",
        );
    }
    let mut secret = checkpoint.clone();
    secret["next_step"] = json!(format!("Copied secret: {writer_token}"));
    assert_eq!(
        writer
            .post(json!({
                "id": 1, "method": "tools/call",
                "params": {"name": "save_checkpoint", "arguments": secret},
            }))
            .0,
        400
    );
    assert_eq!(
        writer
            .post(json!({"id":writer_token,"method":"tools/list"}))
            .0,
        400
    );
    let mut wrong_generation = checkpoint.clone();
    wrong_generation["expected"]["generation"] = json!(2);
    denied(writer.call("save_checkpoint", wrong_generation), "stale");

    let sqlite = rusqlite::Connection::open(&run.work).unwrap();
    sqlite.execute_batch("CREATE TRIGGER deny_receipt BEFORE INSERT ON receipts
        WHEN NEW.command_id = 'rollback-checkpoint' BEGIN SELECT RAISE(ABORT,'injected failure'); END;").unwrap();
    denied(
        writer.call("save_checkpoint", checkpoint.clone()),
        "internal",
    );
    let unchanged = reader.ok("read", json!({"work":WORK}));
    assert_eq!(unchanged["head"], head);
    assert!(unchanged["mandatory"]["checkpoint"].is_null());
    denied(
        reader.call("read", json!({"work":WORK,"revision":2})),
        "not_found",
    );
    sqlite.execute_batch("DROP TRIGGER deny_receipt;").unwrap();
    assert_eq!(
        writer.ok("save_checkpoint", checkpoint)["status"],
        "committed"
    );
    run.admin("remove-grant", &["reader", WORK]);
    denied(reader.call("read", json!({"work":WORK})), "forbidden");
    assert_eq!(reader.ok("list_work", json!({}))["works"], json!([]));
    assert!(
        !fs::read(&run.work)
            .unwrap()
            .windows(writer_token.len())
            .any(|window| window == writer_token.as_bytes())
    );
    server.stop_and_check_secrets(&[&writer_token, &reader_token, &expired]);
}
