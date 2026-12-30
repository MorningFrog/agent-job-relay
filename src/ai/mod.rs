//! Local tool discovery and narrow adapters for user-requested AI work.
mod catalog;
mod probe;
use anyhow::{Result, ensure};
pub use catalog::{Query, Settings, configure, discover};
pub(crate) use catalog::{WebCatalog, discover_web};
pub(crate) use probe::agy_quota;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub efforts: Vec<String>,
}
impl Model {
    fn matches(&self, name: &str, effort: Option<&str>) -> bool {
        let alias = |s: &str| {
            s.to_ascii_lowercase()
                .replace("extra high", "xhigh")
                .replace(['(', ')', ' ', '-'], "")
        };
        let exact = self.id.eq_ignore_ascii_case(name) || self.name.eq_ignore_ascii_case(name);
        let agy = self.provider == "antigravity"
            && (alias(&self.name) == alias(name)
                || effort.is_some_and(|e| self.id == format!("{name}-{e}")));
        (exact || agy) && effort.is_none_or(|e| self.efforts.iter().any(|v| v == e))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Instance {
    pub tool: String,
    pub instance: String,
    pub path: PathBuf,
    pub profile: String,
    pub stamp: String,
}

pub(crate) fn allowed_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 160
            && !name.starts_with('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._:/+@[]-".contains(&b)),
        "invalid CLI identifier"
    );
    Ok(())
}

mod delegation;
pub(crate) mod execution;
mod result;
mod transcript;
pub use delegation::{Mode, Permission, Target, Task};
pub(crate) use delegation::{Plan, admit, prepare, record};
pub(crate) use transcript::TranscriptQuery;
pub use transcript::transcript;
