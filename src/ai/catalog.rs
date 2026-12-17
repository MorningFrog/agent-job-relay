//! Local cache and operator policy. No prompt, session credential or launch intent lives here.
use super::*;
use crate::{config::Config, core::now};
use anyhow::Context;
use rmcp::schemars;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::OnceCell;

pub const TOOLS: [&str; 4] = ["codex", "agy", "claude", "custom"];
#[derive(Clone, Default, Deserialize, rmcp::schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Query {
    pub tool: Option<String>,
    pub instance: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub refresh: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub path: Option<PathBuf>,
    pub disabled: bool,
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
    pub default_permission: Permission,
    pub allow: Vec<String>,
    pub preferences: BTreeMap<String, String>,
    pub concurrency: Option<u32>,
}

fn database(config: &Config) -> Result<Connection> {
    config.prepare()?;
    let path = config.root.join("ai-catalog.sqlite3");
    let _file = crate::platform::private_file(&path)?;
    let db = Connection::open(path)?;
    crate::storage::configure_connection(&db)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS settings(tool TEXT PRIMARY KEY,data TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS cache(instance TEXT PRIMARY KEY,data TEXT NOT NULL);",
    )?;
    Ok(db)
}
pub(super) fn settings(config: &Config, tool: &str) -> Result<Settings> {
    ensure!(TOOLS.contains(&tool), "unknown AI tool");
    let data: Option<String> = database(config)?
        .query_row("SELECT data FROM settings WHERE tool=?", [tool], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(serde_json::from_str(data.as_deref().unwrap_or("{}"))?)
}
pub fn configure(config: &Config, tool: &str, mut policy: Settings) -> Result<Settings> {
    ensure!(TOOLS.contains(&tool), "unknown AI tool");
    if let Some(path) = &mut policy.path {
        ensure!(
            path.is_absolute() && path.is_file(),
            "use an absolute executable file path"
        );
        *path = crate::platform::normalized_path(path.canonicalize()?);
        #[cfg(windows)]
        ensure!(
            path.extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("exe")),
            "select a native .exe"
        );
    }
    ensure!(
        policy.allow.len() <= 256
            && policy.preferences.len() <= 32
            && (1..=8).contains(&policy.concurrency.unwrap_or(2)),
        "invalid AI policy limits"
    );
    for name in policy
        .allow
        .iter()
        .chain(policy.default_model.iter())
        .chain(policy.default_effort.iter())
        .chain(policy.preferences.keys())
        .chain(policy.preferences.values())
    {
        allowed_name(name)?;
    }
    ensure!(
        policy.default_effort.is_none() || policy.default_model.is_some(),
        "choose a default model before setting its effort"
    );
    ensure!(
        policy
            .default_model
            .as_ref()
            .is_none_or(|model| policy.allow.is_empty() || policy.allow.contains(model)),
        "default model is outside the allowed list"
    );
    ensure!(
        Permission::supported(tool).contains(&policy.default_permission),
        "unsupported default permission for {tool}"
    );
    database(config)?.execute(
        "INSERT INTO settings VALUES(?,?) ON CONFLICT(tool) DO UPDATE SET data=excluded.data",
        params![tool, serde_json::to_string(&policy)?],
    )?;
    Ok(policy)
}
pub(super) fn instances(tool: &str, policy: &Settings) -> Result<Vec<Instance>> {
    let mut paths = Vec::new();
    if let Some(path) = &policy.path {
        paths.push(path.clone())
    }
    let exe = format!("{tool}{}", std::env::consts::EXE_SUFFIX);
    if tool != "custom"
        && let Some(path) = std::env::var_os("PATH")
    {
        paths.extend(
            std::env::split_paths(&path)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(&exe)),
        );
    }
    if tool == "codex"
        && let Some(path) = std::env::var_os("CODEX_APP_RUNTIME_CLI_PATH")
    {
        paths.push(path.into())
    }
    let mut found = Vec::<Instance>::new();
    for p in paths {
        if !p.is_absolute() || !p.is_file() {
            continue;
        }
        let path = crate::platform::normalized_path(p.canonicalize()?);
        if found.iter().any(|i| i.path == path) {
            continue;
        }
        let stamp = crate::platform::file_identity(&std::fs::File::open(&path)?)?.stamp;
        let profile = profile(tool);
        let instance = crate::deployment::digest(&serde_json::to_vec(&(tool, &path, &profile))?)
            [..16]
            .to_string();
        found.push(Instance {
            tool: tool.into(),
            instance,
            path,
            profile,
            stamp,
        });
        if found.len() == 8 {
            break;
        }
    }
    Ok(found)
}

pub(super) fn profile(tool: &str) -> String {
    let mut names = vec![
        "HOME",
        "USERPROFILE",
        "XDG_CONFIG_HOME",
        "XDG_DATA_HOME",
        "APPDATA",
        "LOCALAPPDATA",
    ];
    names.extend(match tool {
        "codex" => vec!["CODEX_HOME"],
        "claude" => vec!["CLAUDE_CONFIG_DIR", "ANTHROPIC_BASE_URL"],
        _ => vec!["GEMINI_CLI_HOME", "ANTIGRAVITY_CLI_HOME"],
    });
    let env: Vec<_> = names
        .into_iter()
        .map(|n| (n, std::env::var(n).ok()))
        .collect();
    crate::deployment::digest(&serde_json::to_vec(&env).unwrap())[..16].to_string()
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Listing {
    #[serde(flatten)]
    pub binary: Instance,
    pub version: String,
    pub checked_at: i64,
    pub models: Vec<Model>,
    pub source: String,
}

fn cached(config: &Config, binary: &Instance) -> Result<Option<Listing>> {
    let data: Option<String> = database(config)?
        .query_row(
            "SELECT data FROM cache WHERE instance=?",
            [&binary.instance],
            |r| r.get(0),
        )
        .optional()?;
    let listing: Option<Listing> = data.map(|s| serde_json::from_str(&s)).transpose()?;
    Ok(listing.filter(|l| l.binary == *binary))
}

pub(super) async fn fetch(config: &Config, binary: &Instance, refresh: bool) -> Result<Listing> {
    if !refresh
        && let Some(entry) = cached(config, binary)?
        && (0..900_000).contains(&(now() - entry.checked_at))
    {
        return Ok(entry);
    }
    if refresh {
        database(config)?.execute("DELETE FROM cache WHERE instance=?", [&binary.instance])?;
    }
    let entry = tokio::time::timeout(
        std::time::Duration::from_secs(32),
        super::probe::list(binary, &config.root),
    )
    .await
    .context("model discovery timed out")??;
    database(config)?.execute(
        "INSERT INTO cache VALUES(?,?) ON CONFLICT(instance) DO UPDATE SET data=excluded.data",
        params![binary.instance, serde_json::to_string(&entry)?],
    )?;
    Ok(entry)
}

type InFlight = OnceCell<Result<Listing, String>>;

/// Share only the native model request. Policy, filters and response data stay per caller.
#[derive(Default)]
pub(crate) struct WebCatalog {
    agy: Mutex<BTreeMap<(String, String), Weak<InFlight>>>,
}

impl WebCatalog {
    async fn models(&self, config: &Config, binary: &Instance, refresh: bool) -> Result<Listing> {
        let pending = {
            let mut map = self.agy.lock().unwrap();
            map.retain(|_, v| v.strong_count() > 0);
            let key = (binary.instance.clone(), binary.stamp.clone());
            let slot = map.entry(key).or_default();
            if let Some(active) = slot.upgrade().filter(|p| p.get().is_none()) {
                active
            } else {
                let active = Arc::new(OnceCell::new());
                *slot = Arc::downgrade(&active);
                active
            }
        };
        pending
            .get_or_init(|| async {
                fetch(config, binary, refresh)
                    .await
                    .map_err(|e| format!("{e:#}"))
            })
            .await
            .clone()
            .map_err(anyhow::Error::msg)
    }
}

pub async fn discover(config: &Config, q: Query, models: bool) -> Result<Value> {
    discover_inner(config, q, models, None).await
}

pub(crate) async fn discover_web(
    config: &Config,
    q: Query,
    models: bool,
    web: Arc<WebCatalog>,
) -> Result<Value> {
    discover_inner(config, q, models, Some(web)).await
}

async fn discover_inner(
    config: &Config,
    q: Query,
    models: bool,
    web: Option<Arc<WebCatalog>>,
) -> Result<Value> {
    if let Some(tool) = q.tool.as_deref() {
        ensure!(TOOLS.contains(&tool), "unknown AI tool")
    }
    let mut rows = Vec::new();
    let mut pending = tokio::task::JoinSet::new();
    for tool in TOOLS
        .into_iter()
        .filter(|t| q.tool.as_ref().is_none_or(|s| s == t))
    {
        let policy = settings(config, tool)?;
        if tool == "custom" && policy.path.is_none() && q.tool.is_none() {
            continue;
        }
        let choices = instances(tool, &policy)?;
        if choices.is_empty() {
            rows.push(json!({"tool":tool,"status":"not_installed","settings":policy,"permissions":Permission::supported(tool)}));
        }
        for (idx, binary) in choices.into_iter().enumerate() {
            if q.instance.as_ref().is_some_and(|id| *id != binary.instance) {
                continue;
            }
            let config = config.clone();
            let policy = policy.clone();
            let q = q.clone();
            let web = web.clone();
            pending.spawn(async move {
                let mut row = serde_json::to_value(&binary)?;
                row["settings"] = json!(policy);
                row["permissions"] = json!(Permission::supported(tool));
                row["default"] =
                    json!(idx == 0 && policy.path.as_ref().is_none_or(|p| p == &binary.path));
                row["account"] = json!("unknown");
                row["quota"] = json!("unknown");
                let (input,output,review)=match tool{
                    "codex"=>("text","jsonl","sandbox"),
                    "claude"=>("text","json","tools"),
                    "agy"=>("stream-json","stream-json","plan"),
                    _=>("text","json","adapter")
                };
                row["adapter"]=json!({"stdin":input,"stdout":output,"review":review,"exact_session":true,"strict_path_isolation":false});

                row["status"] = json!(if policy.disabled {
                    "disabled"
                } else {
                    "detected"
                });
                let listing = if policy.disabled || !(models || q.refresh) {
                    cached(&config, &binary)
                } else {
                    let get_models=async {
                        if tool=="agy" && let Some(web)=&web{
                            return web.models(&config,&binary,q.refresh).await;
                        }
                        fetch(&config,&binary,q.refresh).await
                    };
                    let shared_quota=tool=="agy" && web.is_some() && row["default"]==true;
                    let (listing,usage)=tokio::join!(get_models,async{
                        if shared_quota{return None}
                        if !q.refresh{return None}
                        tokio::time::timeout(std::time::Duration::from_secs(25),super::probe::usage(&binary,&config.root)).await.ok()?.ok()
                    });
                    if let Some((account,quota))=usage{
                        row["account"]=json!(account);
                        row["quota"]=quota;
                    }
                    listing.map(Some)
                };
                match listing {
                    Ok(Some(mut l)) => {
                        let stale = !(0..900_000).contains(&(now() - l.checked_at));
                        row["version"] = json!(l.version);
                        row["source"] = json!(l.source);
                        row["checked_at"] = json!(l.checked_at);
                        row["model_count"] = json!(l.models.len());
                        if !policy.disabled {
                            row["status"] = json!(if stale { "stale" } else { "listed" });
                        }
                        if models || (web.is_some() && tool=="agy" && !policy.disabled) {
                            l.models.retain(|m| {
                                q.model
                                    .as_deref()
                                    .is_none_or(|s| m.matches(s, q.effort.as_deref()))
                                    && q.effort.as_ref().is_none_or(|e| m.efforts.contains(e))
                            });
                            row["models"] = json!(l.models);
                        }
                    }
                    Err(e) => {
                        row["status"] = json!("probe_failed");
                        row["error"] =
                            json!(format!("{e:#}").chars().take(300).collect::<String>());
                    }
                    _ => {}
                }
                Ok::<_, anyhow::Error>(row)
            });
        }
    }
    while let Some(item) = pending.join_next().await {
        rows.push(item??);
    }
    rows.sort_by_key(|r| {
        (
            r["tool"].as_str().unwrap_or_default().to_owned(),
            r["default"] != true,
            r["instance"].to_string(),
        )
    });
    Ok(json!({"tools":rows}))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn web_agy_shares_probes_and_previews_only_matching_cache() -> Result<()> {
        let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("target");
        let dir = tempfile::tempdir_in(root)?;
        let config = Config::new(Some(dir.path().join("profile")))?;
        config.prepare()?;
        let path = config.root.join("agy");
        fs::write(
            &path,
            r#"#!/bin/sh
case "$1" in
--version) echo fixture;;
models) echo models >> probes; sleep 0.1; printf 'test-high\tTest (High)\n';;
*) echo unexpected >> probes; exit 1;;
esac
"#,
        )?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        let policy = Settings {
            path: Some(path.clone()),
            ..Default::default()
        };
        configure(&config, "agy", policy.clone())?;
        let binary = instances("agy", &policy)?.remove(0);
        let web = Arc::new(WebCatalog::default());
        let query = |models, refresh| {
            discover_web(
                &config,
                Query {
                    tool: Some("agy".into()),
                    instance: Some(binary.instance.clone()),
                    refresh,
                    ..Default::default()
                },
                models,
                web.clone(),
            )
        };
        let (a, b) = tokio::join!(query(true, true), query(true, true));
        for response in [a?, b?] {
            assert_eq!(response["tools"][0]["models"][0]["id"], "test-high");
        }
        assert_eq!(fs::read_to_string(config.root.join("probes"))?, "models\n");
        database(&config)?.execute("UPDATE cache SET data=json_set(data,'$.checked_at',0)", [])?;
        let preview = query(false, false).await?;
        assert_eq!(preview["tools"][0]["status"], "stale");
        assert_eq!(preview["tools"][0]["models"][0]["id"], "test-high");
        assert_eq!(query(true, false).await?["tools"][0]["status"], "listed");
        assert_eq!(
            fs::read_to_string(config.root.join("probes"))?,
            "models\nmodels\n"
        );
        fs::write(&path, "#!/bin/sh\nexit 1\n")?;
        assert!(query(false, false).await?["tools"][0]["models"].is_null());
        Ok(())
    }
}
