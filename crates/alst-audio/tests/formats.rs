//! Real compressed files (made with `afconvert`, see fixtures/README.md): 1 s of 200 Hz, then 1 s of 800 Hz.

use alst_audio::decode_mono;
use std::path::Path;

fn fixture(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn hz(s: &[f32], rate: u32) -> f32 {
    let zc = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
    zc / (s.len() as f32 / rate as f32)
}

#[test]
fn aac_flac_and_alac_decode_resample_and_seek() {
    for name in ["tones.m4a", "tones.flac", "tones-alac.m4a"] {
        let p = fixture(name);
        let all = decode_mono(&p, 0, 2000, 16000).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!((all.len() as i64 - 32000).abs() < 1200, "{name}: {} samples", all.len()); // AAC pads a little
        let first = hz(&all[2000..14000], 16000);
        let second = hz(&all[18000..30000], 16000);
        assert!((first - 200.0).abs() < 8.0, "{name}: first half {first} Hz");
        assert!((second - 800.0).abs() < 25.0, "{name}: second half {second} Hz");
        // Seeking into the second tone.
        let part = decode_mono(&p, 1300, 1800, 16000).unwrap();
        assert!((part.len() as i64 - 8000).abs() < 200, "{name}: seek length {}", part.len());
        let h = hz(&part[400..part.len() - 400], 16000);
        assert!((h - 800.0).abs() < 30.0, "{name}: after seek {h} Hz");
    }
}
