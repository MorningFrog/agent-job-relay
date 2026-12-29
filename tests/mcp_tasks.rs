#![cfg(target_os = "linux")]
mod common;
use common::runtime::Rig;
use serde_json::{Value, json};
use std::{process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdout, Command};

struct Client {
    child: Child,
    lines: Lines<BufReader<ChildStdout>>,
    id: u64,
}

impl Client {
    async fn open(rig: &Rig) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_agent-job-relay"))
            .arg("--state-dir")
            .arg(&rig.config.root)
            .args(["mcp", "--shared-host"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut client = Self {
            child,
            lines,
            id: 0,
        };
        let discovery = client.rpc("server/discover", json!({}), false).await;
        assert!(
            discovery["result"]["capabilities"]["extensions"]["io.modelcontextprotocol/tasks"]
                .is_object(),
            "{discovery}"
        );
        client
    }

    async fn rpc(&mut self, method: &str, mut params: Value, tasks: bool) -> Value {
        self.id += 1;
        params["_meta"] = json!({
            "io.modelcontextprotocol/protocolVersion":"2026-07-28",
            "io.modelcontextprotocol/clientInfo":{"name":"task-fixture","version":"1"},
            "io.modelcontextprotocol/clientCapabilities":if tasks {json!({"extensions":{"io.modelcontextprotocol/tasks":{}}})} else {json!({})},
        });
        let request = json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params});
        self.child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(format!("{request}\n").as_bytes())
            .await
            .unwrap();
        let response = tokio::time::timeout(Duration::from_secs(5), self.lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let reply: Value = serde_json::from_str(&response).unwrap();
        assert_eq!(reply["id"], self.id, "{reply}");
        reply
    }
}

#[tokio::test]
async fn negotiated_observers_pin_the_run_and_cancel_independently_of_execution() {
    let rig = Rig::new().await;
    let mut client = Client::open(&rig).await;
    let mut spec = rig.spec(
        r#"echo once >> launches
echo 'AJR_PROGRESS {"v":1,"source":"build","seq":1,"step":3,"total":5,"stage":"untrusted secret"}'
while [ ! -f done ]; do sleep 0.05; done
exit 7"#,
    );
    spec.timeout_seconds = Some(30);
    let started = client
        .rpc(
            "tools/call",
            json!({"name":"job_start","arguments":{"spec":spec}}),
            true,
        )
        .await;
    assert_eq!(started["result"]["resultType"], "complete", "{started}");
    let receipt: Value =
        serde_json::from_str(started["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let job = receipt["job"]["job_id"].as_str().unwrap();
    let run = &receipt["job"]["run_id"];
    let follow = json!({"name":"job_wait","arguments":{"job_id":job,"follow_run_id":run}});
    let unsupported = client.rpc("tools/call", follow.clone(), false).await;
    assert_eq!(unsupported["result"]["isError"], true, "{unsupported}");
    let mut wrong = follow.clone();
    wrong["arguments"]["follow_run_id"] = json!(agent_job_relay::core::id());
    assert_eq!(
        client.rpc("tools/call", wrong, true).await["result"]["isError"],
        true
    );
    let once = client
        .rpc(
            "tools/call",
            json!({"name":"job_wait","arguments":{"job_id":job,"seconds":1}}),
            true,
        )
        .await;
    assert_eq!(once["result"]["resultType"], "complete");
    let first = client.rpc("tools/call", follow.clone(), true).await;
    assert_eq!(first["result"]["resultType"], "task", "{first}");
    let handle = json!({"taskId":first["result"]["taskId"]});
    assert!(client.rpc("tasks/get", handle.clone(), false).await["error"].is_object());
    let mut other = Client::open(&rig).await;
    assert!(other.rpc("tasks/get", handle.clone(), true).await["error"].is_object());
    let second = other.rpc("tools/call", follow.clone(), true).await;
    assert_eq!(second["result"]["status"], "working");
    drop(other);
    tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            let current = client.rpc("tasks/get", handle.clone(), true).await;
            assert_eq!(current["result"]["status"], "working", "{current}");
            assert!(!current.to_string().contains("untrusted secret"));
            if current["result"]["statusMessage"]
                .as_str()
                .unwrap()
                .contains("step 3 of 5")
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert!(client.rpc("tasks/cancel", handle.clone(), true).await["error"].is_null());
    assert_eq!(
        client.rpc("tasks/get", handle, true).await["result"]["status"],
        "cancelled"
    );
    assert_eq!(
        rig.state(job, &["running"]).await["cancel_requested"],
        false
    );
    let watching = client.rpc("tools/call", follow.clone(), true).await;
    let handle = json!({"taskId":watching["result"]["taskId"]});
    std::fs::write(rig.dir.path().join("done"), b"").unwrap();
    rig.state(job, &["failed"]).await;
    let result = client.rpc("tasks/get", handle.clone(), true).await;
    assert_eq!(result["result"]["status"], "completed", "{result}");
    let outcome: Value = serde_json::from_str(
        result["result"]["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(outcome["job"]["run_id"], *run);
    assert_eq!(outcome["job"]["status"], "failed");
    assert_eq!(outcome["job"]["exit_code"], 7);
    client.rpc("tasks/cancel", handle.clone(), true).await;
    assert_eq!(
        client.rpc("tasks/get", handle, true).await["result"],
        result["result"]
    );
    assert_eq!(
        client.rpc("tools/call", follow, true).await["result"],
        result["result"]["result"]
    );
    assert_eq!(
        std::fs::read_to_string(rig.dir.path().join("launches")).unwrap(),
        "once\n"
    );
}

#[tokio::test]
async fn doc_and_skill_tools_only_query_existing_data() {
    let rig = Rig::new().await;
    let mut client = Client::open(&rig).await;
    let catalog = client.rpc("tools/list", json!({}), false).await;
    let mut names = catalog["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|t| t["name"].as_str()?.strip_prefix("insights_"))
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(names, ["digests", "policies", "proposals"]);
    for (key, query) in [
        ("digests", json!({"limit":10})),
        ("policies", json!({"enabled_only":true})),
        ("proposals", json!({"status":"pending"})),
    ] {
        let name = format!("insights_{key}");
        let mutation = client
            .rpc(
                "tools/call",
                json!({"name":name,"arguments":{"op":"scan"}}),
                false,
            )
            .await;
        assert_eq!(mutation["result"]["isError"], true, "{mutation}");
        let reply = client
            .rpc("tools/call", json!({"name":name,"arguments":query}), false)
            .await;
        let data: Value =
            serde_json::from_str(reply["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data["count"], 0, "{reply}");
        assert_eq!(data[key], json!([]));
    }
    drop(client.child.stdin.take());
    tokio::time::timeout(Duration::from_secs(5), client.child.wait())
        .await
        .unwrap()
        .unwrap();
}
