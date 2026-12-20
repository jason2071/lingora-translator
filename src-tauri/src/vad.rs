use silero::{SampleRate, Session, StreamState};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const MODEL_CHUNK: usize = 512; // 32 ms at 16 kHz
const CHUNK_BYTES: usize = MODEL_CHUNK * 2;
const PRE_ROLL_CHUNKS: usize = 2; // 64 ms kept before speech starts
const ON_THRESHOLD: f32 = 0.4;
const OFF_THRESHOLD: f32 = 0.2;
const HANGOVER: Duration = Duration::from_millis(450);

/// Silero-VAD gate: only lets speech (plus a short pre-roll/hangover) through;
/// music/silence gets replaced with zeros of the same length.
pub struct Gate {
    session: Session,
    stream: StreamState,
    pending: Vec<u8>,
    pre_roll: VecDeque<Vec<u8>>,
    open: bool,
    last_speech: Instant,
}

impl Gate {
    pub fn new() -> Result<Self, String> {
        let session = Session::bundled().map_err(|e| e.to_string())?;
        Ok(Self {
            session,
            stream: StreamState::new(SampleRate::Rate16k),
            pending: Vec::with_capacity(CHUNK_BYTES),
            pre_roll: VecDeque::with_capacity(PRE_ROLL_CHUNKS),
            open: false,
            last_speech: Instant::now(),
        })
    }

    pub fn push(&mut self, pcm: &[u8], now: Instant) -> Vec<Vec<u8>> {
        self.pending.extend_from_slice(pcm);
        let mut out = Vec::new();
        while self.pending.len() >= CHUNK_BYTES {
            let chunk: Vec<u8> = self.pending.drain(..CHUNK_BYTES).collect();
            let mut samples = [0f32; MODEL_CHUNK];
            for (i, sample) in samples.iter_mut().enumerate() {
                *sample = i16::from_le_bytes([chunk[i * 2], chunk[i * 2 + 1]]) as f32 / 32768.0;
            }
            let prob = self.session.infer_chunk(&mut self.stream, &samples).unwrap_or(0.0);
            let speaking = prob >= ON_THRESHOLD || (self.open && prob >= OFF_THRESHOLD);
            if speaking {
                self.last_speech = now;
            }
            if speaking && !self.open {
                self.open = true;
                while let Some(previous) = self.pre_roll.pop_front() {
                    out.push(previous);
                }
                out.push(chunk);
            } else if speaking {
                out.push(chunk);
            } else if self.open && now.duration_since(self.last_speech) <= HANGOVER {
                out.push(chunk);
            } else {
                if self.open {
                    self.open = false;
                    self.pre_roll.clear();
                }
                if self.pre_roll.len() == PRE_ROLL_CHUNKS {
                    self.pre_roll.pop_front();
                }
                self.pre_roll.push_back(chunk);
                out.push(vec![0u8; CHUNK_BYTES]);
            }
        }
        out
    }
}

/// Runs VAD gating on its own thread. If the model fails to load, audio is passed through untouched.
pub fn spawn_gate(
    mut raw: mpsc::Receiver<Vec<u8>>,
    gated: mpsc::Sender<Vec<u8>>,
    stop: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut gate = match Gate::new() {
            Ok(gate) => gate,
            Err(err) => {
                eprintln!("[vad] model unavailable, passing audio through: {err}");
                while let Some(chunk) = raw.blocking_recv() {
                    if stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let _ = gated.try_send(chunk);
                }
                return;
            }
        };
        while let Some(chunk) = raw.blocking_recv() {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            for gated_chunk in gate.push(&chunk, Instant::now()) {
                let _ = gated.try_send(gated_chunk);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rms(bytes: &[u8]) -> f64 {
        let sum: f64 = bytes
            .chunks_exact(2)
            .map(|p| {
                let s = i16::from_le_bytes([p[0], p[1]]) as f64;
                s * s
            })
            .sum();
        (sum / (bytes.len() / 2) as f64).sqrt()
    }

    #[test]
    fn speech_passes_through_when_fixture_available() {
        let Ok(path) = std::env::var("LINGORA_VAD_TEST_WAV") else {
            return;
        };
        let bytes = std::fs::read(path).expect("read test wav");
        let data_pos = bytes
            .windows(4)
            .position(|w| w == b"data")
            .expect("wav data chunk")
            + 8;
        let pcm = &bytes[data_pos..];
        let mut gate = Gate::new().expect("bundled silero model");
        let start = Instant::now();
        let mut chunks = Vec::new();
        for (i, piece) in pcm.chunks(640).enumerate() {
            chunks.extend(gate.push(piece, start + Duration::from_millis(20 * i as u64)));
        }
        let loud = chunks.iter().filter(|chunk| rms(chunk) > 100.0).count();
        assert!(loud > 5, "expected speech chunks to pass, got {loud}");
    }

    #[test]
    fn silence_and_noise_are_replaced_with_zeros() {
        let mut gate = Gate::new().expect("bundled silero model");
        let now = Instant::now();
        // 0.5 s of digital silence then 0.5 s of white noise: neither is speech.
        let silence = vec![0u8; 16000]; // 0.5 s of s16
        let mut noise = Vec::with_capacity(16000);
        let mut seed: u32 = 0x1234_5678;
        for _ in 0..16000 / 2 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let sample = ((seed >> 16) as i16) / 4;
            noise.extend_from_slice(&sample.to_le_bytes());
        }
        let mut out = gate.push(&silence, now);
        out.extend(gate.push(&noise, now + Duration::from_millis(500)));
        assert!(!out.is_empty());
        assert!(out.iter().all(|chunk| rms(chunk) == 0.0), "non-speech should be gated to silence");
    }
}
