#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod local;
mod settings;
mod soniox;
mod vad;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

struct Live {
    status: String,
    message: String,
    lines: Vec<soniox::Line>,
    overlay_on: bool,
    started_at: Option<u64>,
    session_id: u64,
    agent: Vec<ChatTurn>,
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
    local_dl: Mutex<local::DownloadState>,
    session_seq: AtomicU64,
    session_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct ChatTurn {
    role: String,
    content: String,
}

#[derive(Default, Serialize, Deserialize)]
struct SavedSession {
    #[serde(default)]
    session_id: u64,
    #[serde(default)]
    started_at: Option<u64>,
    #[serde(default)]
    lines: Vec<soniox::Line>,
    #[serde(default)]
    agent: Vec<ChatTurn>,
}

fn load_session(path: &Option<PathBuf>) -> SavedSession {
    let Some(path) = path else {
        return SavedSession::default();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return SavedSession::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub(crate) fn persist_session(inner: &Inner) {
    let Some(path) = &inner.session_file else {
        return;
    };
    let session = {
        let live = inner.live.lock().unwrap();
        if live.session_id == 0 {
            return;
        }
        SavedSession {
            session_id: live.session_id,
            started_at: live.started_at,
            lines: live.lines.clone(),
            agent: live.agent.clone(),
        }
    };
    let Ok(text) = serde_json::to_string(&session) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn delete_session_file(inner: &Inner) {
    if let Some(path) = &inner.session_file {
        let _ = std::fs::remove_file(path);
    }
}

#[derive(Clone)]
struct Api {
    inner: Arc<Inner>,
}

impl Api {
    fn new() -> Self {
        let session_file = Some(settings::app_dir().join("session.json"));
        let saved = load_session(&session_file);
        Self {
            inner: Arc::new(Inner {
                settings: Mutex::new(settings::load_settings()),
                live: Mutex::new(Live {
                    status: "idle".into(),
                    message: String::new(),
                    lines: saved.lines,
                    overlay_on: false,
                    started_at: saved.started_at,
                    session_id: saved.session_id,
                    agent: saved.agent,
                }),
                running: Mutex::new(None),
                local_dl: Mutex::new(local::DownloadState::default()),
                session_seq: AtomicU64::new(saved.session_id),
                session_file,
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
    overlay_show_original: bool,
    session_started_at: Option<u64>,
    session_id: u64,
    font_size: u32,
    overlay_opacity: f32,
    overlay_text_color: String,
    overlay_shadow_color: String,
    overlay_shadow_strength: f32,
}

#[derive(Serialize)]
struct SettingsView {
    font_size: u32,
    overlay_opacity: f32,
    overlay_text_color: String,
    overlay_shadow_color: String,
    overlay_shadow_strength: f32,
    overlay_show_original: bool,
    agent_font_size: u32,
    openrouter_model: String,
    target_language: String,
    source_language: String,
    language_hints: Vec<String>,
    audio_source: String,
    mic_device_id: String,
    engine: String,
    local_base_url: String,
    local_model: String,
    local_diarize: bool,
    version: String,
    has_soniox_key: bool,
    has_openrouter_key: bool,
    default_openrouter_model: String,
}

#[derive(Deserialize)]
struct SettingsPatch {
    font_size: Option<u32>,
    overlay_opacity: Option<f32>,
    overlay_text_color: Option<String>,
    overlay_shadow_color: Option<String>,
    overlay_shadow_strength: Option<f32>,
    overlay_show_original: Option<bool>,
    agent_font_size: Option<u32>,
    openrouter_model: Option<String>,
    target_language: Option<String>,
    source_language: Option<String>,
    audio_source: Option<String>,
    mic_device_id: Option<String>,
    engine: Option<String>,
    local_base_url: Option<String>,
    local_model: Option<String>,
    local_diarize: Option<bool>,
}

#[cfg(test)]
pub(crate) fn ensure_test_dlls() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let Some(dir) = exe.parent() else {
            return;
        };
        let Some(profile) = dir.parent() else {
            return;
        };
        for name in [
            "onnxruntime.dll",
            "onnxruntime_providers_shared.dll",
            "sherpa-onnx-c-api.dll",
            "sherpa-onnx-cxx-api.dll",
            "DirectML.dll",
        ] {
            let src = profile.join(name);
            let dst = dir.join(name);
            if src.is_file() && !dst.is_file() {
                let _ = std::fs::copy(&src, &dst);
            }
        }
    });
}

fn has_env(name: &str) -> bool {
    std::env::var(name).map(|v| !v.trim().is_empty()).unwrap_or(false)
}

fn valid_hex_color(value: &str) -> bool {
    let v = value.trim();
    matches!(v.len(), 4 | 7)
        && v.starts_with('#')
        && v[1..].chars().all(|c| c.is_ascii_hexdigit())
}

fn settings_view(inner: &Inner) -> SettingsView {
    let s = inner.settings.lock().unwrap();
    SettingsView {
        font_size: s.font_size,
        overlay_opacity: s.overlay_opacity,
        overlay_text_color: s.overlay_text_color.clone(),
        overlay_shadow_color: s.overlay_shadow_color.clone(),
        overlay_shadow_strength: s.overlay_shadow_strength,
        overlay_show_original: s.overlay_show_original,
        agent_font_size: s.agent_font_size,
        openrouter_model: s.openrouter_model.clone(),
        target_language: s.target_language.clone(),
        source_language: s.source_language.clone(),
        language_hints: s.language_hints.clone(),
        audio_source: s.audio_source.clone(),
        mic_device_id: s.mic_device_id.clone(),
        engine: s.engine.clone(),
        local_base_url: s.local_base_url.clone(),
        local_model: s.local_model.clone(),
        local_diarize: s.local_diarize,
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
    let lines = live.lines.clone();
    StateView {
        status: live.status.clone(),
        message: live.message.clone(),
        lines,
        overlay_on: live.overlay_on,
        overlay_show_original: s.overlay_show_original,
        session_started_at: live.started_at,
        session_id: live.session_id,
        font_size: s.font_size,
        overlay_opacity: s.overlay_opacity,
        overlay_text_color: s.overlay_text_color.clone(),
        overlay_shadow_color: s.overlay_shadow_color.clone(),
        overlay_shadow_strength: s.overlay_shadow_strength,
    }
}

#[tauri::command]
fn get_agent_chat(api: State<Api>) -> Vec<ChatTurn> {
    api.inner.live.lock().unwrap().agent.clone()
}

#[tauri::command]
fn save_agent_chat(api: State<Api>, history: Vec<ChatTurn>) {
    let history: Vec<ChatTurn> = history
        .into_iter()
        .filter(|t| matches!(t.role.as_str(), "user" | "assistant") && !t.content.trim().is_empty())
        .collect();
    api.inner.live.lock().unwrap().agent = history;
    persist_session(&api.inner);
}

fn save_overlay_geometry(app: &tauri::AppHandle, inner: &Inner) {
    let Some(overlay) = app.get_webview_window("overlay") else {
        return;
    };
    let (Ok(pos), Ok(size)) = (overlay.outer_position(), overlay.outer_size()) else {
        return;
    };
    if size.width < 160 || size.height < 80 {
        return;
    }
    let mut s = inner.settings.lock().unwrap();
    let (x, y, w, h) = (pos.x as f64, pos.y as f64, size.width as f64, size.height as f64);
    if s.overlay_x == Some(x)
        && s.overlay_y == Some(y)
        && s.overlay_w == Some(w)
        && s.overlay_h == Some(h)
    {
        return;
    }
    s.overlay_x = Some(x);
    s.overlay_y = Some(y);
    s.overlay_w = Some(w);
    s.overlay_h = Some(h);
    settings::save_settings(&s);
}

#[tauri::command]
fn save_overlay_bounds(app: tauri::AppHandle, api: State<Api>) {
    save_overlay_geometry(&app, &api.inner);
}

#[tauri::command]
fn set_overlay(app: tauri::AppHandle, api: State<Api>, on: bool) {
    api.inner.live.lock().unwrap().overlay_on = on;
    if let Some(overlay) = app.get_webview_window("overlay") {
        if on {
            let _ = overlay.set_ignore_cursor_events(false);
            let _ = overlay.show();
        } else {
            let _ = overlay.set_ignore_cursor_events(true);
            let _ = overlay.hide();
        }
    }
}

#[tauri::command]
fn get_settings(api: State<Api>) -> SettingsView {
    settings_view(&api.inner)
}

#[tauri::command]
fn get_local_status(api: State<Api>) -> local::LocalStatus {
    local::status(&api.inner)
}

#[tauri::command]
fn list_mic_devices() -> Result<Vec<audio::MicDevice>, String> {
    audio::list_mic_devices()
}

#[tauri::command]
async fn download_local_models(api: State<'_, Api>) -> Result<(), String> {
    let inner = api.inner.clone();
    local::download_models(inner).await;
    Ok(())
}

#[tauri::command]
async fn check_lmstudio(
    api: State<'_, Api>,
    base_url: Option<String>,
) -> Result<Vec<String>, String> {
    let url = base_url
        .filter(|u| !u.trim().is_empty())
        .unwrap_or_else(|| api.inner.settings.lock().unwrap().local_base_url.clone());
    local::list_models(&url).await
}

#[tauri::command]
fn save_settings(api: State<Api>, patch: SettingsPatch) -> SettingsView {
    let mut s = api.inner.settings.lock().unwrap();
    if let Some(v) = patch.font_size {
        s.font_size = v.clamp(18, 48);
    }
    if let Some(v) = patch.overlay_opacity {
        s.overlay_opacity = v.clamp(0.0, 0.95);
    }
    if let Some(v) = patch.overlay_text_color {
        if valid_hex_color(&v) {
            s.overlay_text_color = v.to_ascii_lowercase();
        }
    }
    if let Some(v) = patch.overlay_shadow_color {
        if valid_hex_color(&v) {
            s.overlay_shadow_color = v.to_ascii_lowercase();
        }
    }
    if let Some(v) = patch.overlay_shadow_strength {
        s.overlay_shadow_strength = v.clamp(0.0, 1.0);
    }
    if let Some(v) = patch.overlay_show_original {
        s.overlay_show_original = v;
    }
    if let Some(v) = patch.agent_font_size {
        s.agent_font_size = v.clamp(12, 24);
    }
    if let Some(v) = patch.openrouter_model {
        let v = v.trim();
        if !v.is_empty() {
            s.openrouter_model = v.to_string();
        }
    }
    if let Some(v) = patch.target_language {
        if matches!(v.as_str(), "th" | "en" | "zh") {
            s.target_language = v;
        }
    }
    if let Some(v) = patch.source_language {
        if matches!(v.as_str(), "auto" | "zh" | "en" | "th" | "ja") {
            s.source_language = v;
        }
    }
    if let Some(v) = patch.audio_source {
        if matches!(v.as_str(), "system" | "mic" | "both") {
            s.audio_source = v;
        }
    }
    if let Some(v) = patch.mic_device_id {
        s.mic_device_id = v.trim().to_string();
    }
    if let Some(v) = patch.engine {
        if matches!(v.as_str(), "soniox" | "local") {
            s.engine = v;
        }
    }
    if let Some(v) = patch.local_base_url {
        s.local_base_url = local::normalize_base_url(&v);
    }
    if let Some(v) = patch.local_model {
        let v = v.trim();
        if !v.is_empty() {
            s.local_model = v.to_string();
        }
    }
    if let Some(v) = patch.local_diarize {
        s.local_diarize = v;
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
    let (
        api_key,
        source_language,
        hints,
        target,
        source_mode,
        engine,
        local_base_url,
        local_model,
        local_diarize,
        mic_device_id,
    ) = {
        let s = inner.settings.lock().unwrap();
        let mode = match s.audio_source.as_str() {
            "mic" => "mic",
            "both" => "both",
            _ => "system",
        };
        let mic_device_id = s.mic_device_id.trim().to_string();
        let source_language = match s.source_language.as_str() {
            "zh" | "en" | "th" | "ja" => s.source_language.clone(),
            _ => "auto".to_string(),
        };
        // Auto sends no hints so Soniox detects any supported language;
        // picking a specific source language narrows the hint to that language.
        let hints = match source_language.as_str() {
            "zh" => vec!["zh".to_string()],
            "en" => vec!["en".to_string()],
            "th" => vec!["th".to_string()],
            "ja" => vec!["ja".to_string()],
            _ => Vec::new(),
        };
        (
            std::env::var("SONIOX_API_KEY").unwrap_or_default().trim().to_string(),
            source_language,
            hints,
            s.target_language.clone(),
            mode,
            s.engine.clone(),
            s.local_base_url.clone(),
            s.local_model.clone(),
            s.local_diarize,
            mic_device_id,
        )
    };
    let mic_id = (!mic_device_id.is_empty()).then(|| mic_device_id.clone());
    if engine == "local" {
        if source_language == "auto" {
            if !local::auto_asr_ready() {
                return Err(
                    "ยังไม่มีโมเดลโหมดออโต้ในเครื่อง — ไปที่ ตั้งค่า → Local (ฟรี) แล้วกดโหลดโมเดล"
                        .into(),
                );
            }
        } else if source_language == "th" {
            if !local::thai_asr_ready() {
                return Err(
                    "ยังไม่มีโมเดลแปลงเสียงไทยในเครื่อง — ไปที่ ตั้งค่า → Local (ฟรี) แล้วกดโหลดโมเดล"
                        .into(),
                );
            }
        } else if !local::asr_ready() {
            return Err("ยังไม่ได้เตรียมระบบแปลในเครื่อง — ไปที่ ตั้งค่า → Local (ฟรี) แล้วกดโหลดโมเดล".into());
        }
        let base = local::normalize_base_url(&local_base_url);
        local::list_models(&base).await.map_err(|e| {
            if e.contains("ไม่พบโมเดล") {
                "ยังไม่มีโมเดลแปลในเครื่อง — เปิด LM Studio แล้วโหลดโมเดลก่อนเริ่มแปล".to_string()
            } else {
                "ยังเชื่อมต่อระบบแปลในเครื่องไม่ได้ — เปิด LM Studio แล้วกด Start Server ก่อนเริ่มแปล".to_string()
            }
        })?;
    } else if api_key.is_empty() {
        return Err("ยังไม่ได้ตั้งค่าคีย์ Soniox — ไปที่ ตั้งค่า → Soniox เพื่อกรอกคีย์".into());
    }
    let mic_check = mic_id.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
        let selected_mic = mic_check.as_deref();
        match source_mode {
            "mic" => {
                audio::resolve_device(audio::Endpoint::Mic, selected_mic)?;
            }
            "both" => {
                audio::resolve_device(audio::Endpoint::System, None)?;
                audio::resolve_device(audio::Endpoint::Mic, selected_mic)?;
            }
            _ => {
                audio::resolve_device(audio::Endpoint::System, None)?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())??;

    let session_seq = {
        let mut live = inner.live.lock().unwrap();
        // Keep the transcript across stop/start; a session only changes via the Clear button.
        let session_seq = if live.session_id == 0 {
            inner.session_seq.fetch_add(1, Ordering::SeqCst) + 1
        } else {
            live.session_id
        };
        live.session_id = session_seq;
        live.started_at = Some(settings::now_ms());
        live.status = "connecting".into();
        live.message = if engine == "local" {
            "กำลังเตรียมระบบแปล…".into()
        } else {
            String::new()
        };
        session_seq
    };
    persist_session(&inner);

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
                None,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                audio::pcm_sink(system_buf.clone()),
            ));
            threads.push(audio::spawn_capture(
                audio::Endpoint::Mic,
                mic_id.clone(),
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
                mic_id.clone(),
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
                None,
                stop_flag.clone(),
                make_on_error(stop_flag.clone(), inner.clone()),
                move |pcm| {
                    let _ = tx.try_send(pcm);
                },
            ));
        }
    }
    threads.push(vad::spawn_gate(raw_rx, gated_tx, stop_flag.clone()));

    if engine == "local" {
        let cfg = local::LocalConfig {
            base_url: local::normalize_base_url(&local_base_url),
            model: local_model.clone(),
            diarize: local_diarize,
            language: source_language.clone(),
            target_language: target.clone(),
        };
        local::start(
            inner.clone(),
            frame_rx,
            stop_flag.clone(),
            cfg,
            session_seq,
        )?;
    } else {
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
                        let mut live = callback_inner.live.lock().unwrap();
                        if live.session_id == session_seq {
                            live.lines = lines;
                        }
                        drop(live);
                        persist_session(&callback_inner);
                    }
                }
            },
        ));
    }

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
    drop(live);
    persist_session(inner);
}

#[tauri::command]
fn stop_stream(api: State<Api>) {
    stop_inner(&api.inner);
}

#[tauri::command]
fn clear_session(api: State<Api>) {
    stop_inner(&api.inner);
    let next_session = api.inner.session_seq.fetch_add(1, Ordering::SeqCst) + 1;
    {
        let mut live = api.inner.live.lock().unwrap();
        live.lines.clear();
        live.agent.clear();
        live.status = "idle".into();
        live.message.clear();
        live.started_at = None;
        live.session_id = next_session;
    }
    delete_session_file(&api.inner);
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

const MAX_TRANSCRIPT_CHARS: usize = 160_000;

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
        return Err("ยังไม่ได้ตั้งค่าคีย์ผู้ช่วย AI — ไปที่ ตั้งค่า → OpenRouter เพื่อกรอกคีย์".into());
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
        .map_err(|_| "เชื่อมต่อผู้ช่วย AI ไม่สำเร็จ — ตรวจสอบอินเทอร์เน็ตแล้วลองใหม่".to_string())?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        let message = match status.as_u16() {
            401 | 403 => "คีย์ผู้ช่วย AI ไม่ถูกต้องหรือหมดอายุ — ตรวจสอบที่ ตั้งค่า → OpenRouter",
            429 => "ใช้งานผู้ช่วย AI บ่อยเกินไป — รอสักครู่แล้วลองใหม่",
            _ => "ผู้ช่วย AI ขัดข้อง — ลองใหม่อีกครั้ง",
        };
        return Err(message.to_string());
    }
    let content = body
        .pointer("/choices/0/message/content")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        return Err("ผู้ช่วย AI ไม่ได้ตอบกลับ — ลองใหม่อีกครั้ง".into());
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
                "คุณเป็นผู้ช่วยที่กำลังดูไลฟ์อยู่กับผู้ใช้ สรุปจากบทถ่ายทอด/คำแปลภาษาไทยด้านล่างเท่านั้น\nสไตล์: เป็นกันเอง กระชับ เหมือนผู้ช่วยเล่าให้เพื่อนฟัง ไม่เป็นทางการ\nรูปแบบ: สรุปให้ครอบคลุมทุกประเด็นสำคัญเรียงตามลำดับเวลา ใช้หัวข้อย่อยสั้น ๆ ได้ตามความจำเป็น (ไม่จำกัดจำนวนข้อ) เก็บชื่อเฉพาะ ตัวเลข ข้อสรุป และรายละเอียดสำคัญไว้ ห้ามตัดเนื้อหาเพียงเพื่อให้สั้น\nห้ามเกริ่นนำหรือลงท้ายฟุ่มเฟือย ห้ามแต่งข้อมูลที่ไม่มีในบท ถ้าข้อมูลน้อยให้สรุปสั้นตามจริง\n\nบทถ่ายทอด:\n{transcript}"
            )
        },
        { "role": "user", "content": "สรุปย้อนหลังให้หน่อย" }
    ]);
    openrouter_chat(model, messages, 1200).await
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
            clear_session,
            set_overlay,
            save_overlay_bounds,
            fetch_openrouter_models,
            get_keys,
            save_keys,
            window_minimize,
            window_toggle_maximize,
            window_close,
            check_update,
            install_update,
            summarize_session,
            ask_session,
            get_agent_chat,
            save_agent_chat,
            get_local_status,
            download_local_models,
            check_lmstudio,
            list_mic_devices
        ])
        .setup(|app| {
            let overlay = WebviewWindowBuilder::new(
                app,
                "overlay",
                WebviewUrl::App("overlay.html".into()),
            )
            .title("Lingora Overlay")
            .inner_size(900.0, 130.0)
            .min_inner_size(260.0, 70.0)
            .decorations(false)
            .transparent(true)
            .always_on_top(true)
            .skip_taskbar(true)
            .focused(false)
            .shadow(false)
            .visible(false)
            .resizable(true)
            .build()?;

            let saved = {
                let api = app.state::<Api>();
                let s = api.inner.settings.lock().unwrap();
                (s.overlay_x, s.overlay_y, s.overlay_w, s.overlay_h)
            };
            let monitor = overlay.primary_monitor().ok().flatten();
            let mut restored = false;
            if let (Some(x), Some(y), Some(w), Some(h)) = saved {
                if w >= 160.0 && h >= 80.0 {
                    let monitors = overlay.available_monitors().unwrap_or_default();
                    let visible = monitors.is_empty()
                        || monitors.iter().any(|m| {
                            let mp = m.position();
                            let ms = m.size();
                            let ox = (mp.x + ms.width as i32).min(x as i32 + w as i32)
                                - mp.x.max(x as i32);
                            let oy = (mp.y + ms.height as i32).min(y as i32 + h as i32)
                                - mp.y.max(y as i32);
                            ox > 80 && oy > 50
                        });
                    if visible {
                        let _ = overlay.set_size(tauri::PhysicalSize::new(w as u32, h as u32));
                        let _ =
                            overlay.set_position(tauri::PhysicalPosition::new(x as i32, y as i32));
                        restored = true;
                    }
                }
            }
            if !restored {
                if let Some(monitor) = monitor {
                    let scale = monitor.scale_factor();
                    let screen_w = monitor.size().width as f64 / scale;
                    let screen_h = monitor.size().height as f64 / scale;
                    let width = (screen_w - 96.0).min(960.0);
                    let height = 130.0;
                    let _ = overlay.set_size(tauri::LogicalSize::new(width, height));
                    let _ = overlay.set_position(tauri::LogicalPosition::new(
                        (screen_w - width) / 2.0,
                        screen_h - height - 48.0,
                    ));
                }
            }
            let _ = overlay.set_ignore_cursor_events(true);

            let handle = app.handle().clone();
            if let Some(main) = app.get_webview_window("main") {
                let _ = main.unminimize();
                let _ = main.show();
                let _ = main.set_focus();
                let handle = handle.clone();
                main.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { .. } = event {
                        let api = handle.state::<Api>();
                        save_overlay_geometry(&handle, &api.inner);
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
                pause_ms: 0,
            },
            soniox::Line {
                speaker: "2".into(),
                ts: 7_000,
                original: "ขอบคุณ".into(),
                translation: String::new(),
                pause_ms: 0,
            },
        ];
        let text = format_transcript(&lines);
        assert_eq!(text, "[00:00] Speaker 1: Hello → สวัสดี\n[00:06] Speaker 2: ขอบคุณ");
    }
}
