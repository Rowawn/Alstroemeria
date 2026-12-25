//! Comparing a learner's contour with a native one (SPEC §18.5): semitones from each speaker's median, silence trimmed,
//! dynamic time warping in a Sakoe-Chiba band, then intonation, rhythm and overall scores (a practice guide, not a grade).

use crate::contour::Contour;

const SILENCE_DB: f32 = 35.0;
const BAND: f32 = 0.20;
/// Cost of aligning a voiced frame with an unvoiced one, in semitones.
const VOICING_MISMATCH: f32 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    /// Semitones from the speaker's median along the warping path (`None` where unvoiced), for drawing.
    pub native: Vec<Option<f32>>,
    pub user: Vec<Option<f32>>,
    /// Frame level in dB along the path.
    pub native_db: Vec<f32>,
    pub user_db: Vec<f32>,
    pub hop_ms: u32,
    pub intonation: f32,
    pub rhythm: f32,
    pub overall: f32,
}

struct Prepared {
    st: Vec<Option<f32>>,
    db: Vec<f32>,
}

fn prepare(c: &Contour) -> Prepared {
    let peak = c.db.iter().cloned().fold(f32::MIN, f32::max);
    // Digital silence (or a hum far below speech) has nothing to compare.
    if peak < -55.0 {
        return Prepared { st: vec![], db: vec![] };
    }
    let first = c.db.iter().position(|d| *d > peak - SILENCE_DB);
    let last = c.db.iter().rposition(|d| *d > peak - SILENCE_DB);
    let (Some(a), Some(b)) = (first, last) else { return Prepared { st: vec![], db: vec![] } };
    let f0 = &c.f0[a..=b];
    let mut voiced: Vec<f32> = f0.iter().copied().filter(|x| *x > 0.0).collect();
    voiced.sort_by(|x, y| x.partial_cmp(y).unwrap());
    let median = voiced.get(voiced.len() / 2).copied();
    let st = f0.iter().map(|&hz| median.filter(|_| hz > 0.0).map(|m| 12.0 * (hz / m).log2())).collect();
    let st: Vec<Option<f32>> = st;
    if st.iter().filter(|x| x.is_some()).count() < 5 {
        return Prepared { st: vec![], db: vec![] };
    }
    Prepared { st, db: c.db[a..=b].to_vec() }
}

fn frame_cost(a: &Prepared, i: usize, b: &Prepared, j: usize) -> f32 {
    let pitch = match (a.st[i], b.st[j]) {
        (Some(x), Some(y)) => (x - y).abs(),
        (None, None) => 0.0,
        _ => VOICING_MISMATCH,
    };
    // Level differences matter a little: they anchor the alignment through unvoiced consonants.
    let level = ((a.db[i] - peak(&a.db)) - (b.db[j] - peak(&b.db))).abs() / 10.0;
    pitch + level
}

fn peak(v: &[f32]) -> f32 {
    v.iter().cloned().fold(f32::MIN, f32::max)
}

/// Dynamic time warping with a band of `BAND` of the longer length around the (rescaled) diagonal.
fn warp(a: &Prepared, b: &Prepared) -> Vec<(usize, usize)> {
    let (n, m) = (a.st.len(), b.st.len());
    let band = ((n.max(m) as f32 * BAND).ceil() as usize).max(n.abs_diff(m) + 1);
    let inf = f32::INFINITY;
    let mut cost = vec![inf; (n + 1) * (m + 1)];
    let idx = |i: usize, j: usize| i * (m + 1) + j;
    cost[idx(0, 0)] = 0.0;
    for i in 1..=n {
        let centre = (i as f32 * m as f32 / n as f32) as isize;
        let lo = (centre - band as isize).max(1) as usize;
        let hi = ((centre + band as isize) as usize).min(m);
        for j in lo..=hi {
            let best = cost[idx(i - 1, j)].min(cost[idx(i, j - 1)]).min(cost[idx(i - 1, j - 1)]);
            cost[idx(i, j)] = best + frame_cost(a, i - 1, b, j - 1);
        }
    }
    let (mut i, mut j) = (n, m);
    let mut path = vec![(i - 1, j - 1)];
    while i > 1 || j > 1 {
        let diag = if i > 1 && j > 1 { cost[idx(i - 1, j - 1)] } else { inf };
        let up = if i > 1 { cost[idx(i - 1, j)] } else { inf };
        let left = if j > 1 { cost[idx(i, j - 1)] } else { inf };
        if diag <= up && diag <= left {
            i -= 1;
            j -= 1;
        } else if up <= left {
            i -= 1;
        } else {
            j -= 1;
        }
        path.push((i - 1, j - 1));
    }
    path.reverse();
    path
}

fn pearson(xs: &[f32], ys: &[f32]) -> Option<f32> {
    let n = xs.len() as f32;
    if xs.len() < 5 {
        return None;
    }
    let (mx, my) = (xs.iter().sum::<f32>() / n, ys.iter().sum::<f32>() / n);
    let (mut sxy, mut sxx, mut syy) = (0f32, 0f32, 0f32);
    for (x, y) in xs.iter().zip(ys) {
        sxy += (x - mx) * (y - my);
        sxx += (x - mx).powi(2);
        syy += (y - my).powi(2);
    }
    // A flat contour has no shape to compare.
    (sxx > 1e-6 && syy > 1e-6).then(|| sxy / (sxx * syy).sqrt())
}

/// `None` when either recording has no usable (loud enough) audio.
pub fn compare(native: &Contour, user: &Contour) -> Option<Comparison> {
    let (a, b) = (prepare(native), prepare(user));
    if a.st.len() < 5 || b.st.len() < 5 {
        return None;
    }
    let path = warp(&a, &b);
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for &(i, j) in &path {
        if let (Some(x), Some(y)) = (a.st[i], b.st[j]) {
            xs.push(x);
            ys.push(y);
        }
    }
    // Correlation of the aligned semitone contours over frames voiced in both; negative correlation scores 0.
    let intonation = pearson(&xs, &ys).map_or(0.0, |r| r.max(0.0) * 100.0);
    // Rhythm: how far the path strays from the (rescaled) diagonal, and how alike the speaking times are.
    let (n, m) = (a.st.len() as f32, b.st.len() as f32);
    let dev = path.iter().map(|&(i, j)| ((i as f32 + 0.5) / n - (j as f32 + 0.5) / m).abs()).sum::<f32>() / path.len() as f32;
    let straight = 1.0 - (dev / 0.15).min(1.0);
    let ratio = n.min(m) / n.max(m);
    let rhythm = 100.0 * (0.5 * straight + 0.5 * ratio);
    Some(Comparison {
        native: path.iter().map(|&(i, _)| a.st[i]).collect(),
        user: path.iter().map(|&(_, j)| b.st[j]).collect(),
        native_db: path.iter().map(|&(i, _)| a.db[i]).collect(),
        user_db: path.iter().map(|&(_, j)| b.db[j]).collect(),
        hop_ms: native.hop_ms,
        intonation,
        rhythm,
        overall: (intonation + rhythm) / 2.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contour::{contour, tests::voiced};

    /// "Speech": a rise-fall-rise accent pattern with a pause in the middle, so there is shape and a gap to align.
    fn phrase(base: f32, stretch: f32, reversed: bool) -> Vec<f32> {
        let shape = |t: f32| {
            let u = t / stretch; // time in unstretched seconds
            let semis = match u {
                u if u < 0.5 => 6.0 * u / 0.5,           // rise 6 st
                u if u < 1.0 => 6.0 - 9.0 * (u - 0.5) / 0.5, // fall 9 st
                u => -3.0 + 7.0 * ((u - 1.0) / 0.5).min(1.0), // rise 7 st
            };
            semis
        };
        let dur = 1.5 * stretch;
        let f = |t: f32| {
            let t = if reversed { dur - t } else { t };
            base * 2f32.powf(shape(t.clamp(0.0, dur)) / 12.0)
        };
        voiced(dur, f)
    }

    #[test]
    fn a_stretched_shifted_copy_scores_high_and_a_reversed_one_low_on_intonation() {
        let native = contour(&phrase(120.0, 1.0, false));
        let copy = contour(&phrase(120.0 * 2f32.powf(4.0 / 12.0), 1.15, false));
        let c = compare(&native, &copy).unwrap();
        assert!(c.intonation > 85.0, "intonation {}", c.intonation);
        assert!(c.rhythm > 75.0, "rhythm {}", c.rhythm);
        assert!(c.overall > 80.0);
        let reversed = contour(&phrase(120.0, 1.0, true));
        let r = compare(&native, &reversed).unwrap();
        assert!(r.intonation < 40.0, "reversed intonation {}", r.intonation);
        assert!(r.intonation < c.intonation - 40.0);
    }

    #[test]
    fn the_same_speaker_twice_is_near_perfect_and_a_very_different_pace_hurts_rhythm() {
        let native = contour(&phrase(110.0, 1.0, false));
        let same = compare(&native, &native).unwrap();
        assert!(same.intonation > 98.0 && same.rhythm > 98.0, "{same:?}");
        let slow = contour(&phrase(110.0, 2.0, false));
        let s = compare(&native, &slow).unwrap();
        assert!(s.rhythm < same.rhythm - 15.0, "slow rhythm {}", s.rhythm);
        assert!(s.intonation > 70.0, "shape still matches when slow: {}", s.intonation);
    }

    #[test]
    fn the_path_covers_both_contours_and_is_returned_for_drawing() {
        let a = contour(&phrase(120.0, 1.0, false));
        let b = contour(&phrase(120.0, 1.2, false));
        let c = compare(&a, &b).unwrap();
        assert_eq!(c.native.len(), c.user.len());
        assert_eq!(c.native.len(), c.native_db.len());
        assert!(c.native.len() >= a.f0.len().max(b.f0.len()) - 40, "path is at least as long as the longer contour (trimmed)");
        assert_eq!(c.hop_ms, 10);
        assert!(c.native.iter().any(|x| x.is_some()) && c.user.iter().any(|x| x.is_some()));
    }

    #[test]
    fn silent_or_unvoiced_input_gives_no_comparison() {
        let a = contour(&phrase(120.0, 1.0, false));
        assert!(compare(&a, &contour(&vec![0.0; 16000])).is_none());
        assert!(compare(&contour(&[0.0; 10]), &a).is_none());
    }

    #[test]
    fn leading_and_trailing_silence_is_trimmed() {
        let mut padded = vec![0.0f32; 8000];
        padded.extend(phrase(120.0, 1.0, false));
        padded.extend(vec![0.0f32; 8000]);
        let a = contour(&phrase(120.0, 1.0, false));
        let b = contour(&padded);
        let c = compare(&a, &b).unwrap();
        assert!(c.intonation > 95.0 && c.rhythm > 90.0, "{c:?}");
    }
}
