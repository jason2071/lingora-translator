#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod settings;
mod soniox;
mod vad;

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

struct Live {
    status: String,
    message: String,
    lines: Vec<soniox::Line>,
    overlay_on: bool,
    started_at: Option<u64>,
}

struct Running {
    stop_flag: Arc<AtomicBool>,
    stop_tx: tokio::sync::watch::Sender<bool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

struct Inner {
    settings: Mutex<settings::Settings>,
    live: Mutex<Live>,
    running: Mutex<Option<Running>>,
}

#[derive(Clone)]
struct Api {
    inner: Arc<Inner>,
}

impl Api {
    fn new() -> Self {
        Self {
            inner: Arc::new(Inner {
                settings: Mutex::new(settings::load_settings()),
                live: Mutex::new(Live {
                    status: "idle".into(),
                    message: String::new(),
                    lines: Vec::new(),
                    overlay_on: false,
                    started_at: None,
                }),
                running: Mutex::new(None),
            }),
        }
    }
}

#[derive(Serialize)]
struct StateView {
    status: String,
    message: String,
    lines: Vec<soniox::Line>,
    overlay_on: bool,
    session_started_at: Option<u64>,
    font_size: u32,
    overlay_opacity: f32,
}

#[derive(Serialize)]
struct SettingsView {
    font_size: u32,
    overlay_opacity: f32,
    openrouter_model: String,
    target_language: String,
    language_hints: Vec<String>,
    audio_source: String,
    version: String,
    has_soniox_key: bool,
    has_openrouter_key: bool,
    default_openrouter_model: String,
}

#[derive(Deserialize)]
struct SettingsPatch {
    font_size: Option<u32>,
    overlay_opacity: Option<f32>,
    openrouter_model: Option<String>,
    target_language: Option<String>,
    audio_source: Option<String>,
}

fn has_env(name: &str) -> bool {
    std::env::var(name).map(|v| !v.trim().is_empty()).unwrap_or(false)
}

fn settings_view(inner: &Inner) -> SettingsView {
    let s = inner.settings.lock().unwrap();
    SettingsView {
        font_size: s.font_size,
        overlay_opacity: s.overlay_opacity,
        openrouter_model: s.openrouter_model.clone(),
        target_language: s.target_language.clone(),
        language_hints: s.language_hints.clone(),
        audio_source: s.audio_source.clone(),
        version: env!("CARGO_PKG_VERSION").to_string(),
        has_soniox_key: has_env("SONIOX_API_KEY"),
        has_openrouter_key: has_env("OPENROUTER_API_KEY"),
        default_openrouter_model: settings::Settings::default().openrouter_model,
    }
}

#[tauri::command]
fn get_state(api: State<Api>) -> StateView {
    let live = api.inner.live.lock().unwrap();
    let s = api.inner.settings.lock().unwrap();
    let skip = live.lines.len().saturating_sub(400);
    let lines = live.lines.iter().skip(skip).cloned().collect();
    StateView {
        status: live.status.clone(),
        message: live.message.clone(),
        lines,
        overlay_on: live.overlay_on,
        session_started_at: live.started_at,
        font_size: s.font_size,
        overlay_opacity: s.overlay_opacity,
    }
}

#[tauri::command]
fn set_overlay(api: State<Api>, on: bool) {
    api.inner.live.lock().unwrap().overlay_on = on;
}

#[tauri::command]
fn get_settings(api: State<Api>) -> SettingsView {
    settings_view(&api.inner)
}

#[tauri::command]
fn save_settings(api: State<Api>, patch: SettingsPatch) -> SettingsView {
    let mut s = api.inner.settings.lock().unwrap();
    if let Some(v) = patch.font_size {
        s.font_size = v.clamp(18, 48);
    }
    if let Some(v) = patch.overlay_opacity {
        s.overlay_opacity = v.clamp(0.5, 0.98);
    }
    if let Some(v) = patch.openrouter_model {
        let v = v.trim();
        if !v.is_empty() {
            s.openrouter_model = v.to_string();
        }
    }
    if let Some(v) = patch.target_language {
        if v == "th" {
            s.target_language = v;
        }
    }
    if let Some(v) = patch.audio_source {
        if matches!(v.as_str(), "system" | "mic" | "both") {
            s.audio_source = v;
        }
    }
    settings::save_settings(&s);
    drop(s);
    settings_view(&api.inner)
}

#[tauri::command]
async fn start_stream(api: State<'_, Api>) -> Result<(), String> {
    let inner = api.inner.clone();
    if inner.running.lock().unwrap().is_some() {
        return Ok(());
    }
    let api_key = std::env::var("SONIOX_API_KEY")
        .unwrap_or_default()
        .trim()
        .to_string();
    if api_key.is_empty() {
        return Err("ยังไม่ได้ใส่คีย์ Soniox — ไปที่ ตั้งค่า → Soniox เพื่อกรอกคีย์".into());
    }
    let (hints, target, source_mode) = {
        let s = inner.settings.lock().unwrap();
        let mode = match s.audio_source.as_str() {
            "mic" => "mic",
            "both" => "both",
            _ => "system",
        };
        (s.language_hints.clone(), s.target_language.clone(), mode)
    };
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        match source_mode {
            "mic" => {
                audio::default_device(audio::Endpoint::Mic)?;
            }
            "both" => {
                audio::default_device(audio::Endpoint::System)?;
                audio::default_device(audio::Endpoint::Mic)?;
            }
            _ => {
                audio::default_device(audio::Endpoint::System)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    {
        let mut live = inner.live.lock().unwrap();
        live.status = "connecting".into();
        live.message.clear();
        live.lines.clear();
        live.started_at = Some(settings::now_ms());
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
    let (raw_tx, raw_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(200);
    let (gated_tx, frame_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(200);

    let make_on_error = |flag: Arc<AtomicBool>, inner_arc: Arc<Inner>| {
        move |message: String| {
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let mut live = inner_arc.live.lock().unwrap();
            live.status = "error".into();
            live.message = message;
        }
    };

    let mut threads = Vec::new();
    match source_mode {
        "both" => {
            let system_buf = Arc::new(Mutex::new(std::collections::VecDeque::<i16>::new()));
            let mic_buf = Arc::new(Mutex::new(std::collections::VecDeque::<i16>::new()));
            threads.push(audio::spawn_capture(
                audio::Endpoint::System,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                audio::pcm_sink(system_buf.clone()),
            ));
            threads.push(audio::spawn_capture(
                audio::Endpoint::Mic,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                audio::pcm_sink(mic_buf.clone()),
            ));
            threads.push(audio::spawn_mixer(
                system_buf,
                mic_buf,
                stop_flag.clone(),
                raw_tx,
            ));
        }
        "mic" => {
            let tx = raw_tx;
            threads.push(audio::spawn_capture(
                audio::Endpoint::Mic,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                move |pcm| {
                    let _ = tx.try_send(pcm);
                },
            ));
        }
        _ => {
            let tx = raw_tx;
            threads.push(audio::spawn_capture(
                audio::Endpoint::System,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                move |pcm| {
                    let _ = tx.try_send(pcm);
                },
            ));
        }
    }
    threads.push(vad::spawn_gate(raw_rx, gated_tx, stop_flag.clone()));

    let callback_flag = stop_flag.clone();
    let callback_inner = inner.clone();
    let config = soniox::StreamConfig {
        api_key,
        target_language: target,
        language_hints: hints,
    };
    tauri::async_runtime::spawn(soniox::run_stream(
        config,
        frame_rx,
        stop_rx,
        move |event| {
            if callback_flag.load(Ordering::Relaxed) {
                return;
            }
            match event {
                soniox::StreamEvent::Live => {
                    let mut live = callback_inner.live.lock().unwrap();
                    if live.status != "error" {
                        live.status = "live".into();
                        live.message.clear();
                    }
                }
                soniox::StreamEvent::Reconnecting(message) => {
                    let mut live = callback_inner.live.lock().unwrap();
                    if live.status != "error" {
                        live.status = "reconnecting".into();
                        live.message = message;
                    }
                }
                soniox::StreamEvent::Stopped => {
                    let mut live = callback_inner.live.lock().unwrap();
                    if matches!(live.status.as_str(), "live" | "reconnecting" | "connecting") {
                        live.status = "idle".into();
                        live.message.clear();
                    }
                }
                soniox::StreamEvent::Text(lines) => {
                    callback_inner.live.lock().unwrap().lines = lines;
                }
            }
        },
    ));

    *inner.running.lock().unwrap() = Some(Running {
        stop_flag,
        stop_tx,
        threads,
    });
    Ok(())
}

fn stop_inner(inner: &Inner) {
    let running = inner.running.lock().unwrap().take();
    if let Some(running) = running {
        running.stop_flag.store(true, Ordering::SeqCst);
        let _ = running.stop_tx.send(true);
        for thread in running.threads {
            let _ = thread.join();
        }
    }
    let mut live = inner.live.lock().unwrap();
    live.status = "idle".into();
    live.message.clear();
    // Keep the final transcript + started_at (session id) on screen after stopping;
    // they are replaced when the next session starts.
}

#[tauri::command]
fn stop_stream(api: State<Api>) {
    stop_inner(&api.inner);
}

#[derive(Serialize)]
struct KeysView {
    soniox_set: bool,
    soniox_hint: String,
    openrouter_set: bool,
    openrouter_hint: String,
}

fn keys_view() -> KeysView {
    let (app_soniox, app_openrouter) = settings::load_app_keys();
    let describe = |name: &str, app_value: Option<String>| -> (bool, String) {
        match std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty()) {
            Some(key) => {
                let source = if app_value.is_some() { "บันทึกในแอป" } else { ".env" };
                (true, format!("{} · {}", settings::mask_key(&key), source))
            }
            None => (false, String::new()),
        }
    };
    let (soniox_set, soniox_hint) = describe("SONIOX_API_KEY", app_soniox);
    let (openrouter_set, openrouter_hint) = describe("OPENROUTER_API_KEY", app_openrouter);
    KeysView {
        soniox_set,
        soniox_hint,
        openrouter_set,
        openrouter_hint,
    }
}

#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    current_version: String,
    notes: Option<String>,
}

#[tauri::command]
async fn check_update(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let update = updater.check().await.map_err(|e| e.to_string())?;
    Ok(update.map(|update| UpdateInfo {
        version: update.version.clone(),
        current_version: update.current_version.clone(),
        notes: update.body.clone(),
    }))
}

#[tauri::command]
async fn install_update(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| e.to_string())?;
    let update = updater
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "ไม่มีอัปเดตใหม่".to_string())?;
    update
        .download_and_install(|_chunk, _total| {}, || {})
        .await
        .map_err(|e| e.to_string())?;
    app.restart();
}

#[tauri::command]
fn window_minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn window_toggle_maximize(window: tauri::WebviewWindow) {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    } else {
        let _ = window.maximize();
    }
}

#[tauri::command]
fn window_close(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn get_keys() -> KeysView {
    keys_view()
}

#[tauri::command]
fn save_keys(soniox: Option<String>, openrouter: Option<String>) -> Result<KeysView, String> {
    settings::save_app_keys(soniox.as_deref(), openrouter.as_deref())?;
    Ok(keys_view())
}

#[derive(Deserialize)]
struct ChatTurn {
    role: String,
    content: String,
}

const MAX_TRANSCRIPT_CHARS: usize = 40_000;

fn format_transcript(lines: &[soniox::Line]) -> String {
    let first_ts = lines.iter().map(|l| l.ts).filter(|t| *t > 0).min().unwrap_or(0);
    let mut out = String::new();
    for line in lines {
        let original = line.original.trim();
        let translation = line.translation.trim();
        if original.is_empty() && translation.is_empty() {
            continue;
        }
        let secs = line.ts.saturating_sub(first_ts) / 1000;
        let speaker = if line.speaker.is_empty() { "?" } else { line.speaker.as_str() };
        out.push_str(&format!("[{:02}:{:02}] Speaker {}: ", secs / 60, secs % 60, speaker));
        if !original.is_empty() {
            out.push_str(original);
        }
        if !translation.is_empty() && translation != original {
            if !original.is_empty() {
                out.push_str(" → ");
            }
            out.push_str(translation);
        }
        out.push('\n');
    }
    let count = out.chars().count();
    if count > MAX_TRANSCRIPT_CHARS {
        out = out.chars().skip(count - MAX_TRANSCRIPT_CHARS).collect();
    }
    out.trim().to_string()
}

fn session_transcript(api: &Api) -> Result<String, String> {
    let lines = api.inner.live.lock().unwrap().lines.clone();
    let text = format_transcript(&lines);
    if text.is_empty() {
        return Err("ยังไม่มีข้อความที่แปล — เริ่มแปลก่อนแล้วค่อยถาม".into());
    }
    Ok(text)
}

async fn openrouter_chat(
    model: String,
    messages: serde_json::Value,
    max_tokens: u32,
) -> Result<String, String> {
    let key = std::env::var("OPENROUTER_API_KEY")
        .unwrap_or_default()
        .trim()
        .to_string();
    if key.is_empty() {
        return Err("ยังไม่ได้ใส่คีย์ OpenRouter — ไปที่ ตั้งค่า → OpenRouter เพื่อกรอกคีย์".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .post("https://openrouter.ai/api/v1/chat/completions")
        .bearer_auth(key)
        .header("HTTP-Referer", "https://github.com/jason2071/lingora-translator")
        .header("X-Title", "Lingora")
        .json(&serde_json::json!({
            "model": model,
            "messages": messages,
            "temperature": 0.3,
            "max_tokens": max_tokens
        }))
        .send()
        .await
        .map_err(|e| format!("เชื่อมต่อ OpenRouter ไม่สำเร็จ: {e}"))?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        let detail = body
            .pointer("/error/message")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown error");
        return Err(format!("OpenRouter ({}): {}", status.as_u16(), detail));
    }
    let content = body
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        return Err("OpenRouter ไม่ได้ส่งคำตอบกลับมา".into());
    }
    Ok(content)
}

#[tauri::command]
async fn summarize_session(api: State<'_, Api>) -> Result<String, String> {
    let model = api.inner.settings.lock().unwrap().openrouter_model.clone();
    let transcript = session_transcript(&api)?;
    let messages = serde_json::json!([
        {
            "role": "system",
            "content": format!(
                "คุณเป็นผู้ช่วยที่กำลังดูไลฟ์อยู่กับผู้ใช้ สรุปจากบทถ่ายทอด/คำแปลภาษาไทยด้านล่างเท่านั้น\nสไตล์: เป็นกันเอง กระชับ เหมือนผู้ช่วยเล่าให้เพื่อนฟัง ไม่เป็นทางการ\nรูปแบบ: หัวข้อย่อยสั้น ๆ 3-6 ข้อ แต่ละข้อ 1 บรรทัด เก็บเฉพาะประเด็นสำคัญ (ชื่อ/ตัวเลขสำคัญใส่ไว้)\nห้ามเกริ่นนำหรือลงท้ายฟุ่มเฟือย ห้ามแต่งข้อมูลที่ไม่มีในบท ถ้าข้อมูลน้อยให้สรุปสั้นตามจริง\n\nบทถ่ายทอด:\n{transcript}"
            )
        },
        { "role": "user", "content": "สรุปย้อนหลังให้หน่อย" }
    ]);
    openrouter_chat(model, messages, 450).await
}

#[tauri::command]
async fn ask_session(
    api: State<'_, Api>,
    question: String,
    history: Option<Vec<ChatTurn>>,
) -> Result<String, String> {
    let question = question.trim().to_string();
    if question.is_empty() {
        return Err("พิมพ์คำถามก่อน".into());
    }
    let model = api.inner.settings.lock().unwrap().openrouter_model.clone();
    let transcript = session_transcript(&api)?;
    let system = format!(
        "คุณเป็นผู้ช่วยที่กำลังดูไลฟ์อยู่กับผู้ใช้ ตอบคำถามโดยใช้ข้อมูลจากบทถ่ายทอด/คำแปลด้านล่างเท่านั้น\nสไตล์: เป็นกันเอง กระชับ ตรงคำถาม เหมือนคุยกับเพื่อน ไม่ทางการ\nถ้าไม่มีข้อมูลในบท ให้ตอบสั้น ๆ ว่า \"ในบทที่แปลไว้ไม่มีพูดถึงเรื่องนี้\" ห้ามแต่งข้อมูลเอง\nอ้างอิง Speaker หรือเวลาเฉพาะเมื่อจำเป็น\n\nบทถ่ายทอด:\n{transcript}"
    );
    let mut messages = vec![serde_json::json!({ "role": "system", "content": system })];
    if let Some(turns) = history {
        let start = turns.len().saturating_sub(8);
        for turn in &turns[start..] {
            if matches!(turn.role.as_str(), "user" | "assistant") && !turn.content.trim().is_empty() {
                messages.push(serde_json::json!({ "role": turn.role, "content": turn.content }));
            }
        }
    }
    messages.push(serde_json::json!({ "role": "user", "content": question }));
    openrouter_chat(model, serde_json::Value::Array(messages), 450).await
}

#[tauri::command]
async fn fetch_openrouter_models() -> Result<Vec<String>, String> {
    let key = std::env::var("OPENROUTER_API_KEY")
        .unwrap_or_default()
        .trim()
        .to_string();
    if key.is_empty() {
        return Err("ยังไม่ได้ใส่คีย์ OpenRouter — ไปที่ ตั้งค่า → OpenRouter เพื่อกรอกคีย์".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get("https://openrouter.ai/api/v1/models")
        .bearer_auth(key)
        .send()
        .await
        .map_err(|e| format!("เชื่อมต่อ OpenRouter ไม่สำเร็จ: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("OpenRouter ตอบกลับ {}", response.status().as_u16()));
    }
    let body: serde_json::Value = response.json().await.map_err(|e| e.to_string())?;
    let mut models: Vec<String> = body
        .get("data")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|m| m.get("id").and_then(|id| id.as_str()).map(String::from))
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    if models.is_empty() {
        return Err("OpenRouter ไม่ส่งรายการโมเดลกลับมา".into());
    }
    Ok(models)
}

fn main() {
    settings::load_env();
    settings::load_keys_into_env();
    let api = Api::new();
    tauri::Builder::default()
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // Second launch: bring the existing main window to the front instead of opening another one.
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }))
        .manage(api)
        .invoke_handler(tauri::generate_handler![
            get_state,
            get_settings,
            save_settings,
            start_stream,
            stop_stream,
            set_overlay,
            fetch_openrouter_models,
            get_keys,
            save_keys,
            window_minimize,
            window_toggle_maximize,
            window_close,
            check_update,
            install_update,
            summarize_session,
            ask_session
        ])
        .setup(|app| {
            let overlay = WebviewWindowBuilder::new(
                app,
                "overlay",
                WebviewUrl::App("overlay.html".into()),
            )
            .title("Lingora Overlay")
            .inner_size(1100.0, 190.0)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .shadow(false)
            .resizable(false)
            .build()?;

            if let Ok(Some(monitor)) = overlay.primary_monitor() {
                let scale = monitor.scale_factor();
                let screen_w = monitor.size().width as f64 / scale;
                let screen_h = monitor.size().height as f64 / scale;
                let width = (screen_w - 64.0).min(1200.0);
                let height = 190.0;
                let _ = overlay.set_size(tauri::LogicalSize::new(width, height));
                let _ = overlay.set_position(tauri::LogicalPosition::new(
                    (screen_w - width) / 2.0,
                    screen_h - height - 70.0,
                ));
            }
            let _ = overlay.set_ignore_cursor_events(true);

            let handle = app.handle().clone();
            if let Some(main) = app.get_webview_window("main") {
                let handle = handle.clone();
                main.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { .. } = event {
                        let api = handle.state::<Api>();
                        stop_inner(&api.inner);
                        handle.exit(0);
                    }
                });
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running Lingora");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_for_agent_formats_lines() {
        let lines = vec![
            soniox::Line {
                speaker: "1".into(),
                ts: 1_000,
                original: "Hello".into(),
                translation: "สวัสดี".into(),
            },
            soniox::Line {
                speaker: "2".into(),
                ts: 7_000,
                original: "ขอบคุณ".into(),
                translation: String::new(),
            },
        ];
        let text = format_transcript(&lines);
        assert_eq!(text, "[00:00] Speaker 1: Hello → สวัสดี\n[00:06] Speaker 2: ขอบคุณ");
    }
}
