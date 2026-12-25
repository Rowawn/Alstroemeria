//! Decoding with `symphonia`, resampling with `rubato`, to mono f32 at a given rate (SPEC §18.3).

use crate::{Error, Result};
use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, CODEC_TYPE_OPUS, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::Time;

/// One call returns at most this much audio (15 min at 16 kHz f32 is about 58 MB).
pub const MAX_PCM_MS: u64 = 15 * 60 * 1000;

const CHUNK: usize = 2048;

struct Opened {
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::Decoder>,
    track_id: u32,
    sample_rate: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
}

fn open(path: &Path) -> Result<Opened> {
    let file = std::fs::File::open(path).map_err(|e| Error::Open(e.to_string()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions { enable_gapless: true, ..Default::default() }, &MetadataOptions::default())
        .map_err(|e| match e {
            SymError::Unsupported(m) => Error::Unsupported(m.to_string()),
            e => Error::Open(e.to_string()),
        })?;
    let format = probed.format;
    let tracks = format.tracks();
    if tracks.iter().any(|t| t.codec_params.codec == CODEC_TYPE_OPUS) && !tracks.iter().any(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.codec != CODEC_TYPE_OPUS && t.codec_params.sample_rate.is_some()) {
        return Err(Error::Opus);
    }
    let track = tracks
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL && t.codec_params.codec != CODEC_TYPE_OPUS && t.codec_params.sample_rate.is_some())
        .ok_or_else(|| Error::Unsupported("no audio track".into()))?;
    let decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| Error::Unsupported(e.to_string()))?;
    Ok(Opened {
        sample_rate: track.codec_params.sample_rate.unwrap_or(0),
        time_base: track.codec_params.time_base,
        track_id: track.id,
        format,
        decoder,
    })
}

/// Length of the first audio track in ms, when the container says.
pub fn duration_ms(path: &Path) -> Result<Option<u64>> {
    let o = open(path)?;
    let track = o.format.tracks().iter().find(|t| t.id == o.track_id).unwrap();
    Ok(match (track.codec_params.n_frames, track.codec_params.sample_rate) {
        (Some(n), Some(sr)) if sr > 0 => Some(n * 1000 / sr as u64),
        _ => None,
    })
}

fn make_resampler(from: u64, to: u32) -> Result<Option<SincFixedIn<f32>>> {
    if from == to as u64 {
        return Ok(None);
    }
    let params = SincInterpolationParameters {
        sinc_len: 64,
        f_cutoff: 0.95,
        oversampling_factor: 128,
        interpolation: SincInterpolationType::Linear,
        window: WindowFunction::BlackmanHarris2,
    };
    SincFixedIn::<f32>::new(to as f64 / from as f64, 1.0, params, CHUNK, 1).map(Some).map_err(|e| Error::Decode(e.to_string()))
}

/// Streams decoded mono samples through the resampler (if any) into `out`.
struct Sink {
    resampler: Option<SincFixedIn<f32>>,
    pending: Vec<f32>,
    out: Vec<f32>,
}

impl Sink {
    fn push(&mut self, samples: &[f32]) -> Result<()> {
        let Some(r) = self.resampler.as_mut() else {
            self.out.extend_from_slice(samples);
            return Ok(());
        };
        self.pending.extend_from_slice(samples);
        while self.pending.len() >= CHUNK {
            let chunk: Vec<f32> = self.pending.drain(..CHUNK).collect();
            let res = r.process(&[chunk], None).map_err(|e| Error::Decode(e.to_string()))?;
            self.out.extend_from_slice(&res[0]);
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let Some(r) = self.resampler.as_mut() else { return Ok(()) };
        let rest = std::mem::take(&mut self.pending);
        if !rest.is_empty() {
            let res = r.process_partial(Some(&[rest]), None).map_err(|e| Error::Decode(e.to_string()))?;
            self.out.extend_from_slice(&res[0]);
        }
        let res = r.process_partial::<Vec<f32>>(None, None).map_err(|e| Error::Decode(e.to_string()))?;
        self.out.extend_from_slice(&res[0]);
        Ok(())
    }
}

/// Decode `[from_ms, to_ms)` of the first audio track to mono f32 at `rate` Hz. `to_ms` past the end is clamped to it.
/// At most [`MAX_PCM_MS`] per call.
pub fn decode_mono(path: &Path, from_ms: u64, to_ms: u64, rate: u32) -> Result<Vec<f32>> {
    if !(4000..=192_000).contains(&rate) {
        return Err(Error::Invalid(format!("unsupported sample rate {rate}")));
    }
    if to_ms <= from_ms {
        return Ok(Vec::new());
    }
    if to_ms - from_ms > MAX_PCM_MS {
        return Err(Error::TooLong);
    }
    let mut o = open(path)?;
    let container_rate = o.sample_rate as u64;
    if container_rate == 0 {
        return Err(Error::Unsupported("unknown sample rate".into()));
    }

    // Seek (best effort) and remember where in the file we landed, in seconds.
    let mut start_s: f64 = 0.0;
    if from_ms > 0 {
        let t = Time::new(from_ms / 1000, (from_ms % 1000) as f64 / 1000.0);
        if let Ok(s) = o.format.seek(SeekMode::Accurate, SeekTo::Time { time: t, track_id: Some(o.track_id) }) {
            start_s = match o.time_base {
                Some(tb) => {
                    let t = tb.calc_time(s.actual_ts);
                    t.seconds as f64 + t.frac
                }
                None => s.actual_ts as f64 / container_rate as f64,
            };
            o.decoder.reset();
        }
    }

    let want_out = ((to_ms - from_ms) * rate as u64 / 1000) as usize;
    let mut sink = Sink { resampler: None, pending: Vec::new(), out: Vec::with_capacity(want_out + CHUNK) };
    let mut delay = 0usize;
    // Set from the first decoded packet: the decoder's rate is the truth (some ALAC files disagree with their container).
    let mut ready: Option<(u64, u64, u64)> = None; // (from_frame, to_frame, pos)
    let mut buf: Option<SampleBuffer<f32>> = None;

    loop {
        let packet = match o.format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => break,
            Err(e) => return Err(Error::Decode(e.to_string())),
        };
        if packet.track_id() != o.track_id {
            continue;
        }
        let decoded = match o.decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymError::DecodeError(_)) => continue, // a corrupt packet: skip it
            Err(e) => return Err(Error::Decode(e.to_string())),
        };
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        if ready.is_none() && spec.rate != rate {
            sink.resampler = make_resampler(spec.rate as u64, rate)?;
            delay = sink.resampler.as_ref().map_or(0, |r| r.output_delay());
        }
        let (from_frame, to_frame, pos) = ready.get_or_insert_with(|| {
            let sr = spec.rate as u64;
            (from_ms * sr / 1000, to_ms * sr / 1000, (start_s * sr as f64).round() as u64)
        });
        let b = buf.get_or_insert_with(|| SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        if (b.capacity() as u64) < decoded.frames() as u64 * channels as u64 {
            *b = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        }
        b.copy_interleaved_ref(decoded);
        let frames = b.samples().len() / channels;
        let mono: Vec<f32> = b.samples().chunks_exact(channels).map(|f| f.iter().sum::<f32>() / channels as f32).collect();
        let (start, end) = (*pos, *pos + frames as u64);
        *pos = end;
        if end <= *from_frame {
            continue;
        }
        let lo = from_frame.saturating_sub(start) as usize;
        let hi = (*to_frame).min(end).saturating_sub(start) as usize;
        if hi > lo {
            sink.push(&mono[lo..hi])?;
        }
        if end >= *to_frame {
            break;
        }
    }
    sink.finish()?;
    let mut out = sink.out;
    let skip = delay.min(out.len());
    out.drain(..skip);
    out.truncate(want_out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn sine(freq: f32, rate: u32, secs: f32) -> Vec<f32> {
        (0..(rate as f32 * secs) as usize).map(|i| 0.5 * (2.0 * std::f32::consts::PI * freq * i as f32 / rate as f32).sin()).collect()
    }

    /// A 16-bit PCM WAV file with `channels` identical channels.
    pub fn wav_bytes(samples: &[f32], rate: u32, channels: u16) -> Vec<u8> {
        let data: Vec<u8> = samples
            .iter()
            .flat_map(|s| {
                let v = (s.clamp(-1.0, 1.0) * 32767.0) as i16;
                (0..channels).flat_map(move |_| v.to_le_bytes())
            })
            .collect();
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&channels.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2 * channels as u32).to_le_bytes());
        b.extend_from_slice(&(2 * channels).to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    fn tmp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("alst-audio-{}-{name}", std::process::id()));
        std::fs::write(&p, bytes).unwrap();
        p
    }

    fn rms(s: &[f32]) -> f32 {
        (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
    }

    #[test]
    fn decodes_downmixes_and_resamples_stereo_44k_to_16k() {
        let p = tmp("stereo.wav", &wav_bytes(&sine(440.0, 44100, 2.0), 44100, 2));
        let pcm = decode_mono(&p, 0, 2000, 16000).unwrap();
        assert!((pcm.len() as i64 - 32000).abs() <= 2, "{}", pcm.len());
        let mid = &pcm[4000..28000];
        assert!((rms(mid) - 0.5 / 2f32.sqrt()).abs() < 0.02, "amplitude kept: {}", rms(mid));
        // The resampled tone is still 440 Hz: count zero crossings.
        let zc = mid.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
        let hz = zc / (mid.len() as f32 / 16000.0);
        assert!((hz - 440.0).abs() < 4.0, "{hz}");
        assert_eq!(duration_ms(&p).unwrap(), Some(2000));
        let same = decode_mono(&p, 0, 500, 44100).unwrap();
        assert_eq!(same.len(), 22050, "no resampling at the source rate");
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn seeks_to_from_ms_and_clamps_to_the_end() {
        // 1 s of 200 Hz then 1 s of 800 Hz: a seek must land in the second half.
        let mut s = sine(200.0, 16000, 1.0);
        s.extend(sine(800.0, 16000, 1.0));
        let p = tmp("seek.wav", &wav_bytes(&s, 16000, 1));
        let pcm = decode_mono(&p, 1200, 1700, 16000).unwrap();
        assert_eq!(pcm.len(), 8000);
        let zc = pcm.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count() as f32;
        assert!((zc / 0.5 - 800.0).abs() < 20.0, "{}", zc / 0.5);
        let tail = decode_mono(&p, 1500, 5000, 16000).unwrap();
        assert_eq!(tail.len(), 8000, "clamped to the end of the file");
        assert!(decode_mono(&p, 500, 500, 16000).unwrap().is_empty());
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn requests_over_15_minutes_are_refused() {
        let p = tmp("long.wav", &wav_bytes(&sine(300.0, 8000, 1.0), 8000, 1));
        assert!(matches!(decode_mono(&p, 0, MAX_PCM_MS + 1, 16000), Err(Error::TooLong)));
        assert!(decode_mono(&p, 0, MAX_PCM_MS, 16000).is_ok());
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn errors_are_plain_for_missing_and_non_audio_files() {
        assert!(matches!(decode_mono(Path::new("/nonexistent.wav"), 0, 1000, 16000), Err(Error::Open(_))));
        let p = tmp("junk.mp3", b"this is not audio at all, just text");
        assert!(decode_mono(&p, 0, 1000, 16000).is_err());
        std::fs::remove_file(p).ok();
    }

    #[test]
    fn an_ogg_opus_file_gets_the_convert_message() {
        // A minimal Ogg page carrying an OpusHead packet: enough for the probe to identify the codec.
        let mut head = b"OpusHead".to_vec();
        head.extend_from_slice(&[1, 1, 0, 0, 0x80, 0xbb, 0, 0, 0, 0, 0]);
        let mut page = b"OggS".to_vec();
        page.extend_from_slice(&[0, 2]); // version, BOS flag
        page.extend_from_slice(&[0; 8]); // granule
        page.extend_from_slice(&[1, 0, 0, 0]); // serial
        page.extend_from_slice(&[0, 0, 0, 0]); // sequence
        page.extend_from_slice(&[0, 0, 0, 0]); // crc (not checked by the probe)
        page.push(1);
        page.push(head.len() as u8);
        page.extend_from_slice(&head);
        let p = tmp("opus.opus", &page);
        let e = decode_mono(&p, 0, 1000, 16000).unwrap_err();
        assert!(e.to_string().contains("Opus") || e.to_string().contains("can't"), "{e}");
        std::fs::remove_file(p).ok();
    }
}

