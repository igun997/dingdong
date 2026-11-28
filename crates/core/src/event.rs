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

/// How the event should look: a build result gets its own icon, everything else a bell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Success,
    Failure,
    Info,
}

impl Event {
    /// Only CI results carry an outcome (`workflow_run.*` on GitHub, `pipeline.*` on GitLab).
    pub fn outcome(&self) -> Outcome {
        match self.kind.split_once('.') {
            Some(("workflow_run" | "pipeline", "success")) => Outcome::Success,
            Some((
                "workflow_run" | "pipeline",
                "failure" | "failed" | "timed_out" | "startup_failure",
            )) => Outcome::Failure,
            _ => Outcome::Info,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_kind(kind: &str) -> Event {
        Event {
            id: 0,
            source: Source::Github,
            kind: kind.into(),
            title: String::new(),
            body: None,
            actor: None,
            repo: None,
            url: None,
            ts_ms: 0,
            read: false,
        }
    }

    #[test]
    fn only_ci_results_have_an_outcome() {
        let o = |k: &str| with_kind(k).outcome();
        assert_eq!(o("workflow_run.success"), Outcome::Success);
        assert_eq!(o("pipeline.success"), Outcome::Success);
        assert_eq!(o("workflow_run.failure"), Outcome::Failure);
        assert_eq!(o("workflow_run.timed_out"), Outcome::Failure);
        assert_eq!(o("pipeline.failed"), Outcome::Failure);
        assert_eq!(o("workflow_run.cancelled"), Outcome::Info);
        assert_eq!(o("issues.failed"), Outcome::Info);
        assert_eq!(o("push"), Outcome::Info);
    }
}
