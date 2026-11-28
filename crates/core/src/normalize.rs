//! Turn raw provider webhook payloads into [`Event`]s. Returns `None` for
//! deliveries that carry no user-visible news (e.g. GitHub `ping`).

use serde_json::Value;

use crate::{Event, Source, now_ms};

fn s<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr)
        .and_then(Value::as_str)
        .filter(|x| !x.is_empty())
}

fn own(v: Option<&str>) -> Option<String> {
    v.map(str::to_owned)
}

/// First line, at most `max` chars, with an ellipsis when cut.
fn clip(text: &str, max: usize) -> String {
    let line = text.lines().next().unwrap_or("").trim();
    if line.chars().count() <= max {
        line.to_owned()
    } else {
        let cut: String = line.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("{n} {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn branch(r: &str) -> &str {
    r.strip_prefix("refs/heads/")
        .or_else(|| r.strip_prefix("refs/tags/"))
        .unwrap_or(r)
}

#[allow(clippy::too_many_arguments)]
fn mk(
    source: Source,
    kind: String,
    title: String,
    body: Option<String>,
    actor: Option<String>,
    repo: Option<String>,
    url: Option<String>,
) -> Event {
    Event {
        id: 0,
        source,
        kind,
        title,
        body: body.filter(|b| !b.is_empty()),
        actor,
        repo,
        url,
        ts_ms: now_ms(),
        read: false,
    }
}

pub fn github(event: &str, v: &Value) -> Option<Event> {
    if event == "ping" {
        return None;
    }
    let actor = own(s(v, "/sender/login"));
    let repo = own(s(v, "/repository/full_name"));
    let who = actor.as_deref().unwrap_or("someone");
    let action = s(v, "/action").unwrap_or("");
    let num = v
        .pointer("/pull_request/number")
        .or_else(|| v.pointer("/issue/number"))
        .and_then(Value::as_i64);

    let (kind, title, body, url) = match event {
        "push" => {
            let n = v
                .pointer("/commits")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let br = branch(s(v, "/ref").unwrap_or("?"));
            if v.pointer("/deleted").and_then(Value::as_bool) == Some(true) {
                (
                    "push.deleted".into(),
                    format!("{who} deleted {br}"),
                    None,
                    own(s(v, "/repository/html_url")),
                )
            } else {
                (
                    "push".into(),
                    format!("{who} pushed {} to {br}", plural(n.max(1), "commit")),
                    own(s(v, "/head_commit/message")).map(|m| clip(&m, 120)),
                    own(s(v, "/compare")).or_else(|| own(s(v, "/head_commit/url"))),
                )
            }
        }
        "pull_request" => {
            let merged = action == "closed"
                && v.pointer("/pull_request/merged").and_then(Value::as_bool) == Some(true);
            let act = if merged { "merged" } else { action };
            (
                format!("pull_request.{act}"),
                format!("{who} {act} PR #{}", num.unwrap_or(0)),
                own(s(v, "/pull_request/title")),
                own(s(v, "/pull_request/html_url")),
            )
        }
        "pull_request_review" => (
            format!("pull_request_review.{action}"),
            format!(
                "{who} reviewed PR #{} ({})",
                num.unwrap_or(0),
                s(v, "/review/state").unwrap_or("commented").to_lowercase()
            ),
            own(s(v, "/review/body")).map(|b| clip(&b, 120)),
            own(s(v, "/review/html_url")),
        ),
        "issues" => (
            format!("issues.{action}"),
            format!("{who} {action} issue #{}", num.unwrap_or(0)),
            own(s(v, "/issue/title")),
            own(s(v, "/issue/html_url")),
        ),
        "issue_comment" | "pull_request_review_comment" => (
            format!("{event}.{action}"),
            format!("{who} commented on #{}", num.unwrap_or(0)),
            own(s(v, "/comment/body")).map(|b| clip(&b, 140)),
            own(s(v, "/comment/html_url")),
        ),
        "workflow_run" => {
            if action != "completed" {
                return None;
            }
            let concl = s(v, "/workflow_run/conclusion").unwrap_or("completed");
            (
                format!("workflow_run.{concl}"),
                format!(
                    "Workflow {} {concl}",
                    s(v, "/workflow_run/name").unwrap_or("run")
                ),
                own(s(v, "/workflow_run/head_branch")),
                own(s(v, "/workflow_run/html_url")),
            )
        }
        "release" => (
            format!("release.{action}"),
            format!(
                "{who} {action} release {}",
                s(v, "/release/tag_name").unwrap_or("")
            ),
            own(s(v, "/release/name")),
            own(s(v, "/release/html_url")),
        ),
        "create" | "delete" => (
            event.to_owned(),
            format!(
                "{who} {event}d {} {}",
                s(v, "/ref_type").unwrap_or("ref"),
                s(v, "/ref").unwrap_or("")
            ),
            None,
            own(s(v, "/repository/html_url")),
        ),
        other => (
            other.to_owned(),
            format!(
                "{other}{} by {who}",
                if action.is_empty() {
                    String::new()
                } else {
                    format!(".{action}")
                }
            ),
            None,
            own(s(v, "/repository/html_url")),
        ),
    };
    Some(mk(Source::Github, kind, title, body, actor, repo, url))
}

pub fn gitlab(v: &Value) -> Option<Event> {
    let kind = s(v, "/object_kind")?;
    let actor = own(s(v, "/user_name")
        .or_else(|| s(v, "/user/username"))
        .or_else(|| s(v, "/user/name")));
    let repo = own(s(v, "/project/path_with_namespace"));
    let who = actor.as_deref().unwrap_or("someone");
    let attrs = |p: &str| s(v, &format!("/object_attributes{p}"));

    let (k, title, body, url) = match kind {
        "push" | "tag_push" => {
            let br = branch(s(v, "/ref").unwrap_or("?"));
            let n = v
                .pointer("/total_commits_count")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize;
            (
                kind.to_owned(),
                format!("{who} pushed {} to {br}", plural(n.max(1), "commit")),
                own(s(v, "/commits/0/message")).map(|m| clip(&m, 120)),
                own(s(v, "/project/web_url")),
            )
        }
        "merge_request" => {
            let action = attrs("/action").unwrap_or("updated");
            (
                format!("merge_request.{action}"),
                format!(
                    "{who} {action} MR !{}",
                    v.pointer("/object_attributes/iid")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                ),
                own(attrs("/title")),
                own(attrs("/url")),
            )
        }
        "issue" => {
            let action = attrs("/action").unwrap_or("updated");
            (
                format!("issue.{action}"),
                format!(
                    "{who} {action} issue #{}",
                    v.pointer("/object_attributes/iid")
                        .and_then(Value::as_i64)
                        .unwrap_or(0)
                ),
                own(attrs("/title")),
                own(attrs("/url")),
            )
        }
        "note" => (
            "note".into(),
            format!(
                "{who} commented on a {}",
                attrs("/noteable_type").unwrap_or("thread").to_lowercase()
            ),
            own(attrs("/note")).map(|b| clip(&b, 140)),
            own(attrs("/url")),
        ),
        "pipeline" => {
            let status = attrs("/status").unwrap_or("unknown");
            if !matches!(status, "success" | "failed" | "canceled") {
                return None;
            }
            let id = v
                .pointer("/object_attributes/id")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let url = s(v, "/project/web_url").map(|u| format!("{u}/-/pipelines/{id}"));
            (
                format!("pipeline.{status}"),
                format!("Pipeline #{id} {status}"),
                own(attrs("/ref")),
                url,
            )
        }
        "release" => (
            "release".into(),
            format!("{who} released {}", s(v, "/tag").unwrap_or("")),
            own(s(v, "/name")),
            own(s(v, "/url")),
        ),
        other => (
            other.to_owned(),
            format!("{other} by {who}"),
            None,
            own(s(v, "/project/web_url")),
        ),
    };
    Some(mk(Source::Gitlab, k, title, body, actor, repo, url))
}

pub fn jira(v: &Value) -> Option<Event> {
    let kind = s(v, "/webhookEvent")?;
    let actor = own(s(v, "/user/displayName"));
    let who = actor.as_deref().unwrap_or("someone");
    let key = s(v, "/issue/key").unwrap_or("");
    let summary = s(v, "/issue/fields/summary").unwrap_or("");
    let repo = own(s(v, "/issue/fields/project/key"));
    // `self` is https://host/rest/api/2/issue/10000 → https://host/browse/KEY
    let url = s(v, "/issue/self")
        .and_then(|u| u.split("/rest/").next())
        .filter(|_| !key.is_empty())
        .map(|base| format!("{base}/browse/{key}"));

    let (title, body) = match kind {
        "jira:issue_created" => (format!("{who} created {key}"), Some(summary.to_owned())),
        "jira:issue_deleted" => (format!("{who} deleted {key}"), Some(summary.to_owned())),
        "jira:issue_updated" => {
            let change = v
                .pointer("/changelog/items/0")
                .map(|i| {
                    format!(
                        "{}: {} → {}",
                        i.get("field").and_then(Value::as_str).unwrap_or("field"),
                        i.get("fromString").and_then(Value::as_str).unwrap_or("∅"),
                        i.get("toString").and_then(Value::as_str).unwrap_or("∅"),
                    )
                })
                .unwrap_or_else(|| summary.to_owned());
            (format!("{who} updated {key}"), Some(change))
        }
        "comment_created" | "comment_updated" => (
            format!("{who} commented on {key}"),
            // v3 sends ADF objects instead of strings; skip those rather than dump JSON.
            own(s(v, "/comment/body")).map(|b| clip(&b, 140)),
        ),
        other => (
            format!("{other} {key}").trim().to_owned(),
            (!summary.is_empty()).then(|| summary.to_owned()),
        ),
    };
    Some(mk(
        Source::Jira,
        kind.trim_start_matches("jira:").to_owned(),
        title,
        body,
        actor,
        repo,
        url,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn github_push() {
        let e = github(
            "push",
            &json!({
                "ref": "refs/heads/main",
                "commits": [{}, {}],
                "head_commit": {"message": "fix: x\n\nlong", "url": "u"},
                "sender": {"login": "igun997"},
                "repository": {"full_name": "igun997/dingdong"}
            }),
        )
        .unwrap();
        assert_eq!(e.title, "igun997 pushed 2 commits to main");
        assert_eq!(e.body.as_deref(), Some("fix: x"));
        assert_eq!(e.repo.as_deref(), Some("igun997/dingdong"));
    }

    #[test]
    fn github_ping_and_in_progress_run_are_skipped() {
        assert!(github("ping", &json!({})).is_none());
        assert!(github("workflow_run", &json!({"action": "requested"})).is_none());
    }

    #[test]
    fn github_merged_pr() {
        let e = github(
            "pull_request",
            &json!({"action": "closed", "pull_request": {"number": 7, "merged": true, "title": "T"}, "sender": {"login": "a"}}),
        )
        .unwrap();
        assert_eq!(e.kind, "pull_request.merged");
        assert_eq!(e.title, "a merged PR #7");
    }

    #[test]
    fn gitlab_pipeline_only_terminal() {
        let mk = |st: &str| json!({"object_kind": "pipeline", "object_attributes": {"status": st, "id": 9, "ref": "main"}, "project": {"web_url": "https://g/p"}});
        assert!(gitlab(&mk("running")).is_none());
        let e = gitlab(&mk("failed")).unwrap();
        assert_eq!(e.url.as_deref(), Some("https://g/p/-/pipelines/9"));
    }

    #[test]
    fn jira_update_and_url() {
        let e = jira(&json!({
            "webhookEvent": "jira:issue_updated",
            "user": {"displayName": "Ann"},
            "issue": {"key": "ABC-1", "self": "https://x.atlassian.net/rest/api/2/issue/1", "fields": {"summary": "S", "project": {"key": "ABC"}}},
            "changelog": {"items": [{"field": "status", "fromString": "To Do", "toString": "Done"}]}
        }))
        .unwrap();
        assert_eq!(e.title, "Ann updated ABC-1");
        assert_eq!(e.body.as_deref(), Some("status: To Do → Done"));
        assert_eq!(
            e.url.as_deref(),
            Some("https://x.atlassian.net/browse/ABC-1")
        );
        assert_eq!(e.kind, "issue_updated");
    }
}
