//! Sprite sheets made by `assets/fx/gen.js` (Codixel): the rocket's build / idle / launch / flight /
//! landing, and the on-fire explosions and flames. `sprites.json` says how each sheet is laid out.

use std::sync::Arc;

use gpui::{Image, ImageFormat};
use serde::Deserialize;

#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Layout {
    pub cols: usize,
    pub frames: usize,
    /// Cell width in pixels.
    pub cell: f32,
    /// Cell height in pixels.
    pub cell_h: f32,
    #[serde(default)]
    pub fps: f32,
}

#[derive(Debug, Deserialize)]
struct Meta {
    #[allow(dead_code)]
    rocket_cell: f32,
    headings: usize,
    lift: f32,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    #[serde(rename = "rocket-idle")]
    idle: Layout,
    #[serde(rename = "rocket-construct")]
    construct: Layout,
    #[serde(rename = "rocket-launch")]
    launch: Layout,
    #[serde(rename = "rocket-flight")]
    flight: Layout,
    #[serde(rename = "rocket-descent")]
    descent: Layout,
    #[serde(rename = "rocket-land")]
    land: Layout,
    #[serde(rename = "fx-explosion")]
    explosion: Layout,
    #[serde(rename = "fx-fire")]
    fire: Layout,
    meta: Meta,
}

pub struct Sheet {
    pub image: Arc<Image>,
    pub layout: Layout,
}

impl Sheet {
    /// Top-left of frame `i` inside the sheet, in pixels.
    pub fn origin(&self, i: usize) -> (f32, f32) {
        let l = &self.layout;
        let i = i.min(l.frames.saturating_sub(1));
        ((i % l.cols) as f32 * l.cell, (i / l.cols) as f32 * l.cell_h)
    }

    /// Whole sheet, pixels.
    pub fn size(&self) -> (f32, f32) {
        let l = &self.layout;
        (
            l.cols as f32 * l.cell,
            l.frames.div_ceil(l.cols) as f32 * l.cell_h,
        )
    }
}

pub struct Sprites {
    pub idle: Sheet,
    pub construct: Sheet,
    pub launch: Sheet,
    pub flight: Sheet,
    pub descent: Sheet,
    pub land: Sheet,
    pub explosion: Sheet,
    pub fire: Sheet,
    pub headings: usize,
    /// How far the rocket is raised inside the launch/land cells, px.
    pub lift: f32,
}

fn sheet(png: &'static [u8], layout: Layout) -> Sheet {
    Sheet {
        image: Arc::new(Image::from_bytes(ImageFormat::Png, png.to_vec())),
        layout,
    }
}

impl Sprites {
    pub fn load() -> Self {
        let m: Manifest = serde_json::from_str(include_str!("../assets/sprites.json"))
            .expect("embedded sprites.json");
        Self {
            idle: sheet(include_bytes!("../assets/rocket-idle.png"), m.idle),
            construct: sheet(
                include_bytes!("../assets/rocket-construct.png"),
                m.construct,
            ),
            launch: sheet(include_bytes!("../assets/rocket-launch.png"), m.launch),
            flight: sheet(include_bytes!("../assets/rocket-flight.png"), m.flight),
            descent: sheet(include_bytes!("../assets/rocket-descent.png"), m.descent),
            land: sheet(include_bytes!("../assets/rocket-land.png"), m.land),
            explosion: sheet(include_bytes!("../assets/fx-explosion.png"), m.explosion),
            fire: sheet(include_bytes!("../assets/fx-fire.png"), m.fire),
            headings: m.meta.headings,
            lift: m.meta.lift,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_matches_the_embedded_sheets() {
        // dimensions come from the PNG header (IHDR width/height, big endian at bytes 16..24)
        let dims = |png: &[u8]| {
            (
                u32::from_be_bytes(png[16..20].try_into().unwrap()) as f32,
                u32::from_be_bytes(png[20..24].try_into().unwrap()) as f32,
            )
        };
        let m: Manifest = serde_json::from_str(include_str!("../assets/sprites.json")).unwrap();
        let rocket = [
            (
                include_bytes!("../assets/rocket-idle.png").as_slice(),
                m.idle,
            ),
            (
                include_bytes!("../assets/rocket-construct.png").as_slice(),
                m.construct,
            ),
            (
                include_bytes!("../assets/rocket-launch.png").as_slice(),
                m.launch,
            ),
            (
                include_bytes!("../assets/rocket-flight.png").as_slice(),
                m.flight,
            ),
            (
                include_bytes!("../assets/rocket-descent.png").as_slice(),
                m.descent,
            ),
            (
                include_bytes!("../assets/rocket-land.png").as_slice(),
                m.land,
            ),
        ];
        for (png, l) in rocket {
            let (w, h) = dims(png);
            assert_eq!(l.cell, m.meta.rocket_cell);
            assert_eq!(
                (w, h),
                (
                    l.cols as f32 * l.cell,
                    l.frames.div_ceil(l.cols) as f32 * l.cell_h
                )
            );
        }
        for (png, l) in [
            (
                include_bytes!("../assets/fx-explosion.png").as_slice(),
                m.explosion,
            ),
            (include_bytes!("../assets/fx-fire.png").as_slice(), m.fire),
        ] {
            let (w, h) = dims(png);
            assert_eq!(
                (w, h),
                (
                    l.cols as f32 * l.cell,
                    l.frames.div_ceil(l.cols) as f32 * l.cell_h
                )
            );
        }
        assert_eq!(m.flight.frames, 3 * m.meta.headings);
    }
}
