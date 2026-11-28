//! dingdongd — receives provider webhooks on one loopback listener and serves
//! the read API + SSE stream on another, so a tunnel can expose only `/hook/*`.

use std::{
    convert::Infallible,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode},
    response::sse::{Event as Sse, KeepAlive, Sse as SseResponse},
    routing::{get, post},
};
use dingdong_core::{
    DEFAULT_API_ADDR, DEFAULT_HOOK_ADDR, Event, ListQuery, Source, Store, normalize, verify,
};
use serde::Deserialize;
use tokio::sync::broadcast;
use tokio_stream::{Stream, StreamExt, wrappers::BroadcastStream};
use tracing::{info, warn};

const MAX_BODY: usize = 5 * 1024 * 1024;
const KEEP_EVENTS: i64 = 5_000;

struct Config {
    github_secret: Option<String>,
    gitlab_token: Option<String>,
    jira_secret: Option<String>,
}

#[derive(Clone)]
struct App {
    store: Arc<Mutex<Store>>,
    tx: broadcast::Sender<Event>,
    cfg: Arc<Config>,
}

impl App {
    fn publish(&self, ev: Event) -> Result<()> {
        let stored = {
            let store = self
                .store
                .lock()
                .map_err(|_| anyhow::anyhow!("store poisoned"))?;
            let stored = store.insert(ev)?;
            if stored.id % 500 == 0 {
                let _ = store.prune(KEEP_EVENTS);
            }
            stored
        };
        // No subscribers is fine.
        let _ = self.tx.send(stored);
        Ok(())
    }
}

fn env(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.is_empty())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("DINGDONG_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .init();

    let db = env("DINGDONG_DB")
        .map(PathBuf::from)
        .unwrap_or_else(dingdong_core::default_db_path);
    let api_addr: SocketAddr = env("DINGDONG_API_ADDR")
        .unwrap_or_else(|| DEFAULT_API_ADDR.into())
        .parse()
        .context("DINGDONG_API_ADDR")?;
    let hook_addr: SocketAddr = env("DINGDONG_HOOK_ADDR")
        .unwrap_or_else(|| DEFAULT_HOOK_ADDR.into())
        .parse()
        .context("DINGDONG_HOOK_ADDR")?;

    let cfg = Config {
        github_secret: env("DINGDONG_GITHUB_SECRET"),
        gitlab_token: env("DINGDONG_GITLAB_TOKEN"),
        jira_secret: env("DINGDONG_JIRA_SECRET"),
    };
    for (name, set) in [
        ("GitHub", cfg.github_secret.is_some()),
        ("GitLab", cfg.gitlab_token.is_some()),
        ("Jira", cfg.jira_secret.is_some()),
    ] {
        if !set {
            warn!(
                "{name} secret not set: /hook/{} will reject every delivery",
                name.to_lowercase()
            );
        }
    }

    let (tx, _) = broadcast::channel(256);
    let app = App {
        store: Arc::new(Mutex::new(Store::open(&db)?)),
        tx,
        cfg: Arc::new(cfg),
    };

    let hooks = Router::new()
        .route("/hook/github", post(github))
        .route("/hook/gitlab", post(gitlab))
        .route("/hook/jira", post(jira))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(app.clone());
    let api = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/api/events", get(list))
        .route("/api/read", post(mark_read))
        .route("/api/stream", get(stream))
        .with_state(app);

    let hook_l = tokio::net::TcpListener::bind(hook_addr)
        .await
        .with_context(|| format!("bind {hook_addr}"))?;
    let api_l = tokio::net::TcpListener::bind(api_addr)
        .await
        .with_context(|| format!("bind {api_addr}"))?;
    info!(%hook_addr, %api_addr, db = %db.display(), "dingdongd up");

    tokio::select! {
        r = axum::serve(hook_l, hooks) => r?,
        r = axum::serve(api_l, api) => r?,
        _ = tokio::signal::ctrl_c() => info!("shutting down"),
    }
    Ok(())
}

// ---- webhooks -------------------------------------------------------------

fn header<'a>(h: &'a HeaderMap, name: &str) -> &'a str {
    h.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
}

/// Shared tail of every hook: parse, normalize, publish.
fn ingest(
    app: &App,
    body: &Bytes,
    f: impl FnOnce(&serde_json::Value) -> Option<Event>,
) -> StatusCode {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) else {
        return StatusCode::BAD_REQUEST;
    };
    match f(&v) {
        None => StatusCode::NO_CONTENT,
        Some(ev) => match app.publish(ev) {
            Ok(()) => StatusCode::ACCEPTED,
            Err(e) => {
                warn!("publish failed: {e:#}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        },
    }
}

async fn github(State(app): State<App>, h: HeaderMap, body: Bytes) -> StatusCode {
    let Some(secret) = &app.cfg.github_secret else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    if !verify::hmac_sha256_hex(secret.as_bytes(), &body, header(&h, "x-hub-signature-256")) {
        return StatusCode::UNAUTHORIZED;
    }
    let event = header(&h, "x-github-event").to_owned();
    ingest(&app, &body, |v| normalize::github(&event, v))
}

async fn gitlab(State(app): State<App>, h: HeaderMap, body: Bytes) -> StatusCode {
    let Some(token) = &app.cfg.gitlab_token else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    if !verify::token_eq(token, header(&h, "x-gitlab-token")) {
        return StatusCode::UNAUTHORIZED;
    }
    ingest(&app, &body, normalize::gitlab)
}

/// Jira Cloud admin webhooks sign with `X-Hub-Signature: sha256=<hex>`.
async fn jira(State(app): State<App>, h: HeaderMap, body: Bytes) -> StatusCode {
    let Some(secret) = &app.cfg.jira_secret else {
        return StatusCode::SERVICE_UNAVAILABLE;
    };
    if !verify::hmac_sha256_hex(secret.as_bytes(), &body, header(&h, "x-hub-signature")) {
        return StatusCode::UNAUTHORIZED;
    }
    ingest(&app, &body, normalize::jira)
}

// ---- read API -------------------------------------------------------------

#[derive(Deserialize)]
struct ListParams {
    source: Option<String>,
    #[serde(default)]
    unread: bool,
    since_id: Option<i64>,
    limit: Option<usize>,
}

async fn list(
    State(app): State<App>,
    Query(p): Query<ListParams>,
) -> Result<Json<Vec<Event>>, StatusCode> {
    let q = ListQuery {
        source: p.source.as_deref().and_then(Source::parse),
        unread_only: p.unread,
        since_id: p.since_id,
        limit: p.limit,
    };
    let store = app
        .store
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    store
        .list(&q)
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Deserialize, Default)]
struct ReadBody {
    #[serde(default)]
    ids: Vec<i64>,
}

async fn mark_read(
    State(app): State<App>,
    body: Option<Json<ReadBody>>,
) -> Result<Json<usize>, StatusCode> {
    let ids = body.map(|b| b.0.ids).unwrap_or_default();
    let store = app
        .store
        .lock()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    store
        .mark_read(&ids)
        .map(Json)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn stream(
    State(app): State<App>,
) -> SseResponse<impl Stream<Item = Result<Sse, Infallible>>> {
    let s = BroadcastStream::new(app.tx.subscribe()).filter_map(|r| match r {
        Ok(ev) => serde_json::to_string(&ev)
            .ok()
            .map(|j| Ok(Sse::default().event("event").data(j))),
        Err(_) => None, // lagged: the island resyncs via /api/events
    });
    SseResponse::new(s).keep_alive(KeepAlive::default())
}
