//! YIN pitch contours (SPEC §18.5): 40 ms window, 10 ms hop, 60-500 Hz, threshold 0.15, 5-frame median smoothing.

pub const CONTOUR_RATE: u32 = 16_000;
const WINDOW_MS: usize = 40;
const HOP_MS: usize = 10;
const MIN_HZ: f32 = 60.0;
const MAX_HZ: f32 = 500.0;
const THRESHOLD: f32 = 0.15;
/// Frames more than this far below the loudest frame are not voiced, whatever the dip says.
const VOICED_FLOOR_DB: f32 = 45.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Contour {
    pub hop_ms: u32,
    /// Hz per frame, 0 where unvoiced.
    pub f0: Vec<f32>,
    /// Frame level in dB (RMS over the window; very quiet is about -180).
    pub db: Vec<f32>,
}

impl Contour {
    pub fn is_empty(&self) -> bool {
        self.f0.is_empty()
    }
}

/// Contour of mono samples at [`CONTOUR_RATE`].
pub fn contour(samples: &[f32]) -> Contour {
    let sr = CONTOUR_RATE as usize;
    let win = sr * WINDOW_MS / 1000;
    let hop = sr * HOP_MS / 1000;
    let max_tau = (sr as f32 / MIN_HZ) as usize + 1;
    let min_tau = (sr as f32 / MAX_HZ) as usize;
    if samples.len() < win + hop {
        return Contour { hop_ms: HOP_MS as u32, f0: vec![], db: vec![] };
    }
    let frames = (samples.len() - win) / hop + 1;
    let mut f0 = vec![0f32; frames];
    let mut db = vec![0f32; frames];
    let mut dip = vec![1f32; frames];
    let mut d = vec![0f32; max_tau + 1];
    let mut cmnd = vec![0f32; max_tau + 1];
    for k in 0..frames {
        let start = k * hop;
        let w = &samples[start..start + win];
        let rms = (w.iter().map(|x| x * x).sum::<f32>() / win as f32).sqrt();
        db[k] = 20.0 * (rms + 1e-9).log10();
        if rms < 1e-4 {
            continue;
        }
        // Difference function over the window, reading up to `tau` samples past it (zeros past the end).
        for tau in 1..=max_tau {
            let mut sum = 0f32;
            for j in 0..win {
                let a = samples[start + j];
                let b = samples.get(start + j + tau).copied().unwrap_or(0.0);
                let diff = a - b;
                sum += diff * diff;
            }
            d[tau] = sum;
        }
        // Cumulative mean normalised difference.
        cmnd[0] = 1.0;
        let mut running = 0f32;
        for tau in 1..=max_tau {
            running += d[tau];
            cmnd[tau] = if running > 0.0 { d[tau] * tau as f32 / running } else { 1.0 };
        }
        // First dip under the threshold, followed down to its local minimum.
        let mut tau = min_tau.max(2);
        let mut found = None;
        while tau < max_tau {
            if cmnd[tau] < THRESHOLD {
                while tau + 1 < max_tau && cmnd[tau + 1] < cmnd[tau] {
                    tau += 1;
                }
                found = Some(tau);
                break;
            }
            tau += 1;
        }
        if let Some(t) = found {
            // Parabolic interpolation around the minimum.
            let (a, b, c) = (cmnd[t - 1], cmnd[t], cmnd[(t + 1).min(max_tau)]);
            let denom = a - 2.0 * b + c;
            let shift = if denom.abs() > 1e-9 { 0.5 * (a - c) / denom } else { 0.0 };
            let hz = sr as f32 / (t as f32 + shift.clamp(-1.0, 1.0));
            if (MIN_HZ..=MAX_HZ).contains(&hz) {
                f0[k] = hz;
                dip[k] = b;
            }
        }
    }
    let peak = db.iter().cloned().fold(f32::MIN, f32::max);
    for k in 0..frames {
        if db[k] < peak - VOICED_FLOOR_DB {
            f0[k] = 0.0;
        }
    }
    // 5-frame median over the voiced frames in reach; an isolated voiced frame survives only with a voiced neighbour.
    let raw = f0.clone();
    for k in 0..frames {
        if raw[k] == 0.0 {
            continue;
        }
        let lo = k.saturating_sub(2);
        let hi = (k + 2).min(frames - 1);
        let mut v: Vec<f32> = raw[lo..=hi].iter().copied().filter(|x| *x > 0.0).collect();
        if v.len() < 2 {
            f0[k] = 0.0;
            continue;
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        f0[k] = v[v.len() / 2];
    }
    let _ = dip;
    Contour { hop_ms: HOP_MS as u32, f0, db }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A harmonic, voice-like signal whose F0 follows `f0_at(t)` (Hz, seconds), with an amplitude envelope.
    pub fn voiced(secs: f32, f0_at: impl Fn(f32) -> f32) -> Vec<f32> {
        let sr = CONTOUR_RATE as f32;
        let mut phase = 0f32;
        (0..(secs * sr) as usize)
            .map(|i| {
                let t = i as f32 / sr;
                phase += 2.0 * std::f32::consts::PI * f0_at(t) / sr;
                let env = (t / 0.03).min(1.0) * ((secs - t) / 0.03).clamp(0.0, 1.0);
                env * 0.3 * (phase.sin() + 0.5 * (2.0 * phase).sin() + 0.25 * (3.0 * phase).sin())
            })
            .collect()
    }

    pub fn median_voiced(c: &Contour) -> f32 {
        let mut v: Vec<f32> = c.f0.iter().copied().filter(|x| *x > 0.0).collect();
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }

    #[test]
    fn a_steady_tone_is_tracked_at_its_f0() {
        for hz in [90.0f32, 140.0, 220.0, 330.0, 450.0] {
            let c = contour(&voiced(1.0, |_| hz));
            let voiced_frames = c.f0.iter().filter(|x| **x > 0.0).count();
            assert!(voiced_frames as f32 > c.f0.len() as f32 * 0.9, "{hz}: {voiced_frames}/{}", c.f0.len());
            let m = median_voiced(&c);
            assert!((m - hz).abs() / hz < 0.02, "{hz} tracked as {m}");
        }
    }

    #[test]
    fn a_sweep_is_followed() {
        let c = contour(&voiced(1.5, |t| 100.0 + 100.0 * t)); // 100 -> 250 Hz
        for (frame_s, expect) in [(0.3f32, 130.0f32), (0.75, 175.0), (1.2, 220.0)] {
            let k = (frame_s * 100.0) as usize;
            assert!((c.f0[k] - expect).abs() / expect < 0.05, "at {frame_s}s: {} vs {expect}", c.f0[k]);
        }
    }

    #[test]
    fn silence_and_noise_are_unvoiced() {
        assert!(contour(&vec![0.0; 16000]).f0.iter().all(|x| *x == 0.0));
        let mut seed = 12345u32;
        let noise: Vec<f32> = (0..16000)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                ((seed >> 8) as f32 / 8_388_608.0 - 1.0) * 0.3
            })
            .collect();
        let c = contour(&noise);
        let v = c.f0.iter().filter(|x| **x > 0.0).count();
        assert!(v < c.f0.len() / 10, "{v} of {} noise frames voiced", c.f0.len());
        assert!(contour(&[0.1; 100]).is_empty(), "too short for one frame");
    }

    #[test]
    fn levels_follow_the_signal_and_voicing_stops_at_silence() {
        let mut s = voiced(0.5, |_| 150.0);
        s.extend(vec![0.0; 8000]);
        s.extend(voiced(0.5, |_| 150.0));
        let c = contour(&s);
        let mid = c.f0.len() / 2;
        assert!(c.db[mid] < -60.0 && c.f0[mid] == 0.0, "silent middle: {} dB, {} Hz", c.db[mid], c.f0[mid]);
        assert!(c.db[20] > -30.0 && c.f0[20] > 0.0);
    }
}
