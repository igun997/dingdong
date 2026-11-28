//! Tiny software rasterizer for the tray icon: fills only, non-zero winding, 4x4 supersampling.

use dingdong_lottie::{DrawOp, Paint};

const SS: usize = 4;

pub fn bounds(ops: &[DrawOp]) -> (f32, f32, f32, f32) {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for p in ops.iter().flat_map(|o| &o.pts) {
        b = (b.0.min(p[0]), b.1.min(p[1]), b.2.max(p[0]), b.3.max(p[1]));
    }
    b
}

fn winding(pts: &[[f32; 2]], x: f32, y: f32) -> i32 {
    let mut w = 0;
    for i in 0..pts.len() {
        let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
        let side = (b[0] - a[0]) * (y - a[1]) - (x - a[0]) * (b[1] - a[1]);
        if a[1] <= y {
            if b[1] > y && side > 0.0 {
                w += 1;
            }
        } else if b[1] <= y && side < 0.0 {
            w -= 1;
        }
    }
    w
}

/// `size`x`size` ARGB32 in network byte order (bytes A, R, G, B), the art fitted into `view`
/// (x0, y0, x1, y1) with a little margin and centered.
pub fn argb(ops: &[DrawOp], view: (f32, f32, f32, f32), size: usize) -> Vec<u8> {
    let (w, h) = (view.2 - view.0, view.3 - view.1);
    let side = w.max(h) * 1.08;
    let k = size as f32 / side;
    let (cx, cy) = ((view.0 + view.2) / 2.0, (view.1 + view.3) / 2.0);
    // pixel -> comp coords
    let to_comp = |px: f32, py: f32| {
        [
            cx + (px - size as f32 / 2.0) / k,
            cy + (py - size as f32 / 2.0) / k,
        ]
    };

    let fills: Vec<&DrawOp> = ops
        .iter()
        .filter(|o| o.paint == Paint::Fill && o.pts.len() >= 3)
        .collect();
    let mut out = vec![0u8; size * size * 4];
    for py in 0..size {
        for px in 0..size {
            let (mut acc_a, mut acc_rgb) = (0.0f32, [0.0f32; 3]);
            for op in &fills {
                let mut inside = 0;
                for sy in 0..SS {
                    for sx in 0..SS {
                        let p = to_comp(
                            px as f32 + (sx as f32 + 0.5) / SS as f32,
                            py as f32 + (sy as f32 + 0.5) / SS as f32,
                        );
                        if winding(&op.pts, p[0], p[1]) != 0 {
                            inside += 1;
                        }
                    }
                }
                let a = op.alpha * inside as f32 / (SS * SS) as f32;
                if a <= 0.0 {
                    continue;
                }
                for c in 0..3 {
                    acc_rgb[c] = acc_rgb[c] * (1.0 - a) + op.rgb[c] * a;
                }
                acc_a = acc_a * (1.0 - a) + a;
            }
            if acc_a > 0.0 {
                let i = (py * size + px) * 4;
                out[i] = (acc_a * 255.0).round() as u8;
                for c in 0..3 {
                    out[i + 1 + c] = ((acc_rgb[c] / acc_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            }
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= u32::from(b);
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// An uncompressed (stored-deflate) RGBA PNG from `argb` pixels: tray hosts that want an icon file
/// instead of raw pixels get one without pulling in an image crate.
pub fn png(argb: &[u8], size: usize) -> Vec<u8> {
    let mut raw = Vec::with_capacity(size * (size * 4 + 1));
    for row in argb.chunks_exact(size * 4) {
        raw.push(0); // filter: none
        for px in row.as_chunks::<4>().0 {
            raw.extend_from_slice(&[px[1], px[2], px[3], px[0]]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + u32::from(v)) % 65_521;
        b = (b + a) % 65_521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&(size as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f32, y0: f32, x1: f32, y1: f32, rgb: [f32; 3]) -> DrawOp {
        DrawOp {
            paint: Paint::Fill,
            pts: vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
            closed: true,
            rgb,
            alpha: 1.0,
        }
    }

    #[test]
    fn fills_inside_leaves_margin_transparent_and_keeps_color() {
        let ops = vec![square(0.0, 0.0, 100.0, 100.0, [1.0, 0.0, 0.0])];
        let px = argb(&ops, bounds(&ops), 20);
        let at = |x: usize, y: usize| &px[(y * 20 + x) * 4..(y * 20 + x) * 4 + 4];
        assert_eq!(at(10, 10), [255, 255, 0, 0]); // opaque red, A R G B
        assert!(at(0, 0)[0] < 40, "corner is mostly margin"); // only a sliver of the art reaches the corner pixel
    }

    #[test]
    fn later_ops_cover_earlier_and_edges_are_antialiased() {
        let ops = vec![
            square(0.0, 0.0, 100.0, 100.0, [0.0, 0.0, 1.0]),
            square(25.0, 25.0, 75.5, 75.5, [0.0, 1.0, 0.0]),
        ];
        let px = argb(&ops, bounds(&ops), 40);
        let at = |x: usize, y: usize| &px[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
        assert_eq!(at(20, 20), [255, 0, 255, 0]);
        // somewhere along the inner square's edge there is a blended pixel
        let blended = (0..40).any(|x| {
            let p = at(x, 20);
            p[2] > 20 && p[2] < 235
        });
        assert!(blended);
    }

    #[test]
    fn png_has_valid_chunks_and_known_crc() {
        // CRC-32 of "123456789" is the standard check value
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let px = argb(
            &[square(0.0, 0.0, 10.0, 10.0, [1.0, 1.0, 1.0])],
            (0.0, 0.0, 10.0, 10.0),
            8,
        );
        let p = png(&px, 8);
        assert_eq!(&p[..8], b"\x89PNG\r\n\x1a\n");
        let mut i = 8;
        let mut kinds = Vec::new();
        while i < p.len() {
            let len = u32::from_be_bytes(p[i..i + 4].try_into().unwrap()) as usize;
            let body = &p[i + 4..i + 8 + len];
            let crc = u32::from_be_bytes(p[i + 8 + len..i + 12 + len].try_into().unwrap());
            assert_eq!(crc32(body), crc, "bad crc in {:?}", &body[..4]);
            kinds.push(body[..4].to_vec());
            i += 12 + len;
        }
        assert_eq!(
            kinds,
            [b"IHDR".to_vec(), b"IDAT".to_vec(), b"IEND".to_vec()]
        );
    }
}
