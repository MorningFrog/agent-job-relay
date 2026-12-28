//! Long-lived Codex app-server stdio JSON-RPC client with notification streaming.
//!
//! Unlike the pinned one-shot goal controller, this client follows the current
//! installation and keeps a notification channel for event-driven discovery.
//! The child clears caller identity and retains the user’s configured tools for execution.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    sync::{mpsc, oneshot},
};

// Even metadata-only reads can include the first user message as a preview.
// Eight MiB accommodates one maximum-length UTF-8 prompt plus JSON escaping.
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

pub fn resolve_executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("CODEX_APP_RUNTIME_CLI_PATH") {
        return PathBuf::from(path).canonicalize().ok();
    }
    let name = if cfg!(windows) { "codex.exe" } else { "codex" };
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(name))
            .find(|path| path.is_file())
    })
}

enum Command {
    Rpc {
        method: String,
        params: Value,
        reply: oneshot::Sender<Result<Value>>,
    },
    Notify {
        method: String,
    },
}

#[derive(Clone)]
pub struct RpcHandle {
    commands: mpsc::Sender<Command>,
    pub codex_home: PathBuf,
}

impl RpcHandle {
    pub async fn rpc(&self, method: &str, params: Value, deadline: Duration) -> Result<Value> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Command::Rpc {
                method: method.into(),
                params,
                reply,
            })
            .await
            .context("Codex client actor stopped")?;
        tokio::time::timeout(deadline, response)
            .await
            .map_err(|_| anyhow::anyhow!("Codex RPC {method} deadline exceeded; outcome unknown"))?
            .context("Codex client actor dropped the request")?
    }
}

pub struct Client {
    commands: mpsc::Sender<Command>,
    pub notifications: mpsc::Receiver<Value>,
    pub codex_home: PathBuf,
    pub user_agent: String,
    task: tokio::task::JoinHandle<()>,
}

impl Client {
    pub async fn connect(executable: &std::path::Path) -> Result<Self> {
        Self::open(tokio::process::Command::new(executable)).await
    }
    pub(crate) async fn model_probe(
        executable: &std::path::Path,
        root: &std::path::Path,
    ) -> Result<Self> {
        let mut command = tokio::process::Command::new(executable);
        crate::ai::execution::environment(command.as_std_mut(), "codex");
        command.current_dir(root);
        Self::open(command).await
    }
    async fn open(mut command: tokio::process::Command) -> Result<Self> {
        command
            .args(["app-server", "--stdio"])
            .env_remove("CODEX_THREAD_ID")
            .env_remove("CODEX_SESSION_ID")
            .env_remove("CODEX_APP_TOOLS_PIPE_PATH")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        crate::platform::supervised_helper(command.as_std_mut());
        let mut child = command.spawn().context("cannot start Codex app-server")?;
        let input = child.stdin.take().context("Codex stdin missing")?;
        let output = BufReader::new(child.stdout.take().context("Codex stdout missing")?);
        let (commands, command_rx) = mpsc::channel(32);
        let (note_tx, notifications) = mpsc::channel(256);
        let task = tokio::spawn(async move {
            let _ = actor(input, output, command_rx, note_tx).await;
            if tokio::time::timeout(Duration::from_millis(500), child.wait())
                .await
                .is_err()
            {
                let _ = child.kill().await;
                let _ = child.wait().await;
            }
        });
        let mut client = Self {
            commands,
            notifications,
            codex_home: PathBuf::new(),
            user_agent: String::new(),
            task,
        };
        let initialization = client
            .rpc(
                "initialize",
                json!({"clientInfo":{"name":"agent-job-relay-session-manager","version":env!("CARGO_PKG_VERSION")},"capabilities":{"experimentalApi":true}}),
                Duration::from_secs(15),
            )
            .await?;
        client.codex_home = PathBuf::from(
            initialization["codexHome"]
                .as_str()
                .context("Codex did not identify its profile")?,
        );
        client.user_agent = initialization["userAgent"]
            .as_str()
            .unwrap_or("unknown")
            .chars()
            .take(256)
            .collect();
        client
            .commands
            .send(Command::Notify {
                method: "initialized".into(),
            })
            .await
            .context("Codex client actor stopped")?;
        Ok(client)
    }

    /// A deadline expiry means the outcome is unknown; callers must reconcile
    /// from events/history instead of resubmitting.
    pub async fn rpc(&self, method: &str, params: Value, deadline: Duration) -> Result<Value> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(Command::Rpc {
                method: method.into(),
                params,
                reply,
            })
            .await
            .context("Codex client actor stopped")?;
        tokio::time::timeout(deadline, response)
            .await
            .map_err(|_| anyhow::anyhow!("Codex RPC {method} deadline exceeded; outcome unknown"))?
            .context("Codex client actor dropped the request")?
    }

    pub fn handle(&self) -> RpcHandle {
        RpcHandle {
            commands: self.commands.clone(),
            codex_home: self.codex_home.clone(),
        }
    }

    pub async fn close(self) {
        drop(self.commands);
        let _ = tokio::time::timeout(Duration::from_secs(2), self.task).await;
    }

    /// In-process peer for behavioral tests: the other duplex end plays the
    /// app-server, so scheduling and verification run against a simulated
    /// protocol without spawning Codex or touching a real account.
    #[cfg(test)]
    pub async fn simulated(stream: tokio::io::DuplexStream, codex_home: PathBuf) -> Self {
        let (read, write) = tokio::io::split(stream);
        let (commands, command_rx) = mpsc::channel(32);
        let (note_tx, notifications) = mpsc::channel(256);
        let task = tokio::spawn(async move {
            let _ = actor(write, BufReader::new(read), command_rx, note_tx).await;
        });
        Self {
            commands,
            notifications,
            codex_home,
            user_agent: "simulated-app-server".into(),
            task,
        }
    }
}

async fn actor<W, R>(
    mut input: W,
    mut output: BufReader<R>,
    mut commands: mpsc::Receiver<Command>,
    notes: mpsc::Sender<Value>,
) where
    W: AsyncWrite + Unpin,
    R: AsyncRead + Unpin,
{
    let mut pending: HashMap<u32, (oneshot::Sender<Result<Value>>, tokio::time::Instant)> =
        HashMap::new();
    // The read future may be cancelled by an outgoing command. Keep partial
    // bytes and oversize-drain state outside select! so frames stay aligned.
    let mut line = Vec::new();
    let mut discarding = false;
    let mut next_id = 0u32;
    let outcome = loop {
        tokio::select! {
            command = commands.recv() => match command {
                None => break Ok(()),
                Some(Command::Notify { method }) => {
                    let frame = json!({"method": method});
                    if let Err(e) = write_frame(&mut input, &frame).await { break Err(e); }
                }
                Some(Command::Rpc { method, params, reply }) => {
                    next_id += 1;
                    let frame = json!({"id": next_id, "method": method, "params": params});
                    match write_frame(&mut input, &frame).await {
                        Ok(()) => { pending.insert(next_id, (reply, tokio::time::Instant::now())); }
                        Err(e) => { let _ = reply.send(Err(anyhow::anyhow!("Codex write failed; outcome unknown: {e}"))); break Err(e); }
                    }
                }
            },
            frame = read_line(&mut output, &mut line, &mut discarding) => match frame {
                Err(e) => break Err(e),
                Ok(None) => continue,
                Ok(Some(value)) => {
                    if value["method"].is_string() && value.get("id").is_some() {
                        // This unattended client cannot grant a human approval.
                        let reply = json!({"id":value["id"],"error":{"code":-32601,"message":"interactive request unavailable in Relay"}});
                        if let Err(error) = write_frame(&mut input, &reply).await { break Err(error); }
                    } else if let Some(id) = value["id"].as_u64() {
                        if let Some((reply, _)) = pending.remove(&(id as u32)) {
                            let result = if let Some(error) = value.get("error") {
                                Err(anyhow::anyhow!(
                                    "Codex RPC rejected: {}",
                                    error["message"].as_str().unwrap_or("unknown error").chars().take(256).collect::<String>()
                                ))
                            } else {
                                value.get("result").cloned().context("Codex response has no result")
                            };
                            let _ = reply.send(result);
                        }
                    } else if value["method"].is_string() {
                        // A full notification queue drops events; the periodic
                        // incremental scan repairs any missed state.
                        let _ = notes.try_send(value);
                    }
                }
            },
        }
        let stale: Vec<u32> = pending
            .iter()
            .filter(|(_, (_, at))| at.elapsed() > Duration::from_secs(120))
            .map(|(id, _)| *id)
            .collect();
        for id in stale {
            if let Some((reply, _)) = pending.remove(&id) {
                let _ = reply.send(Err(anyhow::anyhow!(
                    "Codex RPC response never arrived; outcome unknown"
                )));
            }
        }
    };
    for (_, (reply, _)) in pending.drain() {
        let _ = reply.send(Err(anyhow::anyhow!(
            "Codex app-server disconnected; outcome unknown: {}",
            outcome
                .as_ref()
                .err()
                .map(|e| format!("{e:#}"))
                .unwrap_or_else(|| "closed".into())
        )));
    }
    let _ = input.shutdown().await;
}

async fn write_frame<W: AsyncWrite + Unpin>(input: &mut W, frame: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(frame)?;
    bytes.push(b'\n');
    input.write_all(&bytes).await?;
    input.flush().await?;
    Ok(())
}

/// Discard an oversized unsolicited frame without tearing down the child that
/// owns executing threads. An oversized RPC response times out as uncertain.
async fn read_line<R: AsyncRead + Unpin>(
    output: &mut BufReader<R>,
    line: &mut Vec<u8>,
    discarding: &mut bool,
) -> Result<Option<Value>> {
    loop {
        let chunk = output.fill_buf().await?;
        ensure!(!chunk.is_empty(), "Codex app-server stdout closed");
        let newline = memchr::memchr(b'\n', chunk);
        let consumed = newline.map_or(chunk.len(), |index| index + 1);
        *discarding |= line.len() + consumed > MAX_FRAME_BYTES;
        if !*discarding {
            line.extend_from_slice(&chunk[..consumed]);
        }
        output.consume(consumed);
        if newline.is_some() {
            let result = if *discarding {
                None
            } else {
                Some(serde_json::from_slice(line)?)
            };
            line.clear();
            *discarding = false;
            return Ok(result);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn client_is_send() {
        fn check<T: Send>() {}
        check::<super::Client>();
    }
}
