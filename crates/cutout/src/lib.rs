//! Finds what a photo is about, so that a sticker can be cut out of it without
//! drawing. Everything happens on the device: the photo is sent nowhere.
//!
//! The network is the small U²-Net by Xuebin Qin and others (Apache 2.0,
//! <https://github.com/xuebinqin/U-2-Net>), in the ONNX form that rembg uses.
//! It looks at 320 x 320 pixels. The rough shape it finds is then fitted to the
//! edges in the photo with a guided filter (He, Sun and Tang, 2010).

use std::sync::OnceLock;

use tract::prelude::*;

const NETWORK: &[u8] = include_bytes!("../u2netp.onnx");
const LOOK: usize = 320;
/// Larger photos gain nothing: a sticker is 384 pixels wide.
pub const MAX_SIDE: usize = 1024;

type Planes = [Vec<f32>; 3];

/// How much each pixel belongs to the subject, from 0 to 255, or `None` if
/// nothing stands out. `rgb` has three bytes per pixel.
pub fn subject(rgb: &[u8], width: usize, height: usize) -> Result<Option<Vec<u8>>, String> {
    if width == 0 || height == 0 || width.max(height) > MAX_SIDE || rgb.len() != width * height * 3 {
        return Err("this picture has the wrong size".into());
    }
    let photo: Planes = std::array::from_fn(|c| rgb.iter().skip(c).step_by(3).map(|v| f32::from(*v) / 255.).collect());
    let small = photo.each_ref().map(|p| resize(p, width, height, LOOK, LOOK));
    let Some(rough) = look(&small).map_err(|e| format!("{e:#}"))? else {
        return Ok(None);
    };
    let mask = resize(&largest(rough), LOOK, LOOK, width, height);
    let reach = (width.max(height) / 60).max(2);
    let mut mask = guided(&photo, &mask, width, height, reach);
    for v in &mut mask {
        let t = ((*v - 0.3) / 0.4).clamp(0., 1.);
        *v = t * t * (3. - 2. * t);
    }
    let share = mask.iter().sum::<f32>() / mask.len() as f32;
    if !(0.004..0.985).contains(&share) {
        return Ok(None);
    }
    Ok(Some(mask.iter().map(|v| (v * 255.).round() as u8).collect()))
}

/// Runs the network. Loading it takes a moment, so that happens once.
fn look(photo: &Planes) -> anyhow::Result<Option<Vec<f32>>> {
    static READY: OnceLock<Result<Runnable, String>> = OnceLock::new();
    let network = READY
        .get_or_init(|| {
            let load = || {
                let mut network = tract::onnx()?.load_buffer(NETWORK)?;
                network.set_input_fact(0, "1,3,320,320,f32")?;
                network.into_model()?.into_runnable()
            };
            load().map_err(|e: anyhow::Error| format!("{e:#}"))
        })
        .as_ref()
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    // The same scaling as when the network was trained.
    let brightest = photo.iter().flatten().fold(1e-6f32, |a, b| a.max(*b));
    let input: Vec<f32> = photo
        .iter()
        .zip([(0.485, 0.229), (0.456, 0.224), (0.406, 0.225)])
        .flat_map(|(plane, (mean, spread))| plane.iter().map(move |v| (v / brightest - mean) / spread))
        .collect();
    let result = network.run([Tensor::from_slice(&[1, 3, LOOK, LOOK], &input)?])?;
    let found = result.first().ok_or_else(|| anyhow::anyhow!("no answer"))?.as_slice::<f32>()?;
    let (low, high) = found.iter().fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    if !high.is_finite() || high < 0.4 || high - low < 0.2 {
        return Ok(None);
    }
    Ok(Some(found.iter().map(|v| (v - low) / (high - low)).collect()))
}

/// Drops loose specks, but keeps a second person or animal.
fn largest(mut mask: Vec<f32>) -> Vec<f32> {
    let mut part = vec![0usize; mask.len()];
    let mut sizes = vec![0usize];
    let mut todo = Vec::new();
    for start in 0..mask.len() {
        if mask[start] < 0.3 || part[start] != 0 {
            continue;
        }
        let name = sizes.len();
        sizes.push(0);
        part[start] = name;
        todo.push(start);
        while let Some(at) = todo.pop() {
            sizes[name] += 1;
            let (x, y) = (at % LOOK, at / LOOK);
            for (near, ok) in [
                (at.wrapping_sub(1), x > 0),
                (at + 1, x + 1 < LOOK),
                (at.wrapping_sub(LOOK), y > 0),
                (at + LOOK, y + 1 < LOOK),
            ] {
                if ok && mask[near] >= 0.3 && part[near] == 0 {
                    part[near] = name;
                    todo.push(near);
                }
            }
        }
    }
    let most = sizes.iter().max().copied().unwrap_or(0);
    for (v, name) in mask.iter_mut().zip(part) {
        if name != 0 && sizes[name] * 8 < most {
            *v = 0.;
        }
    }
    mask
}

/// Smooth in both directions: averages when shrinking, blends when growing.
fn resize(from: &[f32], w: usize, h: usize, to_w: usize, to_h: usize) -> Vec<f32> {
    fn line(n: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
        let step = n as f32 / to as f32;
        let reach = step.max(1.);
        (0..to)
            .map(|i| {
                let middle = (i as f32 + 0.5) * step - 0.5;
                let first = (middle - reach).ceil().max(0.) as usize;
                let last = ((middle + reach).floor() as usize).min(n - 1);
                let mut share: Vec<f32> =
                    (first..=last).map(|j| (1. - (j as f32 - middle).abs() / reach).max(0.)).collect();
                let sum: f32 = share.iter().sum();
                share.iter_mut().for_each(|s| *s /= sum);
                (first, share)
            })
            .collect()
    }
    let across = line(w, to_w);
    let mut wide = Vec::with_capacity(to_w * h);
    for row in from.chunks_exact(w) {
        wide.extend(
            across.iter().map(|(first, share)| share.iter().zip(&row[*first..]).map(|(s, v)| s * v).sum::<f32>()),
        );
    }
    let mut out = vec![0f32; to_w * to_h];
    for (row, (first, share)) in out.chunks_exact_mut(to_w).zip(line(h, to_h)) {
        for (i, s) in share.iter().enumerate() {
            let line = &wide[(first + i) * to_w..][..to_w];
            row.iter_mut().zip(line).for_each(|(o, v)| *o += s * v);
        }
    }
    out
}

/// The average around every pixel, however large the reach.
fn average(from: &[f32], w: usize, h: usize, reach: usize) -> Vec<f32> {
    fn pass(from: &[f32], w: usize, h: usize, reach: usize) -> Vec<f32> {
        // Writes the result turned on its side, so that two passes undo that.
        let mut out = vec![0f32; from.len()];
        for (y, row) in from.chunks_exact(w).enumerate() {
            let mut sum: f64 = row[..reach.min(w)].iter().map(|v| f64::from(*v)).sum();
            for x in 0..w {
                if x + reach < w {
                    sum += f64::from(row[x + reach]);
                }
                if x > reach {
                    sum -= f64::from(row[x - reach - 1]);
                }
                let count = (x + reach).min(w - 1) - x.saturating_sub(reach) + 1;
                out[x * h + y] = (sum / count as f64) as f32;
            }
        }
        out
    }
    pass(&pass(from, w, h, reach), h, w, reach)
}

/// Moves the edges of `mask` to the edges in the photo.
fn guided(photo: &Planes, mask: &[f32], w: usize, h: usize, reach: usize) -> Vec<f32> {
    const CALM: f32 = 1e-4;
    let mean = |v: &[f32]| average(v, w, h, reach);
    let times = |a: &[f32], b: &[f32]| mean(&a.iter().zip(b).map(|(a, b)| a * b).collect::<Vec<_>>());
    let colour = photo.each_ref().map(|p| mean(p));
    let level = mean(mask);
    let with = photo.each_ref().map(|p| times(p, mask));
    let pairs = [(0, 0), (0, 1), (0, 2), (1, 1), (1, 2), (2, 2)].map(|(a, b)| (a, b, times(&photo[a], &photo[b])));
    let mut slope: Planes = std::array::from_fn(|_| vec![0f32; mask.len()]);
    let mut base = vec![0f32; mask.len()];
    for i in 0..mask.len() {
        let [rr, rg, rb, gg, gb, bb] =
            pairs.each_ref().map(|(a, b, p)| p[i] - colour[*a][i] * colour[*b][i] + if a == b { CALM } else { 0. });
        let cov: [f32; 3] = std::array::from_fn(|c| with[c][i] - colour[c][i] * level[i]);
        // The inverse of a symmetric 3 x 3 matrix.
        let (a, b, c) = (gg * bb - gb * gb, rb * gb - rg * bb, rg * gb - rb * gg);
        let (d, e, f) = (rr * bb - rb * rb, rg * rb - rr * gb, rr * gg - rg * rg);
        let size = rr * a + rg * b + rb * c;
        let s = if size.abs() < 1e-14 {
            [0.; 3]
        } else {
            [
                (a * cov[0] + b * cov[1] + c * cov[2]) / size,
                (b * cov[0] + d * cov[1] + e * cov[2]) / size,
                (c * cov[0] + e * cov[1] + f * cov[2]) / size,
            ]
        };
        base[i] = level[i] - (0..3).map(|c| s[c] * colour[c][i]).sum::<f32>();
        for c in 0..3 {
            slope[c][i] = s[c];
        }
    }
    let slope = slope.each_ref().map(|p| mean(p));
    let base = mean(&base);
    (0..mask.len()).map(|i| (base[i] + (0..3).map(|c| slope[c][i] * photo[c][i]).sum::<f32>()).clamp(0., 1.)).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A bright ball on a dark, uneven floor.
    fn ball(w: usize, h: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 / w as f32 - 0.5).powi(2) * (w as f32 / h as f32).powi(2)
                    + (y as f32 / h as f32 - 0.5).powi(2))
                .sqrt();
                let floor = 40 + (y * 40 / h) as u8 + ((x * 7 + y * 13) % 5) as u8;
                out.extend(if d < 0.25 {
                    let light = 1. - d;
                    [(250. * light) as u8, (90. * light) as u8, 30]
                } else {
                    [floor / 2, floor, floor / 2 + 20]
                });
            }
        }
        out
    }

    #[test]
    fn finds_a_ball() {
        let (w, h) = (480, 360);
        let mask = subject(&ball(w, h), w, h).unwrap().unwrap();
        let at = |x: usize, y: usize| mask[y * w + x];
        assert!(at(240, 180) > 250, "the middle belongs to it");
        assert!(at(240, 110) > 200 && at(240, 70) < 30, "the edge is in place");
        assert!(at(5, 5) < 5 && at(470, 350) < 5, "the corners don't");
    }

    #[test]
    fn says_when_nothing_stands_out() {
        let (w, h) = (200, 300);
        assert_eq!(subject(&vec![120; w * h * 3], w, h), Ok(None));
    }

    #[test]
    fn refuses_wrong_sizes() {
        assert!(subject(&[0; 10], 2, 2).is_err());
        assert!(subject(&[], 0, 0).is_err());
        assert!(subject(&vec![0; 1025 * 3], 1025, 1).is_err());
    }

    #[test]
    fn averages_and_resizes() {
        let line: Vec<f32> = (0..12).map(|v| v as f32).collect();
        let near = average(&line, 4, 3, 1);
        assert!((near[5] - 5.).abs() < 1e-5 && (near[0] - 2.5).abs() < 1e-5);
        let same = resize(&[0.7; 35], 7, 5, 3, 11);
        assert!(same.len() == 33 && same.iter().all(|v| (v - 0.7).abs() < 1e-5));
    }
}
