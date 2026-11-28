//! Notification sounds, synthesized once into the cache dir and played through whatever the
//! desktop already has (`paplay`/`pw-play`/`aplay` on Linux, `afplay` on macOS). No audio crate,
//! no bundled files. `DINGDONG_SOUND=0` turns it off.

use std::{
    f32::consts::TAU,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use dingdong_core::Outcome;

const RATE: u32 = 44_100;
/// Bump when a sound changes so stale cached files are regenerated.
const VERSION: u32 = 1;

/// Decaying inharmonic partials: close enough to a struck bell.
fn bell(samples: &mut [f32], start_s: f32, freq: f32, len_s: f32, gain: f32) {
    const PARTIALS: [(f32, f32); 4] = [(1.0, 1.0), (2.0, 0.45), (2.76, 0.25), (5.4, 0.1)];
    let first = (start_s * RATE as f32) as usize;
    let n = (len_s * RATE as f32) as usize;
    for i in 0..n {
        let Some(out) = samples.get_mut(first + i) else {
            break;
        };
        let t = i as f32 / RATE as f32;
        let attack = (t / 0.004).min(1.0);
        let mut v = 0.0;
        for (k, (mult, amp)) in PARTIALS.iter().enumerate() {
            // higher partials die faster
            let decay = (-t * (5.0 + 6.0 * k as f32) / len_s * 1.6).exp();
            v += amp * decay * (TAU * freq * mult * t).sin();
        }
        *out += gain * attack * v;
    }
}

/// Soft triangle tone with a fast fade, for the failure sound.
fn blip(samples: &mut [f32], start_s: f32, freq: f32, len_s: f32, gain: f32) {
    let first = (start_s * RATE as f32) as usize;
    let n = (len_s * RATE as f32) as usize;
    for i in 0..n {
        let Some(out) = samples.get_mut(first + i) else {
            break;
        };
        let t = i as f32 / RATE as f32;
        let ph = (freq * t).fract();
        let tri = 4.0 * (ph - 0.5).abs() - 1.0;
        let env = (t / 0.01).min(1.0) * (1.0 - t / len_s).max(0.0).powi(2);
        *out += gain * env * tri;
    }
}

pub fn synth(kind: Outcome) -> Vec<i16> {
    let (len, mut buf) = match kind {
        Outcome::Info => (1.1, vec![]),
        Outcome::Success => (0.9, vec![]),
        Outcome::Failure => (0.7, vec![]),
    };
    buf.resize((len * RATE as f32) as usize, 0.0f32);
    match kind {
        // "ding-dong": a high then a lower bell
        Outcome::Info => {
            bell(&mut buf, 0.0, 880.0, 0.7, 0.30);
            bell(&mut buf, 0.28, 659.3, 0.8, 0.30);
        }
        // rising major arpeggio
        Outcome::Success => {
            for (i, f) in [523.3, 659.3, 784.0, 1046.5].into_iter().enumerate() {
                bell(&mut buf, i as f32 * 0.09, f, 0.45, 0.22);
            }
        }
        // two falling soft tones
        Outcome::Failure => {
            blip(&mut buf, 0.0, 330.0, 0.28, 0.35);
            blip(&mut buf, 0.20, 247.0, 0.45, 0.35);
        }
    }
    let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let norm = (0.8 / peak).min(1.0);
    buf.iter()
        .map(|v| (v * norm * i16::MAX as f32) as i16)
        .collect()
}

pub fn wav(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

/// Effects beside the notification chimes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fx {
    /// Engine rumble for the rocket's lift-off.
    Launch,
    /// An explosion on the on-fire screen.
    Boom,
}

fn noise(seed: u32) -> impl FnMut() -> f32 {
    let mut s = seed | 1;
    move || {
        s ^= s << 13;
        s ^= s >> 17;
        s ^= s << 5;
        (s as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

pub fn synth_fx(kind: Fx) -> Vec<i16> {
    let len = match kind {
        Fx::Boom => 1.1,
        Fx::Launch => 2.4,
    };
    let n = (len * RATE as f32) as usize;
    let mut buf = vec![0.0f32; n];
    let mut rnd = noise(match kind {
        Fx::Boom => 7,
        Fx::Launch => 19,
    });
    let mut lp = 0.0f32;
    for (i, out) in buf.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let v = match kind {
            Fx::Boom => {
                // noise through a low-pass that closes as the blast dies, plus a sub thump
                let a = 0.25 * (-t * 3.0).exp() + 0.015;
                lp += (rnd() - lp) * a;
                lp * (-t * 3.2).exp() * 1.6 + (TAU * 52.0 * t).sin() * (-t * 8.0).exp() * 0.7
            }
            Fx::Launch => {
                // ignition crackle, then a swelling rumble that brightens as it climbs
                let a = 0.03 + 0.10 * (t / len);
                lp += (rnd() - lp) * a;
                let swell = (t / 0.7).min(1.0) * (1.0 - ((t - 1.6) / 0.8).clamp(0.0, 1.0));
                let crackle = if t < 0.5 && rnd() > 0.93 {
                    rnd() * 0.8
                } else {
                    0.0
                };
                lp * 1.9 * swell
                    + crackle * (1.0 - t / 0.5).max(0.0)
                    + (TAU * 46.0 * t).sin() * 0.25 * swell
            }
        };
        *out = v * (t / 0.006).min(1.0) * (((len - t) / 0.05).clamp(0.0, 1.0));
    }
    let peak = buf.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let norm = 0.8 / peak;
    buf.iter()
        .map(|v| (v * norm * i16::MAX as f32) as i16)
        .collect()
}

pub struct Sounds {
    player: Option<(&'static str, &'static [&'static str])>,
    dir: PathBuf,
}

impl Sounds {
    /// `None` when sound is disabled or no player exists.
    pub fn new() -> Option<Self> {
        if std::env::var("DINGDONG_SOUND").is_ok_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
        {
            return None;
        }
        const PLAYERS: [(&str, &[&str]); 4] = [
            ("paplay", &[]),
            ("pw-play", &[]),
            ("aplay", &["-q"]),
            ("afplay", &[]),
        ];
        let player = PLAYERS.into_iter().find(|(bin, _)| on_path(bin))?;
        let dir = std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache")))
            .unwrap_or_else(std::env::temp_dir)
            .join("dingdong");
        std::fs::create_dir_all(&dir).ok()?;
        Some(Self {
            player: Some(player),
            dir,
        })
    }

    /// The cached WAV for `name`, synthesized on first use.
    fn file(&self, name: &str, make: impl FnOnce() -> Vec<i16>) -> Option<PathBuf> {
        let path = self.dir.join(format!("{name}-v{VERSION}.wav"));
        if !path.exists() {
            // write-then-rename so a player never reads a half-written file
            let tmp = path.with_extension("tmp");
            std::fs::File::create(&tmp)
                .ok()?
                .write_all(&wav(&make()))
                .ok()?;
            std::fs::rename(&tmp, &path).ok()?;
        }
        Some(path)
    }

    pub fn play(&self, kind: Outcome) {
        let name = match kind {
            Outcome::Info => "info",
            Outcome::Success => "success",
            Outcome::Failure => "failure",
        };
        self.play_file(self.file(name, || synth(kind)));
    }

    pub fn play_fx(&self, kind: Fx) {
        let name = match kind {
            Fx::Launch => "launch",
            Fx::Boom => "boom",
        };
        self.play_file(self.file(name, || synth_fx(kind)));
    }

    /// Fire and forget; reaps the child on a throwaway thread.
    fn play_file(&self, file: Option<PathBuf>) {
        let (Some((bin, args)), Some(file)) = (self.player, file) else {
            return;
        };
        if let Ok(mut child) = Command::new(bin)
            .args(args)
            .arg(file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_audible_bounded_and_ends_quietly() {
        for k in [Outcome::Info, Outcome::Success, Outcome::Failure] {
            let s = synth(k);
            let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!(peak > 10_000, "{k:?} too quiet: {peak}");
            assert!(peak < 30_000, "{k:?} too loud (no headroom): {peak}");
            let tail = &s[s.len() - 441..];
            assert!(
                tail.iter().all(|v| v.unsigned_abs() < 600),
                "{k:?} ends with a click"
            );
            assert!(s.len() < RATE as usize * 2, "{k:?} too long");
        }
    }

    #[test]
    fn effects_are_loud_bounded_and_end_cleanly() {
        for k in [Fx::Launch, Fx::Boom] {
            let s = synth_fx(k);
            let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
            assert!((20_000..30_000).contains(&peak), "{k:?} peak {peak}");
            assert!(s.len() < RATE as usize * 3);
            assert!(
                s[s.len() - 40..].iter().all(|v| v.unsigned_abs() < 300),
                "{k:?} ends with a click"
            );
        }
    }

    #[test]
    fn wav_header_is_valid_pcm() {
        let w = wav(&[0, 1, -1, 2]);
        assert_eq!(&w[0..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(
            u32::from_le_bytes(w[4..8].try_into().unwrap()) as usize,
            w.len() - 8
        );
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 8);
        assert_eq!(w.len(), 44 + 8);
    }
}
