//! Shared building blocks: the normalized [`Event`], per-provider webhook
//! normalizers, signature checks and the SQLite [`Store`].

pub mod event;
pub mod normalize;
pub mod store;
pub mod verify;

pub use event::{Event, Outcome, Source};
pub use store::{ListQuery, Store};

/// Default loopback address of the daemon's read API / SSE stream.
pub const DEFAULT_API_ADDR: &str = "127.0.0.1:7878";
/// Default loopback address of the daemon's webhook receiver.
pub const DEFAULT_HOOK_ADDR: &str = "127.0.0.1:7879";

/// Default database location (`$XDG_DATA_HOME/dingdong/events.db` on Linux).
pub fn default_db_path() -> std::path::PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("dingdong")
        .join("events.db")
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
