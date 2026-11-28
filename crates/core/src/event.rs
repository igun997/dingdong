use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Github,
    Gitlab,
    Jira,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Github => "github",
            Source::Gitlab => "gitlab",
            Source::Jira => "jira",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "github" => Some(Source::Github),
            "gitlab" => Some(Source::Gitlab),
            "jira" => Some(Source::Jira),
            _ => None,
        }
    }
}

/// A provider-agnostic event. `id` is 0 until stored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Event {
    #[serde(default)]
    pub id: i64,
    pub source: Source,
    /// Provider kind, e.g. `pull_request.opened`, `pipeline.failed`, `issue_created`.
    pub kind: String,
    /// One-line headline suitable for the island.
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    /// `owner/repo`, GitLab project path or Jira project key.
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    /// Unix epoch milliseconds.
    pub ts_ms: i64,
    #[serde(default)]
    pub read: bool,
}
