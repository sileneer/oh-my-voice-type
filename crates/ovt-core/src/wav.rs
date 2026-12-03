//! Minimal WAV writer for 16-bit PCM mono audio (ASR payload format).
//! Older/newer providers accept WAV/FLAC/MP3; WAV keeps v1 dependency-free.

use crate::error::{Error, Result};

pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Simple resampler sample-by-sample (linear interpolation). Good enough as an
/// interim until a proper resampler is introduced; quality loss is negligible
/// for speech at 16 kHz.
pub fn resample(samples: &[f32], in_rate: u32, out_rate: u32) -> Vec<f32> {
    if in_rate == out_rate || samples.is_empty() {
        return samples.to_vec();
    }
    let ratio = out_rate as f64 / in_rate as f64;
    let out_len = ((samples.len() as f64) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let pos = i as f64 / ratio;
        let i0 = pos.floor() as usize;
        let frac = pos - i0 as f64;
        let s0 = samples[i0.min(samples.len() - 1)];
        let s1 = samples[(i0 + 1).min(samples.len() - 1)];
        out.push(s0 + (s1 - s0) * frac as f32);
    }
    out
}

pub fn encode_wav_16k_mono(samples: &[f32], sample_rate: u32) -> Result<Vec<u8>> {
    if sample_rate == 0 {
        return Err(Error::Audio("sample rate must be > 0".into()));
    }
    Ok(encode_wav(samples, sample_rate))
}

pub fn encode_wav_mono(samples: &[f32], rate: u32) -> Vec<u8> {
    encode_wav(samples, rate)
}

fn encode_wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let bits = 16u16;
    let channels = 1u16;
    let data_len = (samples.len() * 2) as u32;
    let byte_rate = rate * u32::from(channels) * u32::from(bits) / 8;
    let block_align = channels * bits / 8;

    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for &s in samples {
        let clamped = s.clamp(-1.0, 1.0);
        let v = (clamped * i16::MAX as f32) as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Decode a 16-bit PCM WAV (as written by [`StreamingWavWriter`] or
/// [`encode_wav_mono`]) into mono samples and its sample rate. Multi-channel
/// input is averaged. A header whose data length is zero or larger than the
/// file (a recording cut off before its last header patch) falls back to the
/// bytes actually present.
pub fn decode_pcm16_wav(bytes: &[u8]) -> Result<(Vec<f32>, u32)> {
    let invalid = |what: &str| Error::Audio(format!("unreadable WAV audio: {what}"));
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(invalid("not a RIFF/WAVE file"));
    }
    let read_u16 = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    let read_u32 =
        |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    let mut format: Option<(u16, u32, u16)> = None;
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = read_u32(offset + 4) as usize;
        let body = offset + 8;
        if id == b"fmt " {
            if body + 16 > bytes.len() {
                return Err(invalid("truncated fmt chunk"));
            }
            let audio_format = read_u16(body);
            let channels = read_u16(body + 2);
            let rate = read_u32(body + 4);
            let bits = read_u16(body + 14);
            if audio_format != 1 || bits != 16 || channels == 0 || rate == 0 {
                return Err(invalid("only 16-bit PCM is supported"));
            }
            format = Some((channels, rate, bits));
        } else if id == b"data" {
            let (channels, rate, _) = format.ok_or_else(|| invalid("data before fmt"))?;
            let available = bytes.len() - body;
            let len = if size == 0 || size > available {
                available
            } else {
                size
            };
            let frame_bytes = 2 * usize::from(channels);
            let frames = len / frame_bytes;
            let mut samples = Vec::with_capacity(frames);
            for frame in 0..frames {
                let start = body + frame * frame_bytes;
                let mut sum = 0.0f32;
                for channel in 0..usize::from(channels) {
                    let at = start + channel * 2;
                    sum += f32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]]))
                        / f32::from(i16::MAX);
                }
                samples.push(sum / f32::from(channels));
            }
            return Ok((samples, rate));
        }
        offset = body.saturating_add(size).saturating_add(size % 2);
    }
    Err(invalid("missing data chunk"))
}

/// Decode a 16-bit PCM WAV file straight into 16 kHz mono samples. The file is
/// read in fixed blocks and resampled incrementally, so a meeting-length
/// recording never needs its native-rate float buffer in memory at once. Used
/// by a live session whose capture streamed to the pending file.
pub fn decode_pcm16_wav_file_to_16k(path: &std::path::Path) -> Result<Vec<f32>> {
    use std::io::{Read, Seek, SeekFrom};
    let invalid = |what: &str| Error::Audio(format!("unreadable WAV audio: {what}"));
    let mut file = std::fs::File::open(path)
        .map_err(|error| Error::Audio(format!("open recording: {error}")))?;
    let file_len = file
        .metadata()
        .map_err(|error| Error::Audio(format!("stat recording: {error}")))?
        .len();
    let mut head = [0u8; 12];
    file.read_exact(&mut head)
        .map_err(|_| invalid("truncated header"))?;
    if &head[0..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return Err(invalid("not a RIFF/WAVE file"));
    }
    let mut format: Option<(u16, u32)> = None;
    let mut cursor = 12u64;
    loop {
        if cursor + 8 > file_len {
            return Err(invalid("missing data chunk"));
        }
        file.seek(SeekFrom::Start(cursor))
            .map_err(|error| Error::Audio(format!("seek recording: {error}")))?;
        let mut chunk = [0u8; 8];
        file.read_exact(&mut chunk)
            .map_err(|_| invalid("truncated chunk header"))?;
        let size = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as u64;
        if &chunk[0..4] == b"fmt " {
            if size < 16 {
                return Err(invalid("short fmt chunk"));
            }
            let mut fmt = [0u8; 16];
            file.read_exact(&mut fmt)
                .map_err(|_| invalid("truncated fmt chunk"))?;
            let audio_format = u16::from_le_bytes([fmt[0], fmt[1]]);
            let channels = u16::from_le_bytes([fmt[2], fmt[3]]);
            let rate = u32::from_le_bytes([fmt[4], fmt[5], fmt[6], fmt[7]]);
            let bits = u16::from_le_bytes([fmt[14], fmt[15]]);
            if audio_format != 1 || bits != 16 || channels == 0 || rate == 0 {
                return Err(invalid("only 16-bit PCM is supported"));
            }
            format = Some((channels, rate));
        } else if &chunk[0..4] == b"data" {
            let (channels, rate) = format.ok_or_else(|| invalid("data before fmt"))?;
            let data_offset = cursor + 8;
            let available = file_len.saturating_sub(data_offset);
            // A header cut off before its last patch says zero; read what is there.
            let len = if size == 0 || size > available {
                available
            } else {
                size
            };
            file.seek(SeekFrom::Start(data_offset))
                .map_err(|error| Error::Audio(format!("seek audio data: {error}")))?;
            return read_pcm16_as_16k(&mut file, channels, rate, len as usize);
        }
        cursor = cursor
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size % 2);
    }
}

/// Convert a PCM16 stream to 16 kHz mono, one fixed block at a time.
fn read_pcm16_as_16k<R: std::io::Read>(
    reader: &mut R,
    channels: u16,
    rate: u32,
    data_len: usize,
) -> Result<Vec<f32>> {
    if channels == 0 || channels > 16 {
        return Err(Error::Audio(format!(
            "unreadable WAV audio: unsupported channel count {channels}"
        )));
    }
    if !(8_000..=384_000).contains(&rate) {
        return Err(Error::Audio(format!(
            "unreadable WAV audio: unsupported sample rate {rate} Hz"
        )));
    }
    let channels = usize::from(channels);
    let frame_bytes = 2 * channels;
    let frames = data_len / frame_bytes;
    let mut resampler = LinearDownsampler::new(rate, TARGET_SAMPLE_RATE);
    let estimated =
        ((frames as f64) * f64::from(TARGET_SAMPLE_RATE) / f64::from(rate)) as usize + 1;
    let mut out = Vec::with_capacity(estimated.min(16 * 1024 * 1024));
    let buf_bytes = ((64 * 1024) / frame_bytes).max(1) * frame_bytes;
    let mut bytes = vec![0u8; buf_bytes];
    let mut mono: Vec<f32> = Vec::new();
    let mut remaining = data_len;
    while remaining >= frame_bytes {
        let want = bytes.len().min(remaining) / frame_bytes * frame_bytes;
        if want == 0 {
            break;
        }
        reader
            .read_exact(&mut bytes[..want])
            .map_err(|error| Error::Audio(format!("read recording: {error}")))?;
        remaining -= want;
        mono.clear();
        for frame in 0..want / frame_bytes {
            let start = frame * frame_bytes;
            let mut sum = 0.0f32;
            for channel in 0..channels {
                let at = start + channel * 2;
                sum +=
                    f32::from(i16::from_le_bytes([bytes[at], bytes[at + 1]])) / f32::from(i16::MAX);
            }
            mono.push(sum / channels as f32);
        }
        resampler.push(&mono, &mut out);
    }
    Ok(out)
}

/// Stateful linear resampler: input arrives in blocks, but the output stays
/// continuous across block boundaries (it carries the last sample and the
/// fractional position), so a long recording is not cut with clicks.
struct LinearDownsampler {
    /// Input samples per output sample.
    step: f64,
    /// Position of the next output sample within the current block.
    pos: f64,
    last: f32,
}

impl LinearDownsampler {
    fn new(in_rate: u32, out_rate: u32) -> Self {
        Self {
            step: f64::from(in_rate) / f64::from(out_rate.max(1)),
            pos: 0.0,
            last: 0.0,
        }
    }

    fn push(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        let len = input.len();
        while self.pos < len as f64 {
            let index = self.pos.floor() as isize;
            let fraction = (self.pos - index as f64) as f32;
            let at = |position: isize| -> f32 {
                if position < 0 {
                    self.last
                } else {
                    input[(position as usize).min(len - 1)]
                }
            };
            let left = at(index);
            let right = at(index + 1);
            out.push(left + (right - left) * fraction);
            self.pos += self.step;
        }
        self.pos -= len as f64;
        self.last = input[len - 1];
    }
}

/// Split a 16-bit mono WAV into parts no larger than `max_bytes`, header
/// included. Each cut lands on the quietest 200 ms window before the limit, so
/// a word is rarely cut in half when a provider rejects long uploads.
pub fn split_wav_chunks(wav: &[u8], max_bytes: usize) -> Result<Vec<Vec<u8>>> {
    if max_bytes == 0 || wav.len() <= max_bytes {
        return Ok(vec![wav.to_vec()]);
    }
    let (samples, rate) = decode_pcm16_wav(wav)?;
    let max_samples = max_bytes.saturating_sub(44) / 2;
    if max_samples == 0 || samples.is_empty() {
        return Ok(vec![wav.to_vec()]);
    }
    let window = (rate as usize / 5).max(1);
    let mut chunks = Vec::new();
    let mut start = 0;
    while start < samples.len() {
        let mut end = (start + max_samples).min(samples.len());
        if end < samples.len() {
            let search_from = start + max_samples / 4 * 3;
            let cut = quietest_window(&samples, search_from, end, window);
            // Never cut so early that the next part is mostly the remainder.
            if cut > start + max_samples / 2 {
                end = cut;
            }
        }
        chunks.push(encode_wav_mono(&samples[start..end], rate));
        start = end;
    }
    Ok(chunks)
}

/// Centre of the quietest window in `samples[from..to]`, or `to` when there is
/// nothing to search.
fn quietest_window(samples: &[f32], from: usize, to: usize, window: usize) -> usize {
    if window == 0 || to <= from + window {
        return to;
    }
    let mut best = (f32::INFINITY, to);
    let mut start = from;
    while start + window <= to {
        let energy: f32 = samples[start..start + window].iter().map(|s| s * s).sum();
        if energy < best.0 {
            best = (energy, start + window / 2);
        }
        start += window / 2 + 1;
    }
    best.1
}

/// RMS in dBFS over a window, used by the silence watchdog.
pub fn peak_dbfs(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -120.0;
    }
    samples
        .iter()
        .fold(0.0f32, |m, s| m.max(s.abs()))
        .max(1e-9)
        .log10()
        * 20.0
}

/// Trim leading/trailing near-silence. Keeps a 150ms air cushion around speech.
/// Works in place: a long take must not be copied just to drop its edges.
pub fn trim_silence(mut samples: Vec<f32>, rate: u32, floor_db: f32) -> (Vec<f32>, bool) {
    if samples.len() < (rate / 10) as usize {
        return (samples, false);
    }
    let win = (rate / 100) as usize; // 10ms windows
    let total = samples.len() / win;
    let mut first = None;
    let mut last = 0usize;
    for i in 0..total {
        let s = &samples[i * win..(i + 1) * win];
        if peak_dbfs(s) > floor_db {
            first.get_or_insert(i);
            last = i;
        }
    }
    let Some(first) = first else {
        return (Vec::new(), false);
    };
    let pad = (rate / 6) as usize; // 166ms
    let start = (first * win).saturating_sub(pad);
    let end = ((last + 1) * win + pad).min(samples.len());
    samples.drain(..start);
    samples.truncate(end - start);
    let has_speech = peak_dbfs(&samples) > floor_db;
    (samples, has_speech)
}

/// Incremental mono PCM16 writer used by the durable pending recorder. The
/// header is patched on every flush so a killed process leaves a readable WAV
/// containing all fully synced frames.
pub struct StreamingWavWriter {
    file: std::fs::File,
    sample_rate: u32,
    frames: u64,
    finished: bool,
}

impl StreamingWavWriter {
    pub fn create(path: &std::path::Path, sample_rate: u32) -> Result<Self> {
        if sample_rate == 0 {
            return Err(Error::Audio("sample rate must be > 0".into()));
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::Audio(format!("create audio directory: {error}")))?;
        }
        let mut file = std::fs::File::create(path)
            .map_err(|error| Error::Audio(format!("create pending audio: {error}")))?;
        use std::io::Write;
        file.write_all(&header(sample_rate, 0))
            .map_err(|error| Error::Audio(format!("write WAV header: {error}")))?;
        file.sync_all()
            .map_err(|error| Error::Audio(format!("sync WAV header: {error}")))?;
        Ok(Self {
            file,
            sample_rate,
            frames: 0,
            finished: false,
        })
    }

    pub fn write_samples(&mut self, samples: &[f32]) -> Result<()> {
        if self.finished {
            return Err(Error::Audio("WAV writer is already finished".into()));
        }
        use std::io::Write;
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        self.file
            .write_all(&bytes)
            .map_err(|error| Error::Audio(format!("write pending audio: {error}")))?;
        self.frames = self.frames.saturating_add(samples.len() as u64);
        Ok(())
    }

    pub fn flush(&mut self) -> Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        self.file
            .flush()
            .map_err(|error| Error::Audio(format!("flush pending audio: {error}")))?;
        self.file
            .seek(SeekFrom::Start(0))
            .map_err(|error| Error::Audio(format!("seek WAV header: {error}")))?;
        self.file
            .write_all(&header(self.sample_rate, self.frames))
            .map_err(|error| Error::Audio(format!("patch WAV header: {error}")))?;
        self.file
            .seek(SeekFrom::End(0))
            .map_err(|error| Error::Audio(format!("seek WAV end: {error}")))?;
        self.file
            .sync_all()
            .map_err(|error| Error::Audio(format!("sync pending audio: {error}")))?;
        Ok(())
    }

    pub fn finish(mut self) -> Result<u64> {
        self.flush()?;
        self.finished = true;
        Ok(self.frames)
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
}

fn header(sample_rate: u32, frames: u64) -> [u8; 44] {
    let data_len = (frames.saturating_mul(2)).min(u32::MAX as u64) as u32;
    let mut out = [0u8; 44];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(36u32.saturating_add(data_len)).to_le_bytes());
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&1u16.to_le_bytes());
    out[24..28].copy_from_slice(&sample_rate.to_le_bytes());
    out[28..32].copy_from_slice(&(sample_rate.saturating_mul(2)).to_le_bytes());
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&data_len.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_wav_flushes_readable_prefix() {
        let path = std::env::temp_dir().join(format!("ovt-stream-{}.wav", uuid::Uuid::new_v4()));
        {
            let mut writer = StreamingWavWriter::create(&path, 16_000).unwrap();
            writer.write_samples(&[0.0, 0.5, -0.5]).unwrap();
            writer.flush().unwrap();
            assert_eq!(writer.frames(), 3);
        }
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()), 6);
        assert_eq!(bytes.len(), 50);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn pending_wav_round_trips_at_its_native_rate() {
        let path = std::env::temp_dir().join(format!("ovt-decode-{}.wav", uuid::Uuid::new_v4()));
        let input = [0.0f32, 0.5, -0.5, 0.25];
        {
            let mut writer = StreamingWavWriter::create(&path, 48_000).unwrap();
            writer.write_samples(&input).unwrap();
            writer.finish().unwrap();
        }
        let (samples, rate) = decode_pcm16_wav(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(rate, 48_000);
        assert_eq!(samples.len(), input.len());
        for (got, want) in samples.iter().zip(input) {
            assert!((got - want).abs() < 1e-3, "{got} vs {want}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn streaming_decode_matches_the_whole_buffer_resampler() {
        let path =
            std::env::temp_dir().join(format!("ovt-stream-16k-{}.wav", uuid::Uuid::new_v4()));
        let rate = 48_000u32;
        let total = rate as usize; // one second
        {
            let mut writer = StreamingWavWriter::create(&path, rate).unwrap();
            // Write in callback-sized blocks so block-boundary continuity is
            // actually exercised.
            let mut written = 0;
            while written < total {
                let end = (written + 480).min(total);
                let block: Vec<f32> = (written..end)
                    .map(|i| ((i as f32) * 0.05).sin() * 0.4)
                    .collect();
                writer.write_samples(&block).unwrap();
                written = end;
            }
            writer.finish().unwrap();
        }
        let streamed = decode_pcm16_wav_file_to_16k(&path).unwrap();
        let (native, native_rate) = decode_pcm16_wav(&std::fs::read(&path).unwrap()).unwrap();
        let expected = resample(&native, native_rate, TARGET_SAMPLE_RATE);
        assert_eq!(streamed.len(), 16_000);
        assert_eq!(streamed.len(), expected.len());
        for (got, want) in streamed.iter().zip(expected.iter()) {
            assert!((got - want).abs() < 1e-3, "{got} vs {want}");
        }
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn streaming_decode_reads_a_wav_whose_header_was_never_patched() {
        let path = std::env::temp_dir().join(format!("ovt-unpatched-{}.wav", uuid::Uuid::new_v4()));
        let mut bytes = header(16_000, 0).to_vec();
        for value in [1000i16, -1000, 2000] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        std::fs::write(&path, &bytes).unwrap();
        let samples = decode_pcm16_wav_file_to_16k(&path).unwrap();
        assert_eq!(samples.len(), 3);
        assert!((samples[0] - 1000.0 / f32::from(i16::MAX)).abs() < 1e-4);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn decode_recovers_samples_after_an_unpatched_header() {
        // Killed before the first flush: header still says 0 data bytes.
        let mut bytes = header(16_000, 0).to_vec();
        for value in [1000i16, -1000, 2000] {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        let (samples, rate) = decode_pcm16_wav(&bytes).unwrap();
        assert_eq!((samples.len(), rate), (3, 16_000));
        assert!(decode_pcm16_wav(b"not a wav file").is_err());
    }

    #[test]
    fn wav_header_is_correct() {
        let samples = vec![0.0f32; 1600];
        let wav = encode_wav(&samples, 16000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 3200);
    }

    #[test]
    fn long_audio_is_split_into_parts_under_the_limit() {
        let samples: Vec<f32> = (0..32_000)
            .map(|i| ((i as f32) * 0.05).sin() * 0.25)
            .collect();
        let wav = encode_wav_mono(&samples, 16_000);
        let parts = split_wav_chunks(&wav, 30_000).unwrap();
        assert!(parts.len() > 1);
        let mut total = 0;
        for part in &parts {
            assert!(part.len() <= 30_000, "part of {} bytes", part.len());
            let (samples, rate) = decode_pcm16_wav(part).unwrap();
            assert_eq!(rate, 16_000);
            total += samples.len();
        }
        assert_eq!(total, 32_000);
        // Audio that already fits stays in one piece.
        assert_eq!(split_wav_chunks(&wav, wav.len()).unwrap().len(), 1);
    }

    #[test]
    fn resample_doubles_rate() {
        let out = resample(&[0.0, 1.0, 0.0, 1.0], 16000, 32000);
        assert_eq!(out.len(), 8);
    }

    #[test]
    fn trimming_removes_edges() {
        let rate = 16000u32;
        let mut s = vec![0.0f32; rate as usize / 2]; // 0.5 s silence
        s.extend(vec![0.2f32; rate as usize / 2]); // 0.5 s speech
        s.extend(vec![0.0f32; rate as usize / 2]);
        let (trimmed, has) = trim_silence(s, rate, -40.0);
        assert!(has);
        assert!(trimmed.len() < rate as usize);
        assert!(trimmed.len() > rate as usize / 3);
    }

    #[test]
    fn digital_silence_reports_no_speech() {
        let (trimmed, has) = trim_silence(vec![0.0f32; 16000], 16000, -40.0);
        assert!(!has);
        assert!(trimmed.is_empty());
    }
}
