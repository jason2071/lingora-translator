use crate::settings;
use crate::soniox::Line;
use crate::Inner;
use serde::Serialize;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

// ---------- Model files ----------

const SENSEVOICE_URL: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/model.int8.onnx";
const TOKENS_URL: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/main/tokens.txt";
const SPEAKER_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx";
const THAI_ENCODER_URL: &str =
    "https://huggingface.co/lomasub/lomasub-open-onnx/resolve/main/encoder.int8.onnx";
const THAI_DECODER_URL: &str =
    "https://huggingface.co/lomasub/lomasub-open-onnx/resolve/main/decoder.int8.onnx";
const THAI_TOKENS_URL: &str =
    "https://huggingface.co/lomasub/lomasub-open-onnx/resolve/main/tokens.txt";
const LID_ENCODER_URL: &str =
    "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/main/tiny-encoder.int8.onnx";
const LID_DECODER_URL: &str =
    "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-tiny/resolve/main/tiny-decoder.int8.onnx";

const MIN_MODEL_BYTES: u64 = 50_000_000;
const MIN_TOKENS_BYTES: u64 = 1_000;
const MIN_SPEAKER_BYTES: u64 = 1_000_000;
const MIN_THAI_ENCODER_BYTES: u64 = 50_000_000;
const MIN_THAI_DECODER_BYTES: u64 = 100_000_000;
const MIN_THAI_TOKENS_BYTES: u64 = 100_000;
const MIN_LID_ENCODER_BYTES: u64 = 10_000_000;
const MIN_LID_DECODER_BYTES: u64 = 50_000_000;

#[derive(Default)]
pub struct DownloadState {
    pub running: bool,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
}

#[derive(Serialize)]
pub struct LocalStatus {
    pub asr_ready: bool,
    pub thai_ready: bool,
    pub lid_ready: bool,
    pub speaker_ready: bool,
    pub model_dir: String,
    pub downloading: bool,
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub error: Option<String>,
}

pub struct ModelPaths {
    pub dir: PathBuf,
    pub model: PathBuf,
    pub tokens: PathBuf,
    pub speaker: PathBuf,
    pub thai_encoder: PathBuf,
    pub thai_decoder: PathBuf,
    pub thai_tokens: PathBuf,
    pub lid_encoder: PathBuf,
    pub lid_decoder: PathBuf,
}

pub fn model_paths() -> ModelPaths {
    let dir = settings::app_dir().join("models").join("local");
    ModelPaths {
        model: dir.join("sensevoice.int8.onnx"),
        tokens: dir.join("tokens.txt"),
        speaker: dir.join("speaker_campplus.onnx"),
        thai_encoder: dir.join("lomasub-encoder.int8.onnx"),
        thai_decoder: dir.join("lomasub-decoder.int8.onnx"),
        thai_tokens: dir.join("lomasub-tokens.txt"),
        lid_encoder: dir.join("whisper-tiny-encoder.int8.onnx"),
        lid_decoder: dir.join("whisper-tiny-decoder.int8.onnx"),
        dir,
    }
}

fn file_at_least(path: &std::path::Path, min: u64) -> bool {
    fs::metadata(path).map(|m| m.len() >= min).unwrap_or(false)
}

pub fn asr_ready() -> bool {
    let p = model_paths();
    file_at_least(&p.model, MIN_MODEL_BYTES) && file_at_least(&p.tokens, MIN_TOKENS_BYTES)
}

pub fn thai_asr_ready() -> bool {
    let p = model_paths();
    file_at_least(&p.thai_encoder, MIN_THAI_ENCODER_BYTES)
        && file_at_least(&p.thai_decoder, MIN_THAI_DECODER_BYTES)
        && file_at_least(&p.thai_tokens, MIN_THAI_TOKENS_BYTES)
}

pub fn lid_ready() -> bool {
    let p = model_paths();
    file_at_least(&p.lid_encoder, MIN_LID_ENCODER_BYTES)
        && file_at_least(&p.lid_decoder, MIN_LID_DECODER_BYTES)
}

pub fn auto_asr_ready() -> bool {
    asr_ready() && thai_asr_ready() && lid_ready()
}

pub fn speaker_ready() -> bool {
    file_at_least(&model_paths().speaker, MIN_SPEAKER_BYTES)
}

pub fn status(inner: &Inner) -> LocalStatus {
    let dl = inner.local_dl.lock().unwrap();
    LocalStatus {
        asr_ready: asr_ready(),
        thai_ready: thai_asr_ready(),
        lid_ready: lid_ready(),
        speaker_ready: speaker_ready(),
        model_dir: model_paths().dir.to_string_lossy().to_string(),
        downloading: dl.running,
        label: dl.label.clone(),
        done: dl.done,
        total: dl.total,
        error: dl.error.clone(),
    }
}

pub async fn download_models(inner: Arc<Inner>) {
    {
        let mut dl = inner.local_dl.lock().unwrap();
        if dl.running {
            return;
        }
        *dl = DownloadState {
            running: true,
            label: "เตรียมดาวน์โหลด…".into(),
            done: 0,
            total: 0,
            error: None,
        };
    }
    let paths = model_paths();
    let _ = fs::create_dir_all(&paths.dir);
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            let mut dl = inner.local_dl.lock().unwrap();
            dl.running = false;
            dl.error = Some(err.to_string());
            return;
        }
    };

    let files: [(&str, &str, &PathBuf, u64); 8] = [
        ("SenseVoiceSmall", SENSEVOICE_URL, &paths.model, MIN_MODEL_BYTES),
        ("tokens.txt", TOKENS_URL, &paths.tokens, MIN_TOKENS_BYTES),
        ("Speaker embedding", SPEAKER_URL, &paths.speaker, MIN_SPEAKER_BYTES),
        (
            "Lomasub encoder (ไทย)",
            THAI_ENCODER_URL,
            &paths.thai_encoder,
            MIN_THAI_ENCODER_BYTES,
        ),
        (
            "Lomasub decoder (ไทย)",
            THAI_DECODER_URL,
            &paths.thai_decoder,
            MIN_THAI_DECODER_BYTES,
        ),
        (
            "Lomasub tokens (ไทย)",
            THAI_TOKENS_URL,
            &paths.thai_tokens,
            MIN_THAI_TOKENS_BYTES,
        ),
        (
            "Whisper Tiny encoder (ตรวจจับภาษา)",
            LID_ENCODER_URL,
            &paths.lid_encoder,
            MIN_LID_ENCODER_BYTES,
        ),
        (
            "Whisper Tiny decoder (ตรวจจับภาษา)",
            LID_DECODER_URL,
            &paths.lid_decoder,
            MIN_LID_DECODER_BYTES,
        ),
    ];
    let mut error = None;
    for (label, url, path, min_size) in files {
        if file_at_least(path, min_size) {
            continue;
        }
        {
            let mut dl = inner.local_dl.lock().unwrap();
            dl.label = format!("กำลังดาวน์โหลด {label}…");
            dl.done = 0;
            dl.total = 0;
        }
        if let Err(err) = download_one(&client, url, path, &inner, min_size).await {
            error = Some(format!("{label}: {err}"));
            break;
        }
    }
    let mut dl = inner.local_dl.lock().unwrap();
    dl.running = false;
    dl.error = error;
    if dl.error.is_none() {
        dl.label = "โหลดโมเดลครบแล้ว".into();
        dl.done = 0;
        dl.total = 0;
    } else {
        dl.label.clear();
    }
}

async fn download_one(
    client: &reqwest::Client,
    url: &str,
    path: &std::path::Path,
    inner: &Arc<Inner>,
    min_size: u64,
) -> Result<(), String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("เชื่อมต่อไม่สำเร็จ: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let total = response.content_length().unwrap_or(0);
    {
        let mut dl = inner.local_dl.lock().unwrap();
        dl.total = total;
    }
    let part = path.with_extension("part");
    let mut file = fs::File::create(&part).map_err(|e| e.to_string())?;
    let mut done: u64 = 0;
    loop {
        match response.chunk().await {
            Ok(Some(bytes)) => {
                file.write_all(&bytes).map_err(|e| e.to_string())?;
                done += bytes.len() as u64;
                let mut dl = inner.local_dl.lock().unwrap();
                dl.done = done;
            }
            Ok(None) => break,
            Err(err) => {
                let _ = fs::remove_file(&part);
                return Err(format!("ดาวน์โหลดขาดช่วง: {err}"));
            }
        }
    }
    drop(file);
    let size = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if size < min_size {
        let _ = fs::remove_file(&part);
        return Err(format!("ไฟล์ไม่ครบ ({size} bytes)"));
    }
    fs::rename(&part, path).map_err(|e| e.to_string())?;
    Ok(())
}

// ---------- LM Studio HTTP ----------

pub fn normalize_base_url(raw: &str) -> String {
    let mut url = raw.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        url = "http://127.0.0.1:1235/v1".into();
    }
    if !url.ends_with("/v1") {
        url.push_str("/v1");
    }
    url
}

pub async fn list_models(base_url: &str) -> Result<Vec<String>, String> {
    let base = normalize_base_url(base_url);
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(format!("{base}/models"))
        .send()
        .await
        .map_err(|e| format!("เชื่อมต่อ LM Studio ไม่ได้: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("LM Studio ตอบ {}", response.status().as_u16()));
    }
    let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    let mut ids: Vec<String> = body
        .get("data")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    if ids.is_empty() {
        return Err("ไม่พบโมเดลใน LM Studio — โหลดโมเดลก่อน".into());
    }
    Ok(ids)
}

// ---------- Local pipeline ----------

#[derive(Clone)]
pub struct LocalConfig {
    pub base_url: String,
    pub model: String,
    pub diarize: bool,
    pub language: String,
    pub target_language: String,
}

struct Job {
    index: usize,
    text: String,
}

pub fn start(
    inner: Arc<Inner>,
    audio_rx: mpsc::Receiver<Vec<u8>>,
    stop: Arc<AtomicBool>,
    cfg: LocalConfig,
    session: u64,
) -> Result<(), String> {
    let (job_tx, job_rx) = std::sync::mpsc::sync_channel::<Job>(32);
    let t_inner = inner.clone();
    let t_stop = stop.clone();
    let t_cfg = cfg.clone();
    std::thread::Builder::new()
        .name("local-translate".into())
        .spawn(move || run_translator(t_inner, job_rx, t_stop, t_cfg, session))
        .map_err(|e| e.to_string())?;
    let a_inner = inner;
    let a_stop = stop;
    std::thread::Builder::new()
        .name("local-asr".into())
        .spawn(move || run_asr(a_inner, audio_rx, job_tx, a_stop, cfg, session))
        .map_err(|e| e.to_string())?;
    Ok(())
}

const FRAME: usize = 512; // 32 ms @ 16 kHz
const MAX_CHUNK_SAMPLES: usize = 16_000 * 5; // 5.0 s — fewer, more readable lines
const OVERLAP_SAMPLES: usize = 16_000 * 3 / 10; // 0.30 s
const SILENCE_FRAMES_END: usize = 15; // ~480 ms of silence closes a chunk
const PRE_ROLL_FRAMES: usize = 6; // ~192 ms kept before speech starts
const MIN_SPEECH_SAMPLES: usize = 16_000 / 5; // 200 ms
const SPEECH_RMS: f32 = 0.003;

// Cosine thresholds for CAM++ speaker embeddings. Chunks are short and can be
// noisy, so a strict threshold splits one person into many speakers.
const SPEAKER_MATCH_SIM: f32 = 0.45;
const SPEAKER_STICKY_SIM: f32 = 0.35;
const MAX_SPEAKERS: usize = 15;

struct Chunk {
    samples: Vec<f32>,
    overlap: bool,
    pause_ms: u64,
}

struct Chunker {
    buf: Vec<f32>,
    silence_frames: usize,
    saw_speech: bool,
    speech_samples: usize,
    last_speech_end: usize,
    overlap_next: bool,
    lead_silence_frames: usize,
    prev_tail_frames: usize,
    had_chunk: bool,
}

const FRAME_MS: u64 = 32;

impl Chunker {
    fn new() -> Self {
        Self {
            buf: Vec::with_capacity(MAX_CHUNK_SAMPLES + FRAME * 2),
            silence_frames: 0,
            saw_speech: false,
            speech_samples: 0,
            last_speech_end: 0,
            overlap_next: false,
            lead_silence_frames: 0,
            prev_tail_frames: 0,
            had_chunk: false,
        }
    }

    fn reset(&mut self, with_overlap: bool, overlap: Vec<f32>, tail_frames: usize) {
        self.buf = overlap;
        self.silence_frames = 0;
        self.saw_speech = with_overlap;
        self.speech_samples = if with_overlap { self.buf.len() } else { 0 };
        self.last_speech_end = self.buf.len();
        self.overlap_next = with_overlap;
        self.lead_silence_frames = 0;
        self.prev_tail_frames = tail_frames;
        self.had_chunk = true;
    }

    fn pause_ms(&self) -> u64 {
        if self.had_chunk {
            (self.prev_tail_frames + self.lead_silence_frames) as u64 * FRAME_MS
        } else {
            0
        }
    }

    fn push_frame(&mut self, frame: &[f32]) -> Option<Chunk> {
        let rms = (frame.iter().map(|x| x * x).sum::<f32>() / frame.len() as f32).sqrt();
        let active = rms > SPEECH_RMS;
        let overlap_flag = self.overlap_next;
        self.buf.extend_from_slice(frame);
        if active {
            self.silence_frames = 0;
            self.saw_speech = true;
            self.speech_samples += frame.len();
            self.last_speech_end = self.buf.len();
        } else {
            self.silence_frames += 1;
            if !self.saw_speech {
                self.lead_silence_frames += 1;
            }
        }
        if !self.saw_speech {
            let max = PRE_ROLL_FRAMES * FRAME;
            if self.buf.len() > max {
                let drain = self.buf.len() - max;
                self.buf.drain(..drain);
                self.last_speech_end = self.buf.len();
            }
            return None;
        }
        if self.silence_frames >= SILENCE_FRAMES_END {
            let chunk = self.buf[..self.last_speech_end].to_vec();
            let speech = self.speech_samples;
            let pause_ms = self.pause_ms();
            self.reset(false, Vec::new(), SILENCE_FRAMES_END);
            if speech >= MIN_SPEECH_SAMPLES && chunk.len() >= MIN_SPEECH_SAMPLES {
                Some(Chunk {
                    samples: chunk,
                    overlap: overlap_flag,
                    pause_ms,
                })
            } else {
                None
            }
        } else if self.buf.len() >= MAX_CHUNK_SAMPLES {
            let chunk = self.buf.clone();
            let speech = self.speech_samples;
            let pause_ms = self.pause_ms();
            let carry = chunk[chunk.len() - OVERLAP_SAMPLES..].to_vec();
            self.reset(true, carry, 0);
            if speech >= MIN_SPEECH_SAMPLES {
                Some(Chunk {
                    samples: chunk,
                    overlap: overlap_flag,
                    pause_ms,
                })
            } else {
                None
            }
        } else {
            None
        }
    }
}

/// Remove SenseVoice special tags like `<|zh|>` and extra whitespace.
fn clean_text(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find("<|") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("|>") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ").trim().to_string()
}

/// Strip words/chars at the start of `next` that repeat the end of `prev` (chunk overlap).
fn dedupe_overlap(prev: &str, next: &str) -> String {
    let normalize = |s: &str| -> Vec<char> { s.chars().filter(|c| c.is_alphanumeric()).collect() };
    let p = normalize(prev);
    let n = normalize(next);
    if p.is_empty() || n.is_empty() {
        return next.trim().to_string();
    }
    let max_k = p.len().min(n.len()).min(24);
    let mut k = 0;
    for cand in (2..=max_k).rev() {
        if p[p.len() - cand..] == n[..cand] {
            k = cand;
            break;
        }
    }
    if k == 0 {
        return next.trim().to_string();
    }
    let mut seen = 0;
    let mut cut = next.len();
    for (i, c) in next.char_indices() {
        if c.is_alphanumeric() {
            seen += 1;
            if seen == k {
                cut = i + c.len_utf8();
                break;
            }
        }
    }
    next[cut..]
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .trim()
        .to_string()
}

struct SpeakerBook {
    centroids: Vec<(Vec<f32>, u32)>,
    last: String,
    last_index: Option<usize>,
}

fn unit(v: &[f32]) -> Option<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm < 1e-6 {
        None
    } else {
        Some(v.iter().map(|x| x / norm).collect())
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

impl SpeakerBook {
    fn new() -> Self {
        Self {
            centroids: Vec::new(),
            last: "1".into(),
            last_index: None,
        }
    }

    fn update(&mut self, idx: usize, emb: &[f32]) {
        let (centroid, count) = &mut self.centroids[idx];
        let new_count = *count + 1;
        for (slot, value) in centroid.iter_mut().zip(emb) {
            *slot = (*slot * (*count as f32) + *value) / new_count as f32;
        }
        *count = new_count;
        if let Some(updated) = unit(centroid) {
            *centroid = updated;
        }
    }

    fn set_last(&mut self, idx: usize) -> String {
        let label = format!("{}", idx + 1);
        self.last = label.clone();
        self.last_index = Some(idx);
        label
    }

    fn assign(&mut self, embedding: Option<Vec<f32>>) -> String {
        let Some(emb) = embedding.and_then(|v| unit(&v)) else {
            return self.last.clone();
        };
        let mut best: Option<(usize, f32)> = None;
        for (i, (centroid, _)) in self.centroids.iter().enumerate() {
            let sim = cosine(centroid, &emb);
            if best.map(|(_, s)| sim > s).unwrap_or(true) {
                best = Some((i, sim));
            }
        }
        if let Some((i, sim)) = best {
            if sim >= SPEAKER_MATCH_SIM {
                self.update(i, &emb);
                return self.set_last(i);
            }
        }
        // Short or noisy chunks often score lower than a clean match; keep the
        // previous speaker instead of creating a new one on every weak match.
        if let Some(idx) = self.last_index.filter(|&i| i < self.centroids.len()) {
            if cosine(&self.centroids[idx].0, &emb) >= SPEAKER_STICKY_SIM {
                return self.set_last(idx);
            }
        }
        if self.centroids.len() < MAX_SPEAKERS {
            self.centroids.push((emb, 1));
            let idx = self.centroids.len() - 1;
            return self.set_last(idx);
        }
        if let Some((i, _)) = best {
            return self.set_last(i);
        }
        self.last.clone()
    }
}

fn sense_voice_recognizer(
    paths: &ModelPaths,
    language: &str,
) -> Option<sherpa_onnx::OfflineRecognizer> {
    let mut config = sherpa_onnx::OfflineRecognizerConfig::default();
    config.model_config.sense_voice.model = Some(paths.model.to_string_lossy().to_string());
    config.model_config.sense_voice.language = Some(match language {
        "zh" => "zh".into(),
        "en" => "en".into(),
        "ja" => "ja".into(),
        _ => "auto".into(),
    });
    config.model_config.sense_voice.use_itn = true;
    config.model_config.tokens = Some(paths.tokens.to_string_lossy().to_string());
    config.model_config.num_threads = 4;
    config.model_config.provider = Some("cpu".into());
    sherpa_onnx::OfflineRecognizer::create(&config)
}

fn lomasub_recognizer(paths: &ModelPaths) -> Option<sherpa_onnx::OfflineRecognizer> {
    let mut config = sherpa_onnx::OfflineRecognizerConfig::default();
    config.model_config.whisper.encoder =
        Some(paths.thai_encoder.to_string_lossy().to_string());
    config.model_config.whisper.decoder =
        Some(paths.thai_decoder.to_string_lossy().to_string());
    config.model_config.whisper.language = Some("th".into());
    config.model_config.whisper.task = Some("transcribe".into());
    config.model_config.tokens = Some(paths.thai_tokens.to_string_lossy().to_string());
    config.model_config.num_threads = 4;
    config.model_config.provider = Some("cpu".into());
    sherpa_onnx::OfflineRecognizer::create(&config)
}

fn language_id(paths: &ModelPaths) -> Option<sherpa_onnx::SpokenLanguageIdentification> {
    let config = sherpa_onnx::SpokenLanguageIdentificationConfig {
        whisper: sherpa_onnx::SpokenLanguageIdentificationWhisperConfig {
            encoder: Some(paths.lid_encoder.to_string_lossy().to_string()),
            decoder: Some(paths.lid_decoder.to_string_lossy().to_string()),
            tail_paddings: 0,
        },
        num_threads: 1,
        debug: false,
        provider: Some("cpu".into()),
    };
    sherpa_onnx::SpokenLanguageIdentification::create(&config)
}

fn run_asr(
    inner: Arc<Inner>,
    mut rx: mpsc::Receiver<Vec<u8>>,
    jobs: std::sync::mpsc::SyncSender<Job>,
    stop: Arc<AtomicBool>,
    cfg: LocalConfig,
    session: u64,
) {
    let paths = model_paths();
    let auto = cfg.language == "auto";
    let lid = if auto { language_id(&paths) } else { None };
    let general = if cfg.language != "th" {
        sense_voice_recognizer(&paths, if auto { "auto" } else { &cfg.language })
    } else {
        None
    };
    let thai = if cfg.language == "th" || auto {
        lomasub_recognizer(&paths)
    } else {
        None
    };
    let loaded = if auto {
        lid.is_some() && general.is_some() && thai.is_some()
    } else if cfg.language == "th" {
        thai.is_some()
    } else {
        general.is_some()
    };
    if !loaded {
        set_error(
            &inner,
            session,
            "โหลดโมเดลแปลในเครื่องไม่สำเร็จ — ตรวจสอบที่ ตั้งค่า → Local (ฟรี)".into(),
        );
        stop.store(true, Ordering::SeqCst);
        return;
    }

    let speaker = if cfg.diarize && speaker_ready() {
        let ec = sherpa_onnx::SpeakerEmbeddingExtractorConfig {
            model: Some(paths.speaker.to_string_lossy().to_string()),
            num_threads: 2,
            debug: false,
            provider: Some("cpu".into()),
        };
        sherpa_onnx::SpeakerEmbeddingExtractor::create(&ec)
    } else {
        None
    };
    let mut book = SpeakerBook::new();
    {
        let mut live = inner.live.lock().unwrap();
        if live.session_id != session {
            return;
        }
        if live.status != "error" {
            live.status = "live".into();
            live.message.clear();
        }
    }

    let mut chunker = Chunker::new();
    let mut pending_bytes: Vec<u8> = Vec::new();
    let mut frame = vec![0f32; FRAME];
    let mut prev_text = String::new();

    while !stop.load(Ordering::Relaxed) {
        let Some(bytes) = rx.blocking_recv() else {
            break;
        };
        if bytes.is_empty() {
            continue;
        }
        pending_bytes.extend_from_slice(&bytes);
        let mut offset = 0;
        while offset + FRAME * 2 <= pending_bytes.len() {
            let slice = &pending_bytes[offset..offset + FRAME * 2];
            for i in 0..FRAME {
                frame[i] = i16::from_le_bytes([slice[i * 2], slice[i * 2 + 1]]) as f32 / 32768.0;
            }
            offset += FRAME * 2;
            let Some(chunk) = chunker.push_frame(&frame) else {
                continue;
            };
            let raw_text = if auto {
                let lang = lid
                    .as_ref()
                    .and_then(|id| {
                        let ls = id.create_stream();
                        ls.accept_waveform(16_000, &chunk.samples);
                        id.compute(&ls).map(|r| r.lang)
                    })
                    .unwrap_or_default();
                let rec = if lang == "th" {
                    thai.as_ref()
                } else {
                    general.as_ref()
                };
                rec.map(|rec| {
                    let stream = rec.create_stream();
                    stream.accept_waveform(16_000, &chunk.samples);
                    rec.decode(&stream);
                    stream.get_result().map(|r| r.text).unwrap_or_default()
                })
                .unwrap_or_default()
            } else {
                let rec = if cfg.language == "th" {
                    thai.as_ref()
                } else {
                    general.as_ref()
                };
                rec.map(|rec| {
                    let stream = rec.create_stream();
                    stream.accept_waveform(16_000, &chunk.samples);
                    rec.decode(&stream);
                    stream.get_result().map(|r| r.text).unwrap_or_default()
                })
                .unwrap_or_default()
            };
            let text = clean_text(&raw_text);
            let text = if chunk.overlap {
                dedupe_overlap(&prev_text, &text)
            } else {
                text
            };
            if text.is_empty() {
                continue;
            }
            let embedding = if chunk.samples.len() >= 11_200 {
                speaker.as_ref().and_then(|extractor| {
                    let es = extractor.create_stream()?;
                    es.accept_waveform(16_000, &chunk.samples);
                    if extractor.is_ready(&es) {
                        extractor.compute(&es)
                    } else {
                        None
                    }
                })
            } else {
                None
            };
            let spk = if speaker.is_some() {
                book.assign(embedding)
            } else {
                "1".into()
            };
            let pause_ms = chunk.pause_ms;
            prev_text = text.clone();
            let index = {
                let mut live = inner.live.lock().unwrap();
                if live.session_id != session {
                    break;
                }
                live.lines.push(Line {
                    speaker: spk,
                    ts: settings::now_ms(),
                    original: text.clone(),
                    translation: String::new(),
                    pause_ms,
                });
                live.lines.len() - 1
            };
            crate::persist_session(&inner);
            if jobs.try_send(Job { index, text }).is_err() {
                // Translation queue is full: keep the card, skip this translation.
                let mut live = inner.live.lock().unwrap();
                if live.session_id == session {
                    live.message = "ประมวลผลไม่ทัน — ข้ามคำแปลบางช่วง".into();
                }
            }
        }
        if offset > 0 {
            pending_bytes.drain(..offset);
        }
    }
}

fn friendly_translate_error(err: &str) -> String {
    if err.starts_with("เชื่อมต่อไม่ได้") {
        "ระบบแปลในเครื่องไม่ตอบสนอง — ตรวจสอบว่าเปิด LM Studio ไว้".into()
    } else if err.starts_with("HTTP ") {
        "ระบบแปลในเครื่องขัดข้อง — ลองใหม่อีกครั้ง".into()
    } else {
        "แปลไม่สำเร็จ — ลองใหม่อีกครั้ง".into()
    }
}

fn set_error(inner: &Arc<Inner>, session: u64, message: String) {
    let mut live = inner.live.lock().unwrap();
    if live.session_id == session {
        live.status = "error".into();
        live.message = message;
    }
}

fn run_translator(
    inner: Arc<Inner>,
    rx: std::sync::mpsc::Receiver<Job>,
    stop: Arc<AtomicBool>,
    cfg: LocalConfig,
    session: u64,
) {
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .connect_timeout(Duration::from_secs(2))
        .build()
    else {
        return;
    };
    let base = normalize_base_url(&cfg.base_url);
    let mut history: Vec<(String, String)> = Vec::new();
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let job = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(job) => job,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        };
        if stop.load(Ordering::Relaxed) {
            break;
        }
        match translate(
            &client,
            &base,
            &cfg.model,
            &job.text,
            &history,
            &cfg.target_language,
        ) {
            Ok(thai) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut live = inner.live.lock().unwrap();
                if live.session_id != session {
                    break;
                }
                if let Some(line) = live.lines.get_mut(job.index) {
                    line.translation = thai.clone();
                }
                live.message.clear();
                drop(live);
                crate::persist_session(&inner);
                history.push((job.text, thai));
                if history.len() > 3 {
                    history.remove(0);
                }
            }
            Err(err) => {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                let mut live = inner.live.lock().unwrap();
                if live.session_id == session {
                    live.message = friendly_translate_error(&err);
                    if live.status == "connecting" {
                        live.status = "live".into();
                    }
                }
            }
        }
    }
}

const TRANSLATE_SYSTEM: &str = r#"You are a professional subtitle translator. Translate the user's Chinese, English, or Japanese text into natural, concise Thai for subtitles.

Rules:
- Output ONLY the Thai translation. No explanations, no quotes, no original text.
- NEVER output Chinese, Japanese, Korean or English characters (except necessary proper nouns and numbers).
- NEVER use Thai polite or conversational sentence-ending particles such as ครับ, ค่ะ, คะ, นะ, จ้ะ, จ้า, สิ, ฮะ. Write flat, natural subtitle Thai without them.
- Translate the whole sentence; do not leave anything untranslated.
- Keep it short and natural for subtitles.

Examples:
用户: 谢谢大家的支持。
ผู้ช่วย: ขอบคุณทุกคนที่ซัพพอร์ต
用户: 这是什么？
ผู้ช่วย: นี่คืออะไร
用户: 今天我们要抽奖送三份礼物。
ผู้ช่วย: วันนี้เราจะจับรางวัลของขวัญ 3 รางวัล
用户: 主播皮肤真好，用的是什么产品？
ผู้ช่วย: ผิวโฮสต์ดีมาก ใช้ผลิตภัณฑ์อะไร
用户: 你们觉得怎么样？喜欢的话扣个1。
ผู้ช่วย: คิดว่าไงบ้าง ชอบก็พิมพ์ 1"#;

const TRANSLATE_SYSTEM_EN: &str = r#"You are a professional subtitle translator. Translate the user's Chinese, Thai, Japanese, or English text into natural, concise English for subtitles.

Rules:
- Output ONLY the English translation. No explanations, no quotes, no original text.
- NEVER output Chinese, Japanese, Korean or Thai characters (except necessary proper nouns and numbers).
- Translate the whole sentence; do not leave anything untranslated.
- Keep it short and natural for subtitles.

Examples:
用户: 谢谢大家的支持。
Assistant: Thanks everyone for the support.
用户: 这是什么？
Assistant: What is this?
用户: 今天我们要抽奖送三份礼物。
Assistant: Today we're giving away three gifts."#;

const TRANSLATE_SYSTEM_ZH: &str = r#"You are a professional subtitle translator. Translate the user's Chinese, Thai, Japanese, or English text into natural, concise Simplified Chinese for subtitles.

Rules:
- Output ONLY the Chinese translation. No explanations, no quotes, no original text.
- NEVER output Thai, Japanese or Korean characters (except necessary proper nouns and numbers).
- Translate the whole sentence; do not leave anything untranslated.
- Keep it short and natural for subtitles.

Examples:
用户: 谢谢大家的支持。
Assistant: 感谢大家的支持。
用户: 这是什么？
Assistant: 这是什么？
用户: 今天我们要抽奖送三份礼物。
Assistant: 今天我们要抽奖送三份礼物。"#;

fn has_thai(text: &str) -> bool {
    text.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c))
}

fn has_cjk(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x3040..=0x30FF
                | 0x3400..=0x4DBF
                | 0x4E00..=0x9FFF
                | 0xF900..=0xFAFF
                | 0xAC00..=0xD7AF
                | 0x20000..=0x2A6DF
        )
    })
}

fn has_han(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(
            c as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0x20000..=0x2A6DF
        )
    })
}

fn has_latin(text: &str) -> bool {
    text.chars().any(|c| c.is_ascii_alphabetic())
}

fn clean_translation(out: &str) -> String {
    out.trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '‘' | '’' | '`'))
        .trim()
        .to_string()
}

const THAI_PARTICLES_ANYWHERE: &[&str] = &[
    "ครับผม", "นะครับ", "นะคะ", "ครับ", "ค่ะ", "จ้ะ", "จ้า", "จ๊ะ", "ฮะ", "ฮ่ะ", "ข่ะ",
    "ข้ะ",
];
const THAI_PARTICLES_BOUNDARY: &[&str] = &["คะ", "คับ", "นะ", "สิ"];

fn particle_boundary(c: Option<char>) -> bool {
    match c {
        None => true,
        Some(c) => {
            c.is_whitespace()
                || c.is_ascii_punctuation()
                || matches!(c, '…' | '。' | '，' | '！' | '？' | '、' | '“' | '”' | '‘' | '’' | '«' | '»')
        }
    }
}

fn strip_thai_particles(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let mut matched = false;
        for particle in THAI_PARTICLES_ANYWHERE {
            if let Some(after) = rest.strip_prefix(particle) {
                rest = after;
                matched = true;
                break;
            }
        }
        if !matched {
            for particle in THAI_PARTICLES_BOUNDARY {
                if let Some(after) = rest.strip_prefix(particle) {
                    let next = after.chars().next();
                    if particle_boundary(next) {
                        rest = after;
                        matched = true;
                        break;
                    }
                }
            }
        }
        if matched {
            continue;
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    let mut tidy = String::with_capacity(out.len());
    let mut prev_space = false;
    for ch in out.chars() {
        if ch.is_whitespace() {
            if prev_space {
                continue;
            }
            prev_space = true;
            tidy.push(' ');
        } else {
            if prev_space && particle_boundary(Some(ch)) {
                tidy.pop();
            }
            prev_space = false;
            tidy.push(ch);
        }
    }
    tidy.trim().to_string()
}

fn valid_translation(source: &str, out: &str, target: &str) -> bool {
    let out = clean_translation(out);
    if out.is_empty() {
        return false;
    }
    let source_needs_text = source.chars().any(|c| c.is_alphabetic());
    match target {
        "en" => {
            !has_cjk(&out)
                && !has_thai(&out)
                && (!source_needs_text || has_latin(&out))
        }
        "zh" => has_han(&out) && !has_thai(&out),
        _ => !has_cjk(&out) && (!source_needs_text || has_thai(&out)),
    }
}

fn chat_request(
    client: &reqwest::blocking::Client,
    base: &str,
    model: &str,
    messages: &[serde_json::Value],
    temperature: f32,
    reasoning_effort: bool,
) -> Result<(u16, serde_json::Value), String> {
    let mut body = serde_json::json!({
        "model": model,
        "temperature": temperature,
        "max_tokens": 300,
        "stream": false,
        "messages": messages
    });
    if reasoning_effort {
        body["reasoning_effort"] = serde_json::json!("none");
    }
    let send = || -> Result<(u16, serde_json::Value), String> {
        let response = client
            .post(format!("{base}/chat/completions"))
            .json(&body)
            .send()
            .map_err(|e| format!("เชื่อมต่อไม่ได้ ({e})"))?;
        let status = response.status().as_u16();
        let value: serde_json::Value = response.json().unwrap_or(serde_json::Value::Null);
        Ok((status, value))
    };
    let (status, value) = send()?;
    // Older LM Studio builds may reject reasoning_effort; retry without it.
    if reasoning_effort
        && status == 400
        && value
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .map(|m| m.contains("reasoning_effort"))
            .unwrap_or(false)
    {
        return chat_request(client, base, model, messages, temperature, false);
    }
    Ok((status, value))
}

fn translate(
    client: &reqwest::blocking::Client,
    base: &str,
    model: &str,
    text: &str,
    history: &[(String, String)],
    target: &str,
) -> Result<String, String> {
    let system_prompt = match target {
        "en" => TRANSLATE_SYSTEM_EN,
        "zh" => TRANSLATE_SYSTEM_ZH,
        _ => TRANSLATE_SYSTEM,
    };
    let system = serde_json::json!({ "role": "system", "content": system_prompt });
    let user = serde_json::json!({ "role": "user", "content": text });
    let mut attempts = Vec::new();
    // 1) with recent context; 2-3) fresh, slightly more exploratory retries if output was not clean Thai.
    let mut first = vec![system.clone()];
    for (src, dst) in history {
        first.push(serde_json::json!({ "role": "user", "content": src }));
        first.push(serde_json::json!({ "role": "assistant", "content": dst }));
    }
    first.push(user.clone());
    attempts.push((first, 0.2f32));
    attempts.push((vec![system.clone(), user.clone()], 0.4));
    attempts.push((vec![system, user], 0.7));

    let mut last_error = String::new();
    for (messages, temperature) in attempts {
        let (status, value) = match chat_request(client, base, model, &messages, temperature, true) {
            Ok(result) => result,
            Err(err) => {
                last_error = err;
                continue;
            }
        };
        if !(200..300).contains(&status) {
            let detail = value
                .pointer("/error/message")
                .and_then(|v| v.as_str())
                .unwrap_or("error");
            last_error = format!("HTTP {status}: {detail}");
            continue;
        }
        let content = value
            .pointer("/choices/0/message/content")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let cleaned = clean_translation(content);
        let cleaned = if target == "th" {
            strip_thai_particles(&cleaned)
        } else {
            cleaned
        };
        if valid_translation(text, &cleaned, target) {
            return Ok(cleaned);
        }
        last_error = if cleaned.is_empty() {
            "ไม่ได้คำตอบจากโมเดล".into()
        } else {
            "โมเดลตอบไม่ตรงภาษาเป้าหมาย".into()
        };
    }
    Err(last_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunker_reports_pause_before_new_speech() {
        let mut chunker = Chunker::new();
        let loud = vec![0.1f32; FRAME];
        let silence = vec![0f32; FRAME];
        let mut first = None;
        for _ in 0..20 {
            first = chunker.push_frame(&loud).or(first);
        }
        for _ in 0..SILENCE_FRAMES_END {
            first = chunker.push_frame(&silence).or(first);
        }
        assert_eq!(first.expect("first chunk").pause_ms, 0);
        for _ in 0..40 {
            assert!(chunker.push_frame(&silence).is_none());
        }
        for _ in 0..20 {
            let _ = chunker.push_frame(&loud);
        }
        let mut second = None;
        for _ in 0..SILENCE_FRAMES_END {
            second = chunker.push_frame(&silence).or(second);
        }
        assert_eq!(
            second.expect("second chunk").pause_ms,
            (SILENCE_FRAMES_END as u64 + 40) * FRAME_MS
        );
    }

    #[test]
    fn clean_text_strips_sensevoice_tags() {
        assert_eq!(clean_text("<|zh|><|NEUTRAL|><|Speech|><|withitn|>大家好。"), "大家好。");
        assert_eq!(clean_text("  Hello   world "), "Hello world");
    }

    #[test]
    fn dedupe_overlap_strips_repeated_prefix() {
        assert_eq!(dedupe_overlap("hello world how", "how are you?"), "are you?");
        assert_eq!(dedupe_overlap("我们今天去吃饭", "吃饭了吗？"), "了吗？");
        assert_eq!(dedupe_overlap("abc", "xyz"), "xyz");
    }

    #[test]
    fn chunker_splits_on_silence_and_max_length() {
        let mut chunker = Chunker::new();
        let loud = vec![0.1f32; FRAME];
        let silence = vec![0f32; FRAME];
        let mut chunks = Vec::new();
        for _ in 0..10 {
            if let Some(c) = chunker.push_frame(&loud) {
                chunks.push(c);
            }
        }
        assert!(chunks.is_empty());
        for _ in 0..SILENCE_FRAMES_END + 2 {
            if let Some(c) = chunker.push_frame(&silence) {
                chunks.push(c);
            }
        }
        assert_eq!(chunks.len(), 1);
        assert!(!chunks[0].overlap);
        // Continuous speech longer than MAX_CHUNK_SAMPLES splits with overlap.
        let mut chunks = Vec::new();
        let frames = MAX_CHUNK_SAMPLES / FRAME + 2;
        for _ in 0..frames {
            if let Some(c) = chunker.push_frame(&loud) {
                chunks.push(c);
            }
        }
        assert_eq!(chunks.len(), 1);
        assert!(chunks[0].samples.len() >= MAX_CHUNK_SAMPLES);
        for _ in 0..frames {
            if let Some(c) = chunker.push_frame(&loud) {
                chunks.push(c);
                break;
            }
        }
        assert_eq!(chunks.len(), 2);
        assert!(chunks[1].overlap);
    }

    #[test]
    fn translation_validation_rejects_wrong_language() {
        assert!(valid_translation("大家好。", "สวัสดีทุกคน", "th"));
        assert!(valid_translation("Hello", "สวัสดี", "th"));
        assert!(valid_translation("123", "123", "th"));
        assert!(!valid_translation("大家好。", "大家好", "th"));
        assert!(!valid_translation("大家好。", "สวัสดี 大家好", "th"));
        assert!(!valid_translation("Hello", "Hello", "th"));
        assert!(!valid_translation("Hello", "  ", "th"));
        assert!(valid_translation("大家好。", "Hello everyone", "en"));
        assert!(!valid_translation("Hello", "สวัสดี", "en"));
        assert!(!valid_translation("大家好。", "Hello สวัสดี", "en"));
        assert!(!valid_translation("大家好。", "大家好", "en"));
        assert!(valid_translation("Hello", "大家好", "zh"));
        assert!(!valid_translation("大家好。", "สวัสดี", "zh"));
        assert_eq!(clean_translation("  \"สวัสดี\"  "), "สวัสดี");
    }

    #[test]
    fn strips_thai_polite_particles() {
        assert_eq!(
            strip_thai_particles("ขอบคุณทุกคนที่ซัพพอร์ตนะ"),
            "ขอบคุณทุกคนที่ซัพพอร์ต"
        );
        assert_eq!(
            strip_thai_particles("ผิวโฮสต์ดีมากค่ะ ใช้ผลิตภัณฑ์อะไรคะ"),
            "ผิวโฮสต์ดีมาก ใช้ผลิตภัณฑ์อะไร"
        );
        assert_eq!(
            strip_thai_particles("คิดว่าไงบ้างคะ ชอบก็พิมพ์ 1 นะ"),
            "คิดว่าไงบ้าง ชอบก็พิมพ์ 1"
        );
        assert_eq!(strip_thai_particles("สวัสดีครับ! ทุกคน"), "สวัสดี! ทุกคน");
        assert_eq!(strip_thai_particles("ขอบคุณนะครับ"), "ขอบคุณ");
        assert_eq!(strip_thai_particles("คะแนนดีมาก"), "คะแนนดีมาก");
        assert_eq!(strip_thai_particles("สิทธิ์ของเขา"), "สิทธิ์ของเขา");
        assert_eq!(strip_thai_particles("ครับ"), "");
    }

    #[test]
    fn local_pipeline_with_fixture() {
        let Ok(wav_path) = std::env::var("LINGORA_LOCAL_TEST_WAV") else {
            return;
        };
        crate::ensure_test_dlls();
        let bytes = std::fs::read(wav_path).expect("read fixture wav");
        let data_pos = bytes
            .windows(4)
            .position(|w| w == b"data")
            .expect("wav data chunk")
            + 8;
        let pcm = bytes[data_pos..].to_vec();
        let inner = Arc::new(Inner {
            settings: std::sync::Mutex::new(settings::Settings::default()),
            live: std::sync::Mutex::new(crate::Live {
                status: "connecting".into(),
                message: String::new(),
                lines: Vec::new(),
                overlay_on: false,
                started_at: Some(settings::now_ms()),
                session_id: 1,
                agent: Vec::new(),
            }),
            running: std::sync::Mutex::new(None),
            local_dl: std::sync::Mutex::new(DownloadState::default()),
            session_seq: std::sync::atomic::AtomicU64::new(1),
            session_file: std::env::var_os("LINGORA_LOCAL_TEST_SESSION").map(PathBuf::from),
        });
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (tx, rx) = rt.block_on(async { mpsc::channel::<Vec<u8>>(200) });
        let stop = Arc::new(AtomicBool::new(false));
        let cfg = LocalConfig {
            base_url: "http://127.0.0.1:1235/v1".into(),
            model: "google/gemma-4-e4b".into(),
            diarize: true,
            language: "auto".into(),
            target_language: "th".into(),
        };
        start(inner.clone(), rx, stop.clone(), cfg, 1).expect("start local pipeline");
        let feeder = std::thread::spawn(move || {
            for chunk in pcm.chunks(1024) {
                let _ = tx.blocking_send(chunk.to_vec());
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        feeder.join().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(40);
        loop {
            {
                let live = inner.live.lock().unwrap();
                let translated = live.lines.iter().filter(|l| !l.translation.is_empty()).count();
                if translated >= 1 {
                    println!(
                        "local lines: {:?}",
                        live.lines
                            .iter()
                            .map(|l| (&l.speaker, &l.original, &l.translation))
                            .collect::<Vec<_>>()
                    );
                    assert!(live.lines.iter().all(|l| !l.speaker.is_empty() && l.speaker.chars().all(|c| c.is_ascii_digit())));
                    assert!(live.lines.iter().any(|l| !l.original.trim().is_empty()));
                    if let Ok(expect) = std::env::var("LINGORA_LOCAL_TEST_EXPECT") {
                        assert!(live.lines.iter().any(|l| l.original.contains(&expect)));
                    }
                    if let Ok(path) = std::env::var("LINGORA_LOCAL_TEST_SESSION") {
                        let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).expect("session file written")).expect("session json");
                        assert_eq!(saved["session_id"], 1);
                        assert!(saved["lines"].as_array().map(|a| !a.is_empty()).unwrap_or(false));
                    }
                    break;
                }
                if live.status == "error" {
                    panic!("local pipeline error: {}", live.message);
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "timeout waiting for local translation (LM Studio running?)"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
        stop.store(true, Ordering::SeqCst);
    }

    #[test]
    fn speaker_book_clusters_identical_embeddings() {
        let mut book = SpeakerBook::new();
        let a = book.assign(Some(vec![1.0, 0.0, 0.0]));
        let b = book.assign(Some(vec![0.9, 0.1, 0.0]));
        let c = book.assign(Some(vec![0.0, 1.0, 0.0]));
        assert_eq!(a, "1");
        assert_eq!(b, "1");
        assert_eq!(c, "2");
    }

    #[test]
    fn speaker_book_keeps_same_speaker_on_noisy_chunks() {
        let mut book = SpeakerBook::new();
        assert_eq!(book.assign(Some(vec![1.0, 0.0, 0.0])), "1");
        // Previously below the 0.55 threshold and created a new speaker.
        assert_eq!(book.assign(Some(vec![0.48, 0.877, 0.0])), "1");

        let mut book = SpeakerBook::new();
        assert_eq!(book.assign(Some(vec![1.0, 0.0, 0.0])), "1");
        // Low-confidence chunk sticks to the previous speaker.
        assert_eq!(book.assign(Some(vec![0.38, 0.925, 0.0])), "1");
        // A clearly different voice still gets a new speaker.
        assert_eq!(book.assign(Some(vec![0.0, 1.0, 0.0])), "2");
    }
}
