//! User-authored first turns scheduled from the authenticated Web UI. A waiting
//! row owns its image bytes. Once claimed, an interrupted send is never replayed:
//! a host mutation can succeed even when its response is lost.
use super::client::Client;
use crate::{core::now, storage::Store};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};

const MAX_IMAGE_BYTES: usize = 6 * 1024 * 1024;
pub(crate) const MAX_BODY: usize = MAX_IMAGE_BYTES * 4 / 3 + 128 * 1024;
const RPC_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    pub id: String,
    pub account_id: String,
    pub cwd: String,
    pub goal: bool,
    pub prompt: String,
    #[serde(default)]
    pub images: Vec<String>,
}

impl Draft {
    fn validate(&self) -> Result<()> {
        uuid::Uuid::parse_str(&self.id).context("invalid message ID")?;
        ensure!(
            !self.account_id.is_empty() && self.account_id.len() <= 256,
            "invalid account"
        );
        ensure!(
            self.cwd.len() <= 4096
                && Path::new(&self.cwd).is_absolute()
                && Path::new(&self.cwd).is_dir(),
            "choose an existing absolute workspace directory"
        );
        ensure!(
            !self.prompt.trim().is_empty() && self.prompt.len() <= 16_384,
            "prompt must contain text and fit in 16 KiB"
        );
        ensure!(self.images.len() <= 4, "attach up to four images");
        let mut total = 0;
        for image in &self.images {
            let (format, encoded) = image.split_once(',').context("expected an inline image")?;
            ensure!(
                encoded.len() <= MAX_IMAGE_BYTES * 4 / 3,
                "image exceeds 6 MiB"
            );
            let bytes = STANDARD.decode(encoded).context("invalid base64 image")?;
            let valid = match format {
                "data:image/png;base64" => bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "data:image/jpeg;base64" => bytes.starts_with(&[0xff, 0xd8, 0xff]),
                "data:image/webp;base64" => {
                    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
                }
                _ => false,
            };
            ensure!(
                valid,
                "attach a PNG, JPEG or WebP file matching its declared format"
            );
            total += bytes.len();
            ensure!(total <= MAX_IMAGE_BYTES, "combined images exceed 6 MiB");
        }
        Ok(())
    }
}

/// Compare the immutable draft even for a repeat request whose response was
/// lost. Cap waiting payloads transactionally across concurrent Web clients.
pub(crate) fn enqueue(db: &mut Connection, mut draft: Draft) -> Result<Value> {
    draft.validate()?;
    let hash = crate::archive::hash(&serde_json::to_vec(&draft)?);
    // Resolve relative components and symlinks at admission, before a delayed
    // submission could resolve the user's path to another workspace.
    draft.cwd = crate::platform::normalized_path(Path::new(&draft.cwd).canonicalize()?)
        .into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("workspace path is not UTF-8"))?;
    let payload = serde_json::to_string(&draft)?;
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some((existing, status)) = tx
        .query_row(
            "SELECT fingerprint,status FROM codex_messages WHERE id=?",
            [&draft.id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        ensure!(
            existing == hash,
            "message ID already belongs to another draft"
        );
        return Ok(json!({"id":draft.id,"status":status}));
    }
    let account: Option<String> = tx
        .query_row("SELECT account_id FROM codex_quota WHERE id=1", [], |r| {
            r.get(0)
        })
        .optional()?
        .flatten();
    ensure!(
        account.as_deref() == Some(&draft.account_id),
        "quota account changed; refresh before submitting"
    );
    let pending: u32 = tx.query_row(
        "SELECT count(*) FROM codex_messages WHERE status IN ('waiting','sending')",
        [],
        |r| r.get(0),
    )?;
    ensure!(pending < 32, "deferred message queue is full");
    let title: String = draft.prompt.trim().chars().take(100).collect();
    tx.execute(
        "INSERT INTO codex_messages
         (id,fingerprint,account_id,cwd,goal,title,image_count,payload,status,created_at,updated_at)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'waiting',?9,?9)",
        params![
            draft.id,
            hash,
            draft.account_id,
            draft.cwd,
            draft.goal,
            title,
            draft.images.len() as i64,
            payload,
            now()
        ],
    )?;
    tx.commit()?;
    Ok(json!({"id":draft.id,"status":"waiting"}))
}

pub(crate) fn cancel(db: &Connection, id: &str) -> Result<()> {
    let changed = db.execute(
        "UPDATE codex_messages SET status='cancelled',payload=NULL,updated_at=?
         WHERE id=? AND status='waiting'",
        params![now(), id],
    )?;
    ensure!(changed == 1, "message is no longer waiting");
    Ok(())
}

/// SSE carries small summaries only. Prompt bodies and attachments never enter
/// the session sampler, ordinary diagnostic responses or retry logs.
pub(crate) fn list(db: &Connection) -> Result<Vec<Value>> {
    let mut query = db.prepare("SELECT id,cwd,goal,title,image_count,status,thread_id,turn_id,detail,created_at FROM codex_messages
        ORDER BY status IN ('sending','waiting') DESC, created_at DESC, rowid DESC LIMIT 64")?;
    let summaries = query.query_map([], |row| {
        Ok(json!({
            "id": row.get::<_, String>(0)?,
            "cwd": row.get::<_, String>(1)?,
            "goal": row.get::<_, bool>(2)?,
            "title": row.get::<_, String>(3)?,
            "image_count": row.get::<_, u32>(4)?,
            "status": row.get::<_, String>(5)?,
            "thread_id": row.get::<_, Option<String>>(6)?,
            "turn_id": row.get::<_, Option<String>>(7)?,
            "detail": row.get::<_, String>(8)?,
            "created_at": row.get::<_, i64>(9)?,
        }))
    })?;
    Ok(summaries.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn recover(db: &Connection) -> Result<()> {
    db.execute("UPDATE codex_messages SET status='attention',payload=NULL,detail='Connection interrupted during submission; inspect the recorded chat',updated_at=? WHERE status='sending'", [now()])?;
    Ok(())
}

pub(super) fn waiting(db: &Connection, account: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM codex_messages WHERE status='waiting' AND account_id=?)",
        [account],
        |r| r.get(0),
    )?)
}

fn claim(db: &mut Connection, account: &str) -> Result<Option<Draft>> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let payload: Option<String> = tx.query_row("SELECT payload FROM codex_messages WHERE status='waiting' AND account_id=? ORDER BY created_at,rowid LIMIT 1",[account],|r|r.get(0)).optional()?;
    let Some(payload) = payload else {
        return Ok(None);
    };
    let draft: Draft = serde_json::from_str(&payload)?;
    tx.execute(
        "UPDATE codex_messages SET status='sending',updated_at=? WHERE id=? AND status='waiting'",
        params![now(), draft.id],
    )?;
    tx.commit()?;
    Ok(Some(draft))
}

/// Persist the host IDs between side effects. In Goal mode the real first turn
/// carries text and images before enabling the native objective, so the Goal
/// executor cannot race ahead of its visual context.
async fn deliver(store: &Store, client: &Client, draft: &Draft) -> Result<()> {
    ensure!(
        Path::new(&draft.cwd).is_dir(),
        "workspace directory is no longer available"
    );
    let result = client
        .rpc("thread/start", json!({"cwd":draft.cwd}), RPC_TIMEOUT)
        .await?;
    let thread = result["thread"]["id"]
        .as_str()
        .context("missing created thread ID")?;
    crate::core::validate_id(thread)?;
    let id = draft.id.clone();
    let recorded = thread.to_owned();
    store.call(move |db| {
        db.execute("UPDATE codex_messages SET thread_id=?,updated_at=? WHERE id=? AND status='sending'",params![recorded,now(),id])?;
        Ok(())
    }).await?;
    ensure!(
        result["thread"]["cwd"].as_str() == Some(&draft.cwd),
        "created thread selected a different workspace"
    );
    let mut input = vec![json!({"type":"text","text":draft.prompt,"text_elements":[]})];
    input.extend(
        draft
            .images
            .iter()
            .map(|url| json!({"type":"image","url":url})),
    );
    let result = client
        .rpc(
            "turn/start",
            json!({"threadId":thread,"input":input,"clientUserMessageId":draft.id}),
            RPC_TIMEOUT,
        )
        .await?;
    let turn = result["turn"]["id"]
        .as_str()
        .context("missing first turn ID")?
        .to_owned();
    let id = draft.id.clone();
    store
        .call(move |db| {
            db.execute(
                "UPDATE codex_messages SET turn_id=?,updated_at=? WHERE id=? AND status='sending'",
                params![turn, now(), id],
            )?;
            Ok(())
        })
        .await?;
    if draft.goal {
        let result = client.rpc("thread/goal/set",json!({"threadId":thread,"origin":"user","objective":draft.prompt,"status":"active"}),RPC_TIMEOUT).await?;
        ensure!(
            result["goal"]["threadId"] == thread
                && result["goal"]["objective"] == draft.prompt
                && result["goal"]["status"] == "active",
            "native Goal acknowledgement mismatch"
        );
    }
    Ok(())
}

/// Called only after the scheduler obtains a fresh, available quota snapshot
/// for this account. A claim admits one new conversation per scheduling tick.
pub(super) async fn send_next(store: &Store, client: &Client, account: String) -> Result<()> {
    let Some(draft) = store.call(move |db| claim(db, &account)).await? else {
        return Ok(());
    };
    let outcome = deliver(store, client, &draft).await;
    let (status, detail) = match outcome {
        Ok(()) => ("sent", String::new()),
        Err(error) => (
            "attention",
            format!("{error:#}").chars().take(256).collect(),
        ),
    };
    store.call(move |db| {
        db.execute("UPDATE codex_messages SET status=?,detail=?,payload=NULL,updated_at=? WHERE id=? AND status='sending'",params![status,detail,now(),draft.id])?;
        Ok(())
    }).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_after_thread_creation_retains_its_id_without_resending() -> Result<()> {
        let mut db = Connection::open_in_memory()?;
        db.execute_batch(include_str!("../codex_sessions.sql"))?;
        db.execute_batch(include_str!("../codex_sessions_v16.sql"))?;
        db.execute("INSERT INTO codex_quota (id,account_id,fetched_at,snapshot,query_status) VALUES(1,'account',0,'{}','ok')", [])?;
        let draft = Draft {
            id: crate::core::id(),
            account_id: "account".into(),
            cwd: std::env::var("CARGO_MANIFEST_DIR")?,
            goal: false,
            prompt: "Check this workspace".into(),
            images: vec![],
        };
        let id = draft.id.clone();
        enqueue(&mut db, draft)?;
        assert!(claim(&mut db, "account")?.is_some());
        assert!(cancel(&db, &id).is_err());
        db.execute("UPDATE codex_messages SET thread_id='original'", [])?;
        recover(&db)?;
        assert!(claim(&mut db, "account")?.is_none());
        let row = &list(&db)?[0];
        assert_eq!(row["status"], "attention");
        assert_eq!(row["thread_id"], "original");
        Ok(())
    }
}
