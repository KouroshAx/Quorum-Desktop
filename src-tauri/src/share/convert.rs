//! Screen pixels (BGRA) to the planar-ish NV12 format that video encoders take, scaling down on the way.
//! BT.709 colours, limited range, which is what a browser assumes for HD video. Plain arithmetic on the
//! CPU, spread over all cores with rayon; no platform code, so it is tested on its own.

use rayon::prelude::*;

/// An NV12 picture: `w * h` luma bytes, then `w * h / 2` bytes of interleaved U and V.
pub struct Nv12 {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Nv12 {
    pub fn new(w: usize, h: usize) -> Self {
        Self { w, h, data: vec![0; w * h * 3 / 2] }
    }
}

/// The size to encode at: the source size shrunk to fit inside `max_w` x `max_h` (never enlarged), keeping
/// the shape, with even sides because the chroma planes are half size.
pub fn target_size(src_w: usize, src_h: usize, max_w: usize, max_h: usize) -> (usize, usize) {
    if src_w == 0 || src_h == 0 {
        return (2, 2);
    }
    let scale = (max_w as f64 / src_w as f64).min(max_h as f64 / src_h as f64).min(1.0);
    let w = ((src_w as f64 * scale).round() as usize) & !1;
    let h = ((src_h as f64 * scale).round() as usize) & !1;
    (w.max(2), h.max(2))
}

#[inline]
fn yuv(r: i32, g: i32, b: i32) -> (u8, u8, u8) {
    let y = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
    let u = ((-26 * r - 86 * g + 112 * b + 128) >> 8) + 128; // coefficients sum to 0: greys stay at 128
    let v = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
    (y.clamp(16, 235) as u8, u.clamp(16, 240) as u8, v.clamp(16, 240) as u8)
}

/// Convert and scale. `src` is tightly packed BGRA, `sw` x `sh`. `dst` has the target size.
pub fn bgra_to_nv12(src: &[u8], sw: usize, sh: usize, dst: &mut Nv12) {
    let (dw, dh) = (dst.w, dst.h);
    if src.len() < sw * sh * 4 || dw < 2 || dh < 2 || sw == 0 || sh == 0 {
        return;
    }
    let (y_plane, uv_plane) = dst.data.split_at_mut(dw * dh);

    // Source column boundaries for each destination column (box filter).
    let xs: Vec<usize> = (0..=dw).map(|x| x * sw / dw).collect();

    // Two destination rows at a time, because one row of chroma covers two rows of luma.
    y_plane
        .par_chunks_mut(dw * 2)
        .zip(uv_plane.par_chunks_mut(dw))
        .enumerate()
        .for_each(|(pair, (y_rows, uv_row))| {
            let mut rgb = vec![[0i32; 3]; dw * 2];
            for r in 0..2 {
                let dy = pair * 2 + r;
                let sy0 = dy * sh / dh;
                let sy1 = (((dy + 1) * sh / dh).max(sy0 + 1)).min(sh);
                for dx in 0..dw {
                    let (sx0, sx1) = (xs[dx], xs[dx + 1].max(xs[dx] + 1).min(sw));
                    let (mut sr, mut sg, mut sb) = (0i32, 0i32, 0i32);
                    for sy in sy0..sy1 {
                        let row = &src[(sy * sw + sx0) * 4..(sy * sw + sx1) * 4];
                        for px in row.chunks_exact(4) {
                            sb += px[0] as i32;
                            sg += px[1] as i32;
                            sr += px[2] as i32;
                        }
                    }
                    let n = ((sy1 - sy0) * (sx1 - sx0)) as i32;
                    rgb[r * dw + dx] = [(sr + n / 2) / n, (sg + n / 2) / n, (sb + n / 2) / n];
                }
            }
            for r in 0..2 {
                for dx in 0..dw {
                    let c = rgb[r * dw + dx];
                    y_rows[r * dw + dx] = yuv(c[0], c[1], c[2]).0;
                }
            }
            for cx in 0..dw / 2 {
                let (mut r, mut g, mut b) = (0, 0, 0);
                for row in 0..2 {
                    for col in 0..2 {
                        let c = rgb[row * dw + cx * 2 + col];
                        r += c[0];
                        g += c[1];
                        b += c[2];
                    }
                }
                let (_, u, v) = yuv((r + 2) / 4, (g + 2) / 4, (b + 2) / 4);
                uv_row[cx * 2] = u;
                uv_row[cx * 2 + 1] = v;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid(w: usize, h: usize, b: u8, g: u8, r: u8) -> Vec<u8> {
        (0..w * h).flat_map(|_| [b, g, r, 255]).collect()
    }

    #[test]
    fn sizes_fit_keep_shape_and_are_even() {
        assert_eq!(target_size(1920, 1080, 1920, 1080), (1920, 1080));
        assert_eq!(target_size(3840, 2160, 1920, 1080), (1920, 1080));
        assert_eq!(target_size(3440, 1440, 1920, 1080), (1920, 804));
        assert_eq!(target_size(800, 600, 1920, 1080), (800, 600), "never enlarged");
        assert_eq!(target_size(1001, 701, 4000, 4000), (1000, 700), "odd sizes become even");
        let (w, h) = target_size(2561, 1441, 1280, 720);
        assert!(w % 2 == 0 && h % 2 == 0 && w <= 1280 && h <= 720);
    }

    #[test]
    fn white_black_and_red() {
        for (b, g, r, want) in [(255u8, 255u8, 255u8, (235u8, 128u8, 128u8)), (0, 0, 0, (16, 128, 128))] {
            let src = solid(8, 8, b, g, r);
            let mut out = Nv12::new(8, 8);
            bgra_to_nv12(&src, 8, 8, &mut out);
            assert_eq!(out.data[0], want.0);
            assert_eq!(out.data[64], want.1);
            assert_eq!(out.data[65], want.2);
        }
        // Red: luma about 63, V at the top of the range.
        let src = solid(8, 8, 0, 0, 255);
        let mut out = Nv12::new(8, 8);
        bgra_to_nv12(&src, 8, 8, &mut out);
        assert!((out.data[0] as i32 - 63).abs() <= 1, "red luma {}", out.data[0]);
        assert!(out.data[65] >= 238, "red V {}", out.data[65]);
        assert!((out.data[64] as i32 - 102).abs() <= 1, "red U {}", out.data[64]); // BT.709 red has Cb of about 102
    }

    #[test]
    fn downscale_averages_the_box() {
        // Left half white, right half black, scaled 16x8 -> 4x2: columns 0-1 white, 2-3 black.
        let mut src = Vec::new();
        for _ in 0..8 {
            for x in 0..16 {
                let v = if x < 8 { 255 } else { 0 };
                src.extend([v, v, v, 255]);
            }
        }
        let mut out = Nv12::new(4, 2);
        bgra_to_nv12(&src, 16, 8, &mut out);
        assert_eq!(&out.data[0..4], &[235, 235, 16, 16]);
        assert_eq!(&out.data[4..8], &[235, 235, 16, 16]);
        // A box straddling the edge averages to mid-grey.
        // 5 -> 2 columns: the first box covers source columns 0-1 (one white, one black).
        let mut out2 = Nv12::new(2, 2);
        let mut src2 = Vec::new();
        for _ in 0..2 {
            for x in 0..5 {
                let v = if x < 1 { 255 } else { 0 };
                src2.extend([v, v, v, 255]);
            }
        }
        bgra_to_nv12(&src2, 5, 2, &mut out2);
        assert!(out2.data[0] > 100 && out2.data[0] < 200, "edge pixel {}", out2.data[0]);
        assert_eq!(out2.data[1], 16, "the second box is all black");
    }

    #[test]
    fn full_hd_frame_is_fast_enough() {
        let src = solid(1920, 1080, 30, 90, 200);
        let mut out = Nv12::new(1280, 720);
        let t = std::time::Instant::now();
        for _ in 0..10 {
            bgra_to_nv12(&src, 1920, 1080, &mut out);
        }
        let per = t.elapsed().as_secs_f64() * 100.0;
        println!("1080p -> 720p conversion: {per:.1} ms per frame");
        assert!(per < 60.0, "far too slow: {per} ms");
    }
}
