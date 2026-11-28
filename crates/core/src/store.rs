use std::path::Path;

use anyhow::{Context, Result};
use rusqlite::{Connection, params, params_from_iter, types::Value};

use crate::event::{Event, Source};

/// SQLite-backed event log. WAL mode lets the daemon write while the MCP
/// server (a separate process) reads.
pub struct Store {
    conn: Connection,
}

#[derive(Debug, Default, Clone)]
pub struct ListQuery {
    pub source: Option<Source>,
    pub unread_only: bool,
    /// Only events with `id > since_id`.
    pub since_id: Option<i64>,
    /// Defaults to 50, capped at 500.
    pub limit: Option<usize>,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS events (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    kind   TEXT NOT NULL,
    title  TEXT NOT NULL,
    body   TEXT,
    actor  TEXT,
    repo   TEXT,
    url    TEXT,
    ts_ms  INTEGER NOT NULL,
    read   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS events_unread ON events(read, id);
";

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("open {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA)?;
        Ok(Self { conn })
    }

    /// Insert and return the event with its assigned id.
    pub fn insert(&self, mut ev: Event) -> Result<Event> {
        self.conn.execute(
            "INSERT INTO events (source, kind, title, body, actor, repo, url, ts_ms, read)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)",
            params![
                ev.source.as_str(),
                ev.kind,
                ev.title,
                ev.body,
                ev.actor,
                ev.repo,
                ev.url,
                ev.ts_ms
            ],
        )?;
        ev.id = self.conn.last_insert_rowid();
        ev.read = false;
        Ok(ev)
    }

    /// Newest first.
    pub fn list(&self, q: &ListQuery) -> Result<Vec<Event>> {
        let mut sql = String::from(
            "SELECT id, source, kind, title, body, actor, repo, url, ts_ms, read FROM events WHERE 1=1",
        );
        let mut args: Vec<Value> = Vec::new();
        if let Some(s) = q.source {
            sql.push_str(" AND source = ?");
            args.push(Value::Text(s.as_str().into()));
        }
        if q.unread_only {
            sql.push_str(" AND read = 0");
        }
        if let Some(id) = q.since_id {
            sql.push_str(" AND id > ?");
            args.push(Value::Integer(id));
        }
        sql.push_str(" ORDER BY id DESC LIMIT ?");
        args.push(Value::Integer(q.limit.unwrap_or(50).clamp(1, 500) as i64));

        let mut stmt = self.conn.prepare_cached(&sql)?;
        let rows = stmt.query_map(params_from_iter(args), |r| {
            let source: String = r.get(1)?;
            Ok(Event {
                id: r.get(0)?,
                source: Source::parse(&source).unwrap_or(Source::Github),
                kind: r.get(2)?,
                title: r.get(3)?,
                body: r.get(4)?,
                actor: r.get(5)?,
                repo: r.get(6)?,
                url: r.get(7)?,
                ts_ms: r.get(8)?,
                read: r.get::<_, i64>(9)? != 0,
            })
        })?;
        rows.collect::<rusqlite::Result<_>>().map_err(Into::into)
    }

    /// Mark the given ids read, or everything when `ids` is empty. Returns rows changed.
    pub fn mark_read(&self, ids: &[i64]) -> Result<usize> {
        if ids.is_empty() {
            return Ok(self
                .conn
                .execute("UPDATE events SET read = 1 WHERE read = 0", [])?);
        }
        let marks = vec!["?"; ids.len()].join(",");
        let sql = format!("UPDATE events SET read = 1 WHERE read = 0 AND id IN ({marks})");
        Ok(self
            .conn
            .execute(&sql, params_from_iter(ids.iter().copied()))?)
    }

    /// Unread counts per source.
    pub fn unread_counts(&self) -> Result<Vec<(Source, i64)>> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT source, COUNT(*) FROM events WHERE read = 0 GROUP BY source")?;
        let rows = stmt.query_map([], |r| {
            let s: String = r.get(0)?;
            Ok((s, r.get::<_, i64>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (s, n) = row?;
            if let Some(src) = Source::parse(&s) {
                out.push((src, n));
            }
        }
        Ok(out)
    }

    /// Keep only the newest `keep` events.
    pub fn prune(&self, keep: i64) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM events WHERE id <= (SELECT COALESCE(MAX(id), 0) FROM events) - ?1",
            params![keep],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(title: &str, source: Source) -> Event {
        Event {
            id: 0,
            source,
            kind: "k".into(),
            title: title.into(),
            body: None,
            actor: None,
            repo: None,
            url: None,
            ts_ms: 1,
            read: false,
        }
    }

    #[test]
    fn list_filters_and_mark_read() {
        let s = Store::open_in_memory().unwrap();
        let a = s.insert(ev("a", Source::Github)).unwrap();
        let _b = s.insert(ev("b", Source::Jira)).unwrap();
        let c = s.insert(ev("c", Source::Github)).unwrap();

        let all = s.list(&ListQuery::default()).unwrap();
        assert_eq!(
            all.iter().map(|e| e.title.as_str()).collect::<Vec<_>>(),
            ["c", "b", "a"]
        );

        let gh = s
            .list(&ListQuery {
                source: Some(Source::Github),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(gh.len(), 2);

        assert_eq!(s.mark_read(&[a.id]).unwrap(), 1);
        let unread = s
            .list(&ListQuery {
                unread_only: true,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(unread.len(), 2);

        let since = s
            .list(&ListQuery {
                since_id: Some(a.id),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(since.len(), 2);
        assert_eq!(since[0].id, c.id);

        assert_eq!(s.mark_read(&[]).unwrap(), 2);
        assert!(s.unread_counts().unwrap().is_empty());
    }

    #[test]
    fn prune_keeps_newest() {
        let s = Store::open_in_memory().unwrap();
        for i in 0..10 {
            s.insert(ev(&i.to_string(), Source::Gitlab)).unwrap();
        }
        s.prune(3).unwrap();
        let left = s.list(&ListQuery::default()).unwrap();
        assert_eq!(left.len(), 3);
        assert_eq!(left[0].title, "9");
    }
}
