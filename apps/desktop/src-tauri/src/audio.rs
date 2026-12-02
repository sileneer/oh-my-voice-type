//! Microphone capture. The cpal stream is owned by a dedicated audio thread
//! (WASAPI streams are not `Send` on Windows). Pending sessions additionally
//! stream PCM to a WAV file, flushing and syncing approximately once per second.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ovt_core::Result;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CaptureInfo {
    pub sample_rate: u32,
    /// Name of the device that was actually opened, when the host reports one.
    pub device: Option<String>,
    /// The configured microphone was missing, so the system default was used.
    /// The take is still recorded, but the user should know why it may sound
    /// different.
    pub fell_back: bool,
}

enum AudioCmd {
    Start {
        device: Option<String>,
        pending_path: Option<PathBuf>,
        /// Linear gain applied to every sample before it is stored or metered.
        gain: f32,
        reply: Sender<Result<CaptureInfo>>,
    },
    Stop {
        reply: Sender<(Vec<f32>, u32)>,
    },
    Level {
        reply: Sender<f32>,
    },
    Shutdown,
}

struct SharedLevel(AtomicU32);

#[derive(Clone)]
pub struct AudioHandle {
    sim: Sender<AudioCmd>,
    pending_frames: Arc<AtomicU64>,
    pending_error: Arc<Mutex<Option<String>>>,
}

impl Default for AudioHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioHandle {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let pending_frames = Arc::new(AtomicU64::new(0));
        let pending_error = Arc::new(Mutex::new(None));
        let frames_for_thread = pending_frames.clone();
        let error_for_thread = pending_error.clone();
        std::thread::Builder::new()
            .name("ovt-audio".into())
            .spawn(move || audio_thread(rx, frames_for_thread, error_for_thread))
            .expect("audio thread");
        Self {
            sim: tx,
            pending_frames,
            pending_error,
        }
    }

    pub fn start_pending(
        &self,
        device: Option<&str>,
        path: PathBuf,
        gain: f32,
    ) -> Result<CaptureInfo> {
        self.start_internal(device, Some(path), gain)
    }

    /// Level-only capture without a WAV file, used by the microphone test.
    /// Always flat: the test reports the signal the microphone actually hears.
    pub fn start_level(&self, device: Option<&str>) -> Result<CaptureInfo> {
        self.start_internal(device, None, 1.0)
    }

    fn start_internal(
        &self,
        device: Option<&str>,
        pending_path: Option<PathBuf>,
        gain: f32,
    ) -> Result<CaptureInfo> {
        let (reply, rx) = channel();
        self.pending_frames.store(0, Ordering::SeqCst);
        *self
            .pending_error
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
        self.sim
            .send(AudioCmd::Start {
                device: device.map(str::to_string),
                pending_path,
                gain,
                reply,
            })
            .map_err(|_| ovt_core::Error::Audio("audio thread unavailable".into()))?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| ovt_core::Error::Audio("audio start timed out".into()))?
    }

    pub fn stop(&self) -> (Vec<f32>, u32) {
        let (reply, rx) = channel();
        if self.sim.send(AudioCmd::Stop { reply }).is_err() {
            return (Vec::new(), 16_000);
        }
        rx.recv_timeout(Duration::from_secs(10)).unwrap_or_default()
    }

    pub fn pending_frames(&self) -> u64 {
        self.pending_frames.load(Ordering::SeqCst)
    }

    pub fn pending_error(&self) -> Option<String> {
        self.pending_error
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    pub fn level(&self) -> f32 {
        let (reply, rx) = channel();
        if self.sim.send(AudioCmd::Level { reply }).is_err() {
            return 0.0;
        }
        rx.recv_timeout(Duration::from_millis(100)).unwrap_or(0.0)
    }

    pub fn shutdown(&self) {
        let _ = self.sim.send(AudioCmd::Shutdown);
    }

    pub fn list_devices() -> Vec<String> {
        cpal::default_host()
            .input_devices()
            .map(|devices| devices.filter_map(|device| device.name().ok()).collect())
            .unwrap_or_default()
    }
}

fn audio_thread(
    rx: Receiver<AudioCmd>,
    pending_frames: Arc<AtomicU64>,
    pending_error: Arc<Mutex<Option<String>>>,
) {
    let shared_level = Arc::new(SharedLevel(AtomicU32::new(0)));
    let samples: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::new()));
    let mut stream: Option<cpal::Stream> = None;
    let mut writer: Option<ovt_core::wav::StreamingWavWriter> = None;
    let mut writer_rx: Option<Receiver<Vec<f32>>> = None;
    let mut writer_tx: Option<Sender<Vec<f32>>> = None;
    let mut last_flush = Instant::now();
    let mut native_rate = 16_000u32;
    let mut recording = false;

    loop {
        let command = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        if let Some(command) = command {
            match command {
                AudioCmd::Start {
                    device,
                    pending_path,
                    gain,
                    reply,
                } => {
                    let result = (|| -> Result<CaptureInfo> {
                        if recording {
                            return Err(ovt_core::Error::Audio(
                                "a recording is already active".into(),
                            ));
                        }
                        let host = cpal::default_host();
                        let mut fell_back = false;
                        let device = match device.as_deref() {
                            Some(name) => {
                                let matched = host
                                    .input_devices()
                                    .map_err(|error| ovt_core::Error::Audio(error.to_string()))?
                                    .find(|device| {
                                        device
                                            .name()
                                            .map(|candidate| candidate == name)
                                            .unwrap_or(false)
                                    });
                                match matched {
                                    Some(device) => device,
                                    None => {
                                        fell_back = true;
                                        host.default_input_device().ok_or_else(|| {
                                            ovt_core::Error::Audio("no microphone found".into())
                                        })?
                                    }
                                }
                            }
                            None => host.default_input_device().ok_or_else(|| {
                                ovt_core::Error::Audio("no microphone found".into())
                            })?,
                        };
                        let opened = device.name().ok();
                        let config = device
                            .default_input_config()
                            .map_err(|error| ovt_core::Error::Audio(error.to_string()))?;
                        native_rate = config.sample_rate().0;
                        let channels = config.channels() as usize;
                        samples
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .clear();

                        let audio_tx = if let Some(path) = pending_path {
                            let (tx, rx) = channel();
                            writer = Some(ovt_core::wav::StreamingWavWriter::create(
                                &path,
                                native_rate,
                            )?);
                            writer_rx = Some(rx);
                            writer_tx = Some(tx.clone());
                            Some(tx)
                        } else {
                            None
                        };
                        let buffer = samples.clone();
                        let level = shared_level.clone();
                        let stream_result = device.build_input_stream(
                            &config.config(),
                            move |data: &[f32], _| {
                                let frames = data.len() / channels.max(1);
                                if frames == 0 {
                                    return;
                                }
                                let mut mono = Vec::with_capacity(frames);
                                let mut peak = 0.0f32;
                                for frame in 0..frames {
                                    let mut sum = 0.0;
                                    for channel in 0..channels {
                                        sum += data[frame * channels + channel];
                                    }
                                    let value = amplify(sum / channels as f32, gain);
                                    peak = peak.max(value.abs());
                                    mono.push(value);
                                }
                                level.0.store(peak.to_bits(), Ordering::Relaxed);
                                // A durable take streams to its WAV file and is
                                // decoded from there at stop, so a long meeting
                                // does not grow the heap with every sample. The
                                // microphone test has no file and keeps memory.
                                store_chunk(mono, audio_tx.as_ref(), &buffer);
                            },
                            |error| eprintln!("audio stream error: {error}"),
                            None,
                        );
                        let new_stream = stream_result
                            .map_err(|error| ovt_core::Error::Audio(error.to_string()))?;
                        new_stream
                            .play()
                            .map_err(|error| ovt_core::Error::Audio(error.to_string()))?;
                        stream = Some(new_stream);
                        recording = true;
                        last_flush = Instant::now();
                        Ok(CaptureInfo {
                            sample_rate: native_rate,
                            device: opened,
                            fell_back,
                        })
                    })();
                    if result.is_err() {
                        writer = None;
                        writer_rx = None;
                        writer_tx = None;
                    }
                    let _ = reply.send(result);
                }
                AudioCmd::Stop { reply } => {
                    let was_recording = recording;
                    recording = false;
                    stream = None;
                    writer_tx = None;
                    if let Some(mut writer) = writer.take() {
                        if let Some(receiver) = writer_rx.take() {
                            for chunk in receiver.try_iter() {
                                if let Err(error) = writer.write_samples(&chunk) {
                                    set_pending_error(&pending_error, error);
                                }
                            }
                        }
                        match writer.finish() {
                            Ok(frames) => pending_frames.store(frames, Ordering::SeqCst),
                            Err(error) => set_pending_error(&pending_error, error),
                        }
                    }
                    let output = if was_recording {
                        samples
                            .lock()
                            .map(|samples| samples.clone())
                            .unwrap_or_default()
                    } else {
                        Vec::new()
                    };
                    let _ = reply.send((output, native_rate));
                }
                AudioCmd::Level { reply } => {
                    let _ = reply.send(f32::from_bits(shared_level.0.load(Ordering::Relaxed)));
                }
                AudioCmd::Shutdown => break,
            }
        }

        if recording {
            if let Some(receiver) = writer_rx.as_ref() {
                for chunk in receiver.try_iter() {
                    if let Some(writer) = writer.as_mut() {
                        if let Err(error) = writer.write_samples(&chunk) {
                            set_pending_error(&pending_error, error);
                        }
                    }
                }
            }
            if last_flush.elapsed() >= Duration::from_secs(1) {
                if let Some(writer) = writer.as_mut() {
                    if let Err(error) = writer.flush() {
                        set_pending_error(&pending_error, error);
                    }
                }
                last_flush = Instant::now();
            }
        }
    }
    // Best effort final sync if the host is shutting down unexpectedly.
    if let Some(mut writer) = writer.take() {
        if let Some(receiver) = writer_rx.take() {
            for chunk in receiver.try_iter() {
                let _ = writer.write_samples(&chunk);
            }
        }
        if let Ok(frames) = writer.finish() {
            pending_frames.store(frames, Ordering::SeqCst);
        }
    }
}

fn set_pending_error(slot: &Mutex<Option<String>>, error: ovt_core::Error) {
    *slot.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(error.to_string());
}

/// Route one mono block to the durable writer when there is one, otherwise keep
/// it in memory (the microphone test). A pending take is decoded from its file
/// at stop, so its samples never accumulate on the heap.
fn store_chunk(mono: Vec<f32>, writer: Option<&Sender<Vec<f32>>>, buffer: &Mutex<Vec<f32>>) {
    if let Some(tx) = writer {
        let _ = tx.send(mono);
    } else if let Ok(mut buffer) = buffer.lock() {
        buffer.extend_from_slice(&mono);
    }
}

pub fn to_wav(samples: Vec<f32>, rate: u32) -> (Vec<u8>, f32) {
    ovt_core::dictation::prepare_audio(samples, rate)
}

/// Longest audio file accepted for *Transcribe audio file*: ten minutes matches
/// the recorder's own limit and keeps the decoded buffer bounded.
pub const MAX_IMPORT_SECONDS: u64 = 600;

/// Decode a saved audio file (mp3, m4a/aac, wav, flac, ogg) into mono float
/// samples. The extension only hints the probe; symphonia detects the container
/// and codec, and a file longer than [`MAX_IMPORT_SECONDS`] is refused instead
/// of exhausting memory.
pub fn decode_audio_file(path: &std::path::Path) -> Result<(Vec<f32>, u32)> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
    use symphonia::core::errors::Error as SymphoniaError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = std::fs::File::open(path)
        .map_err(|error| ovt_core::Error::Audio(format!("open audio file: {error}")))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|error| ovt_core::Error::Audio(format!("unsupported audio file: {error}")))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| ovt_core::Error::Audio("the file contains no audio track".into()))?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.unwrap_or(0);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|error| ovt_core::Error::Audio(format!("unsupported audio codec: {error}")))?;
    let mut mono: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(SymphoniaError::IoError(error))
                if error.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => break,
            Err(error) => {
                return Err(ovt_core::Error::Audio(format!("read audio file: {error}")));
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            // A damaged frame in an otherwise good file is skipped, like a
            // single dropped word rather than a failed transcription.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::ResetRequired) => break,
            Err(error) => {
                return Err(ovt_core::Error::Audio(format!(
                    "decode audio file: {error}"
                )));
            }
        };
        if sample_rate == 0 {
            sample_rate = decoded.spec().rate;
        }
        let spec = *decoded.spec();
        let channels = spec.channels.count().max(1);
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        for frame in buffer.samples().chunks(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
        if sample_rate > 0 && mono.len() as u64 >= u64::from(sample_rate) * MAX_IMPORT_SECONDS {
            return Err(ovt_core::Error::Audio(format!(
                "audio files longer than {} minutes are not supported",
                MAX_IMPORT_SECONDS / 60
            )));
        }
    }
    if sample_rate == 0 {
        return Err(ovt_core::Error::Audio(
            "the audio track has no sample rate".into(),
        ));
    }
    if mono.is_empty() {
        return Err(ovt_core::Error::Audio("the audio file is empty".into()));
    }
    Ok((mono, sample_rate))
}

/// Apply the configured microphone boost, clipping at full scale so a loud
/// input cannot wrap around into noise.
fn amplify(value: f32, gain: f32) -> f32 {
    (value * gain).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::amplify;
    use super::store_chunk;
    use std::sync::mpsc::channel;
    use std::sync::Mutex;

    #[test]
    fn a_pending_take_is_streamed_instead_of_buffered() {
        let (tx, rx) = channel();
        let buffer = Mutex::new(Vec::new());
        store_chunk(vec![0.25, -0.25], Some(&tx), &buffer);
        assert!(buffer.lock().unwrap().is_empty(), "the heap must stay flat");
        assert_eq!(rx.try_recv().unwrap(), vec![0.25, -0.25]);
        // Without a file (the microphone test) the samples stay in memory.
        store_chunk(vec![0.5], None, &buffer);
        assert_eq!(*buffer.lock().unwrap(), vec![0.5]);
    }

    #[test]
    fn boost_is_linear_and_clips_at_full_scale() {
        assert!((amplify(0.25, 2.0) - 0.5).abs() < f32::EPSILON);
        assert!((amplify(-0.25, 2.0) + 0.5).abs() < f32::EPSILON);
        assert_eq!(amplify(0.9, 4.0), 1.0);
        assert_eq!(amplify(-0.9, 4.0), -1.0);
        // Flat gain leaves the signal alone.
        assert!((amplify(0.3, 1.0) - 0.3).abs() < f32::EPSILON);
    }

    #[test]
    fn decodes_a_wav_file_to_mono() {
        let samples: Vec<f32> = (0..1600)
            .map(|index| (index as f32 / 1600.0 * std::f32::consts::TAU).sin() * 0.5)
            .collect();
        let bytes = ovt_core::wav::encode_wav_mono(&samples, 16_000);
        let path = std::env::temp_dir().join(format!("ovt-decode-{}.wav", uuid::Uuid::new_v4()));
        std::fs::write(&path, &bytes).unwrap();
        let (decoded, rate) = super::decode_audio_file(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(rate, 16_000);
        assert_eq!(decoded.len(), samples.len());
        assert!((decoded[10] - samples[10]).abs() < 0.02);
    }
}
