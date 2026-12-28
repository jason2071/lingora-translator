use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio_source: String,
    pub mic_device_id: String,
    pub engine: String,
    pub local_base_url: String,
    pub local_model: String,
    pub local_diarize: bool,
    pub target_language: String,
    pub source_language: String,
    pub language_hints: Vec<String>,
    pub font_size: u32,
    pub overlay_opacity: f32,
    pub overlay_text_color: String,
    pub overlay_shadow_color: String,
    pub overlay_shadow_strength: f32,
    pub agent_font_size: u32,
    pub openrouter_model: String,
    pub overlay_x: Option<f64>,
    pub overlay_y: Option<f64>,
    pub overlay_w: Option<f64>,
    pub overlay_h: Option<f64>,
    pub overlay_show_original: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            audio_source: "system".into(),
            mic_device_id: String::new(),
            engine: "soniox".into(),
            local_base_url: "http://127.0.0.1:1235/v1".into(),
            local_model: "google/gemma-4-e4b".into(),
            local_diarize: true,
            target_language: "th".into(),
            source_language: "auto".into(),
            language_hints: vec!["zh".into(), "en".into()],
            font_size: 20,
            overlay_opacity: 0.55,
            overlay_text_color: "#ffffff".into(),
            overlay_shadow_color: "#000000".into(),
            overlay_shadow_strength: 0.85,
            agent_font_size: 14,
            openrouter_model: "google/gemini-3.1-flash-lite".into(),
            overlay_x: None,
            overlay_y: None,
            overlay_w: None,
            overlay_h: None,
            overlay_show_original: true,
        }
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("Lingora");
    let _ = fs::create_dir_all(&dir);
    // One-time migration from the old data folder name.
    let legacy = base.join("LingoraLive");
    if legacy.is_dir() {
        for name in ["settings.json", "keys.json"] {
            let old = legacy.join(name);
            let new = dir.join(name);
            if old.is_file() && !new.exists() {
                let _ = fs::copy(&old, &new);
            }
        }
    }
    dir
}

pub fn load_env() {
    let exe_env = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join(".env")));
    for path in [Some(PathBuf::from(".env")), exe_env].into_iter().flatten() {
        let Ok(text) = fs::read_to_string(&path) else { continue };
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((key, value)) = line.split_once('=') {
                let key = key.trim();
                if !key.is_empty() && std::env::var_os(key).is_none() {
                    std::env::set_var(key, value.trim().trim_matches('"').trim_matches('\''));
                }
            }
        }
    }
}

pub fn load_settings() -> Settings {
    let path = app_dir().join("settings.json");
    let mut data: Settings = fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    // Older built-in defaults are replaced by the current default (summaries/Q&A model).
    if data.openrouter_model.trim().is_empty()
        || matches!(
            data.openrouter_model.as_str(),
            "google/gemini-2.5-flash" | "google/gemini-2.5-flash-lite"
        )
    {
        data.openrouter_model = Settings::default().openrouter_model;
    }
    // Qwen2.5-7B often leaks Chinese into Thai subtitles; Gemma 4 E4B (reasoning off) is the new default.
    if data.local_model.trim().is_empty() || data.local_model == "qwen2.5-7b-instruct" {
        data.local_model = Settings::default().local_model;
    }
    data
}

pub fn save_settings(settings: &Settings) {
    let path = app_dir().join("settings.json");
    if let Ok(text) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_agent_font_uses_default_14() {
        let old: Settings = serde_json::from_str(r#"{"font_size":34}"#).unwrap();
        assert_eq!(old.font_size, 34);
        assert_eq!(old.agent_font_size, 14);
        assert_eq!(old.mic_device_id, "");
        assert_eq!(old.overlay_w, None);
        assert_eq!(old.overlay_text_color, "#ffffff");
        assert_eq!(old.overlay_shadow_color, "#000000");
        assert!((old.overlay_shadow_strength - 0.85).abs() < 1e-6);
        assert!(old.overlay_show_original);
        assert_eq!(Settings::default().font_size, 20);
    }

    #[test]
    fn source_language_defaults_to_auto_and_roundtrips() {
        let old: Settings = serde_json::from_str(r#"{"font_size":34}"#).unwrap();
        assert_eq!(old.source_language, "auto");
        let mut s = Settings::default();
        s.source_language = "zh".into();
        let text = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&text).unwrap();
        assert_eq!(back.source_language, "zh");
    }
}

fn keys_path() -> PathBuf {
    app_dir().join("keys.json")
}

/// Keys saved from the in-app API key page (plain JSON in the app data folder).
pub fn load_app_keys() -> (Option<String>, Option<String>) {
    let Some(text) = fs::read_to_string(keys_path()).ok() else {
        return (None, None);
    };
    let value: serde_json::Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return (None, None),
    };
    let read = |name: &str| {
        value
            .get(name)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    (read("soniox"), read("openrouter"))
}

/// Applies keys saved from the UI over values loaded from .env.
pub fn load_keys_into_env() {
    let (soniox, openrouter) = load_app_keys();
    if let Some(key) = soniox {
        std::env::set_var("SONIOX_API_KEY", key);
    }
    if let Some(key) = openrouter {
        std::env::set_var("OPENROUTER_API_KEY", key);
    }
}

pub fn save_app_keys(soniox: Option<&str>, openrouter: Option<&str>) -> Result<(), String> {
    let (mut saved_soniox, mut saved_openrouter) = load_app_keys();
    if let Some(key) = soniox.map(str::trim).filter(|s| !s.is_empty()) {
        saved_soniox = Some(key.to_string());
    }
    if let Some(key) = openrouter.map(str::trim).filter(|s| !s.is_empty()) {
        saved_openrouter = Some(key.to_string());
    }
    let mut value = serde_json::Map::new();
    if let Some(key) = &saved_soniox {
        value.insert("soniox".into(), serde_json::Value::String(key.clone()));
        std::env::set_var("SONIOX_API_KEY", key);
    }
    if let Some(key) = &saved_openrouter {
        value.insert("openrouter".into(), serde_json::Value::String(key.clone()));
        std::env::set_var("OPENROUTER_API_KEY", key);
    }
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(value))
        .map_err(|e| e.to_string())?;
    fs::write(keys_path(), text).map_err(|e| format!("บันทึกคีย์ไม่สำเร็จ: {e}"))
}

pub fn mask_key(key: &str) -> String {
    let chars: Vec<char> = key.chars().collect();
    if chars.len() <= 10 {
        return "••••••".into();
    }
    let head: String = chars[..4].iter().collect();
    let tail: String = chars[chars.len() - 4..].iter().collect();
    format!("{head}••••{tail}")
}
