//! Background thread that mirrors the daemon: initial unread sync, then SSE.
//! Reconnects with backoff, so the island survives daemon restarts.

use std::{
    io::{BufRead, BufReader},
    time::Duration,
};

use anyhow::{Result, anyhow};
use async_channel::{Receiver, Sender};
use dingdong_core::Event;

pub enum Msg {
    /// Unread count and newest unread event after (re)connect.
    Sync {
        unread: usize,
        latest: Option<Event>,
    },
    New(Event),
}

pub fn spawn(api: String) -> Receiver<Msg> {
    let (tx, rx) = async_channel::unbounded();
    std::thread::Builder::new()
        .name("dingdong-feed".into())
        .spawn(move || run(&api, &tx))
        .expect("spawn feed thread");
    rx
}

fn run(api: &str, tx: &Sender<Msg>) {
    let mut backoff = 1;
    while !tx.is_closed() {
        if session(api, tx).is_ok() {
            backoff = 1;
        }
        std::thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(15);
    }
}

fn session(api: &str, tx: &Sender<Msg>) -> Result<()> {
    // Subscribe first, then sync: nothing is lost between the two; `seen`
    // drops the stream's duplicates of what the sync already covered.
    let stream = ureq::get(format!("http://{api}/api/stream")).call()?;

    let mut resp = ureq::get(format!("http://{api}/api/events?unread=true&limit=500")).call()?;
    let unread: Vec<Event> = serde_json::from_str(&resp.body_mut().read_to_string()?)?;
    let mut seen = unread.first().map_or(0, |e| e.id);
    tx.send_blocking(Msg::Sync {
        unread: unread.len(),
        latest: unread.into_iter().next(),
    })
    .map_err(|_| anyhow!("ui closed"))?;

    for line in BufReader::new(stream.into_body().into_reader()).lines() {
        let line = line?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let Ok(ev) = serde_json::from_str::<Event>(data.trim()) else {
            continue;
        };
        if ev.id <= seen {
            continue;
        }
        seen = ev.id;
        tx.send_blocking(Msg::New(ev))
            .map_err(|_| anyhow!("ui closed"))?;
    }
    Ok(())
}

pub fn mark_read(api: &str, ids: &[i64]) {
    let body = serde_json::json!({ "ids": ids }).to_string();
    let _ = ureq::post(format!("http://{api}/api/read"))
        .header("content-type", "application/json")
        .send(body.as_str());
}
