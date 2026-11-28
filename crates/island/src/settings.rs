//! Island preferences, kept in `~/.config/dingdong/island.json` and changed from the tray menu.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Standby {
    /// Nothing on screen between notifications; the tray icon is all there is.
    Tray,
    /// The rocket pet idles on the desktop.
    Pet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub standby: Standby,
    /// Pet mode: the rocket flies to where the island appears before a notification shows.
    pub fly: bool,
    pub muted: bool,
    /// The rocket's construction, launch and landing animations (off: it just flies).
    pub rocket_fx: bool,
    /// "On fire" mode: a burst of notifications sets the screen ablaze with explosions.
    pub fire: bool,
    /// Where the pet rests (top-left of its window, logical pixels); `None` = bottom-right corner.
    pub pet_x: Option<i32>,
    pub pet_y: Option<i32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            standby: Standby::Pet,
            fly: true,
            muted: false,
            rocket_fx: true,
            fire: true,
            pet_x: None,
            pet_y: None,
        }
    }
}

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("DINGDONG_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_CONFIG_HOME")
                .map(|p| PathBuf::from(p).join("dingdong"))
                .or_else(|| {
                    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config/dingdong"))
                })
        })?;
    Some(base.join("island.json"))
}

impl Settings {
    /// Missing or unreadable file = defaults (a broken file must never stop the island).
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        let Some(dir) = p.parent() else { return };
        let _ = std::fs::create_dir_all(dir);
        let tmp = p.with_extension("tmp");
        if serde_json::to_vec_pretty(self)
            .ok()
            .is_some_and(|b| std::fs::write(&tmp, b).is_ok())
        {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_and_garbage_files_fall_back_per_field() {
        let s: Settings = serde_json::from_str(r#"{"standby":"tray","muted":true}"#).unwrap();
        assert_eq!(s.standby, Standby::Tray);
        assert!(s.muted && s.fly && s.rocket_fx && s.fire && s.pet_x.is_none());
        assert!(serde_json::from_str::<Settings>("{ nope").is_err());
        let rt: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(rt, s);
    }
}
