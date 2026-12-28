use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::connect_async;

const URL: &str = "wss://stt-rt.soniox.com/transcribe-websocket";

#[derive(Clone)]
pub struct StreamConfig {
    pub api_key: String,
    pub target_language: String,
    pub language_hints: Vec<String>,
}

pub enum StreamEvent {
    Live,
    Reconnecting(String),
    Stopped,
    Text(Vec<Line>),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Line {
    pub speaker: String,
    pub ts: u64,
    pub original: String,
    pub translation: String,
    #[serde(default)]
    pub pause_ms: u64,
}

#[derive(Default)]
pub struct Tokens {
    lines: Vec<Line>,
    last_speaker: String,
    nonfinal_original: String,
    nonfinal_original_speaker: String,
    nonfinal_translation: String,
    nonfinal_translation_speaker: String,
    /// Set by `<end>`/`<fin>` or when the current card gets too long: next original token starts a new card.
    force_new_line: bool,
    /// Card that incoming translation tokens belong to.
    translation_target: Option<usize>,
}

const MAX_LINE_ORIGINAL_CHARS: usize = 80;
const MAX_LINE_TRANSLATION_CHARS: usize = 220;

fn token_speaker(token: &Value) -> Option<String> {
    match token.get("speaker") {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    }
}

impl Tokens {
    pub fn feed(&mut self, tokens: &[Value]) {
        let mut nonfinal_original = String::new();
        let mut nonfinal_original_speaker = String::new();
        let mut nonfinal_translation = String::new();
        let mut nonfinal_translation_speaker = String::new();

        for token in tokens {
            let text = token.get("text").and_then(Value::as_str).unwrap_or("");
            // Soniox control markers: <end> = endpoint detected, <fin> = manual finalize done.
            // Use them as card boundaries so long monologues split into readable cards.
            if matches!(text, "<end>" | "<fin>") {
                self.force_new_line = true;
                continue;
            }
            let is_final = token.get("is_final").and_then(Value::as_bool).unwrap_or(false);
            let is_translation =
                token.get("translation_status").and_then(Value::as_str) == Some("translation");

            if is_translation {
                let speaker = token_speaker(token)
                    .or_else(|| (!self.last_speaker.is_empty()).then(|| self.last_speaker.clone()))
                    .unwrap_or_else(|| "1".into());
                if is_final {
                    self.append_translation(&speaker, text);
                } else {
                    nonfinal_translation_speaker = speaker;
                    nonfinal_translation.push_str(text);
                }
            } else {
                let speaker = token_speaker(token)
                    .or_else(|| (!self.last_speaker.is_empty()).then(|| self.last_speaker.clone()))
                    .unwrap_or_else(|| "1".into());
                if is_final {
                    self.last_speaker = speaker.clone();
                    let start_new = self.force_new_line
                        || self.lines.last().map(|line| line.speaker != speaker).unwrap_or(true);
                    if start_new {
                        self.lines.push(Line {
                            speaker,
                            ts: crate::settings::now_ms(),
                            original: text.to_string(),
                            translation: String::new(),
                            pause_ms: 0,
                        });
                        self.force_new_line = false;
                    } else if let Some(line) = self.lines.last_mut() {
                        line.original.push_str(text);
                    }
                    let index = self.lines.len() - 1;
                    self.translation_target = Some(index);
                    if let Some(line) = self.lines.last() {
                        if line.original.chars().count() >= MAX_LINE_ORIGINAL_CHARS
                            || line.translation.chars().count() >= MAX_LINE_TRANSLATION_CHARS
                        {
                            self.force_new_line = true;
                        }
                    }
                } else {
                    nonfinal_original_speaker = speaker;
                    nonfinal_original.push_str(text);
                }
            }
        }

        self.nonfinal_original = nonfinal_original;
        self.nonfinal_original_speaker = nonfinal_original_speaker;
        self.nonfinal_translation = nonfinal_translation;
        self.nonfinal_translation_speaker = nonfinal_translation_speaker;
    }

    fn append_translation(&mut self, speaker: &str, text: &str) {
        if text.is_empty() {
            return;
        }
        let target = self
            .translation_target
            .filter(|index| *index < self.lines.len())
            .or_else(|| self.lines.iter().rposition(|line| line.speaker == speaker))
            .or_else(|| (!self.lines.is_empty()).then(|| self.lines.len() - 1));
        if let Some(index) = target {
            self.lines[index].translation.push_str(text);
            if self.lines[index].translation.chars().count() >= MAX_LINE_TRANSLATION_CHARS {
                self.force_new_line = true;
            }
        } else {
            self.lines.push(Line {
                speaker: speaker.to_string(),
                ts: crate::settings::now_ms(),
                original: String::new(),
                translation: text.to_string(),
                pause_ms: 0,
            });
            self.translation_target = Some(self.lines.len() - 1);
        }
    }

    pub fn snapshot(&self) -> Vec<Line> {
        let mut lines = self.lines.clone();
        if !self.nonfinal_original.is_empty() {
            let speaker = self.nonfinal_original_speaker.clone();
            let start_new = self.force_new_line
                || lines.last().map(|line| line.speaker != speaker).unwrap_or(true);
            if start_new {
                lines.push(Line {
                    speaker,
                    ts: crate::settings::now_ms(),
                    original: self.nonfinal_original.clone(),
                    translation: String::new(),
                    pause_ms: 0,
                });
            } else if let Some(line) = lines.last_mut() {
                line.original.push_str(&self.nonfinal_original);
            }
        }
        if !self.nonfinal_translation.is_empty() {
            let speaker = self.nonfinal_translation_speaker.clone();
            if let Some(line) = self
                .translation_target
                .and_then(|index| lines.get_mut(index))
            {
                line.translation.push_str(&self.nonfinal_translation);
            } else if let Some(line) = lines.iter_mut().rev().find(|l| l.speaker == speaker) {
                line.translation.push_str(&self.nonfinal_translation);
            } else if let Some(last) = lines.last_mut() {
                last.translation.push_str(&self.nonfinal_translation);
            } else {
                lines.push(Line {
                    speaker,
                    ts: crate::settings::now_ms(),
                    original: String::new(),
                    translation: self.nonfinal_translation.clone(),
                    pause_ms: 0,
                });
            }
        }
        lines
    }
}

pub async fn run_stream(
    cfg: StreamConfig,
    mut frames: mpsc::Receiver<Vec<u8>>,
    mut stop: watch::Receiver<bool>,
    on: impl Fn(StreamEvent) + Send + Sync + 'static,
) {
    let mut tokens = Tokens::default();
    let mut backoff = 1u64;
    while !*stop.borrow() {
        match connect_and_run(&cfg, &mut frames, &mut stop, &mut tokens, &on).await {
            Ok(()) => backoff = 1,
            Err(err) => {
                if *stop.borrow() {
                    break;
                }
                on(StreamEvent::Reconnecting(err));
            }
        }
        if *stop.borrow() || frames.is_closed() {
            break;
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(backoff)) => {}
            _ = stop.changed() => {}
        }
        backoff = (backoff * 2).min(5);
    }
    on(StreamEvent::Stopped);
}

async fn connect_and_run(
    cfg: &StreamConfig,
    frames: &mut mpsc::Receiver<Vec<u8>>,
    stop: &mut watch::Receiver<bool>,
    tokens: &mut Tokens,
    on: &(impl Fn(StreamEvent) + Send + Sync),
) -> Result<(), String> {
    let mut request = URL.into_client_request().map_err(|e| e.to_string())?;
    let auth = HeaderValue::from_str(&format!("Bearer {}", cfg.api_key))
        .map_err(|_| "คีย์ Soniox มีอักขระไม่ถูกต้อง — ตรวจสอบที่ ตั้งค่า → Soniox".to_string())?;
    request.headers_mut().insert("Authorization", auth);

    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(10), connect_async(request))
        .await
        .map_err(|_| "บริการแปลไม่ตอบสนอง — ตรวจสอบอินเทอร์เน็ตแล้วลองใหม่".to_string())?
        .map_err(|_| "เชื่อมต่อบริการแปลไม่สำเร็จ — ตรวจสอบอินเทอร์เน็ตแล้วลองใหม่".to_string())?;

    let start = start_message(cfg);
    ws.send(Message::Text(start.to_string().into()))
        .await
        .map_err(|e| e.to_string())?;
    on(StreamEvent::Live);

    let mut ping = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(5),
        Duration::from_secs(5),
    );
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut ping_id = 0u64;
    let mut graceful = false;

    loop {
        tokio::select! {
            changed = stop.changed() => {
                if changed.is_err() || *stop.borrow() {
                    graceful = true;
                    break;
                }
            }
            frame = frames.recv() => {
                match frame {
                    Some(pcm) => ws.send(Message::Binary(pcm.into())).await.map_err(|e| e.to_string())?,
                    None => { graceful = true; break; }
                }
            }
            _ = ping.tick() => {
                ping_id += 1;
                let ping_msg = json!({ "type": "ping", "id": ping_id }).to_string();
                ws.send(Message::Text(ping_msg.into())).await.map_err(|e| e.to_string())?;
            }
            msg = ws.next() => {
                match msg {
                    Some(Ok(Message::Text(text))) => {
                        if handle_message(text.as_str(), tokens, on)? {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        return Err("การเชื่อมต่อบริการแปลถูกปิด — ลองเริ่มใหม่อีกครั้ง".into());
                    }
                    Some(Err(_)) => {
                        return Err("การเชื่อมต่อบริการแปลขาดหาย — ลองเริ่มใหม่อีกครั้ง".into());
                    }
                    Some(Ok(_)) => {}
                }
            }
        }
    }

    if graceful {
        let _ = ws.send(Message::Text(String::new().into())).await;
        let deadline = tokio::time::sleep(Duration::from_millis(1500));
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                _ = &mut deadline => break,
                msg = ws.next() => match msg {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(finished) = handle_message(text.as_str(), tokens, on) {
                            if finished {
                                break;
                            }
                        }
                    }
                    Some(Ok(_)) => {}
                    _ => break,
                }
            }
        }
        let _ = ws.close(None).await;
    }
    Ok(())
}

fn start_message(cfg: &StreamConfig) -> Value {
    let mut start = json!({
        "model": "stt-rt-v6",
        "audio_format": "pcm_s16le",
        "sample_rate": 16000,
        "num_channels": 1,
        "enable_language_identification": true,
        "enable_speaker_diarization": true,
        "enable_endpoint_detection": true,
        "endpoint_latency_adjustment_level": 2,
        "endpoint_sensitivity": 0.3,
        "max_endpoint_delay_ms": 1200,
        "translation": { "type": "one_way", "target_language": cfg.target_language }
    });
    if !cfg.language_hints.is_empty() {
        start["language_hints"] = json!(cfg.language_hints);
    }
    start
}

/// Returns Ok(true) when the server sent its finished response.
fn handle_message(
    text: &str,
    tokens: &mut Tokens,
    on: &(impl Fn(StreamEvent) + Send + Sync),
) -> Result<bool, String> {
    let value: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if let Some(code) = value.get("error_code").and_then(Value::as_i64) {
        return Err(friendly_error(code, &value));
    }
    if value.get("finished").and_then(Value::as_bool) == Some(true) {
        return Ok(true);
    }
    if let Some(items) = value.get("tokens").and_then(Value::as_array) {
        tokens.feed(items);
        on(StreamEvent::Text(tokens.snapshot()));
    }
    Ok(false)
}

fn friendly_error(code: i64, _value: &Value) -> String {
    match code {
        401 => "คีย์ Soniox ไม่ถูกต้องหรือหมดอายุ — ตรวจสอบที่ ตั้งค่า → Soniox".into(),
        402 => "เครดิต Soniox หมดหรือเกินงบที่ตั้งไว้".into(),
        403 => "คีย์ Soniox ไม่มีสิทธิ์ใช้งาน — ตรวจสอบสิทธิ์ที่ ตั้งค่า → Soniox".into(),
        408 => "บริการแปลไม่ตอบสนอง — ลองเริ่มใหม่อีกครั้ง".into(),
        429 => "ใช้งานถี่เกินไป — รอสักครู่แล้วลองใหม่".into(),
        _ => "บริการแปลขัดข้อง — ลองใหม่อีกครั้ง".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(lines: &[Line]) -> Vec<(String, String, String)> {
        lines
            .iter()
            .map(|l| (l.speaker.clone(), l.original.clone(), l.translation.clone()))
            .collect()
    }

    #[test]
    fn auto_omits_language_hints_and_explicit_keeps_them() {
        let mut cfg = StreamConfig {
            api_key: "k".into(),
            target_language: "en".into(),
            language_hints: vec![],
        };
        assert!(start_message(&cfg).get("language_hints").is_none());
        cfg.language_hints = vec!["ja".into()];
        assert_eq!(start_message(&cfg)["language_hints"], json!(["ja"]));
    }

    #[test]
    fn groups_tokens_by_speaker_with_nonfinal_reset() {
        let mut t = Tokens::default();
        t.feed(&[
            json!({"text": "Hello", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": "สวัสดี", "is_final": true, "translation_status": "translation", "speaker": "1"}),
            json!({"text": "I", "is_final": true, "translation_status": "original", "speaker": "2"}),
            json!({"text": " am", "is_final": false, "translation_status": "original", "speaker": "2"}),
            json!({"text": "ฉัน", "is_final": true, "translation_status": "translation", "speaker": "2"}),
            json!({"text": "สบาย", "is_final": false, "translation_status": "translation"}),
        ]);
        assert_eq!(
            summary(&t.snapshot()),
            vec![
                ("1".into(), "Hello".into(), "สวัสดี".into()),
                ("2".into(), "I am".into(), "ฉันสบาย".into()),
            ]
        );

        // Non-final text is reset on the next response; only final tokens accumulate.
        t.feed(&[
            json!({"text": " am", "is_final": true, "translation_status": "original", "speaker": "2"}),
            json!({"text": " fine.", "is_final": true, "translation_status": "original", "speaker": "2"}),
            json!({"text": "สบายดี", "is_final": true, "translation_status": "translation"}),
        ]);
        assert_eq!(
            summary(&t.snapshot()),
            vec![
                ("1".into(), "Hello".into(), "สวัสดี".into()),
                ("2".into(), "I am fine.".into(), "ฉันสบายดี".into()),
            ]
        );
    }

    #[test]
    fn ignores_end_and_fin_markers() {
        let mut t = Tokens::default();
        t.feed(&[
            json!({"text": "Bye bye.", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": " บายบาย", "is_final": true, "translation_status": "translation", "speaker": "1"}),
            json!({"text": "<end>", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": "<fin>", "is_final": true, "translation_status": "original", "speaker": "1"}),
        ]);
        let lines = t.snapshot();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].original, "Bye bye.");
        assert_eq!(lines[0].translation, " บายบาย");
    }

    #[test]
    fn end_marker_starts_new_card_for_same_speaker() {
        let mut t = Tokens::default();
        t.feed(&[
            json!({"text": "Bye bye.", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": " บายบาย", "is_final": true, "translation_status": "translation", "speaker": "1"}),
            json!({"text": "<end>", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": "How are you?", "is_final": true, "translation_status": "original", "speaker": "1"}),
            json!({"text": "สบายดีไหม", "is_final": true, "translation_status": "translation", "speaker": "1"}),
        ]);
        assert_eq!(
            summary(&t.snapshot()),
            vec![
                ("1".into(), "Bye bye.".into(), " บายบาย".into()),
                ("1".into(), "How are you?".into(), "สบายดีไหม".into()),
            ]
        );
    }

    #[test]
    fn long_monologue_splits_into_cards() {
        let mut t = Tokens::default();
        let first = "ก".repeat(60);
        let second = "ข".repeat(60);
        t.feed(&[json!({"text": first, "is_final": true, "translation_status": "original", "speaker": "1"})]);
        t.feed(&[json!({"text": second, "is_final": true, "translation_status": "original", "speaker": "1"})]);
        assert_eq!(t.snapshot().len(), 1, "second chunk still fits under the card size limit");
        t.feed(&[json!({"text": "จบ", "is_final": true, "translation_status": "original", "speaker": "1"})]);
        let lines = t.snapshot();
        assert_eq!(lines.len(), 2, "next chunk starts a new card once the previous card is full");
        assert_eq!(lines[1].original, "จบ");
    }
}
