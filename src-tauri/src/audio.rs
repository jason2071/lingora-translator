use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use wasapi::{
    initialize_mta, DeviceEnumerator, Direction, Role, SampleType, StreamMode, WaveFormat,
};

const SAMPLE_RATE: usize = 16000;
const FRAME_BYTES: usize = SAMPLE_RATE / 50 * 2; // 20 ms of s16 mono

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// Default render device, opened as WASAPI loopback.
    System,
    /// Capture device (microphone); defaults to the system default.
    Mic,
}

#[derive(Clone, Serialize)]
pub struct MicDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

fn find_device(
    enumerator: &DeviceEnumerator,
    endpoint: Endpoint,
    device_id: Option<&str>,
) -> Result<wasapi::Device, String> {
    if let Some(id) = device_id.map(str::trim).filter(|s| !s.is_empty()) {
        return enumerator.get_device(id).map_err(|_| match endpoint {
            Endpoint::Mic => "ไม่พบไมโครโฟนที่เลือกไว้ — ไปเลือกใหม่ที่ ตั้งค่า → ไมโครโฟน".to_string(),
            Endpoint::System => "ไม่พบอุปกรณ์เสียงออกสำหรับจับเสียงระบบ".to_string(),
        });
    }
    let (direction, missing) = match endpoint {
        Endpoint::System => (Direction::Render, "ไม่พบอุปกรณ์เสียงออกสำหรับจับเสียงระบบ"),
        Endpoint::Mic => (Direction::Capture, "ไม่พบไมโครโฟน"),
    };
    enumerator
        .get_default_device_for_role(direction, Role::Multimedia)
        .map_err(|_| missing.to_string())
}

/// Returns (device id, friendly name) of the selected (or default) endpoint.
pub fn resolve_device(
    endpoint: Endpoint,
    device_id: Option<&str>,
) -> Result<(String, String), String> {
    let _ = initialize_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let device = find_device(&enumerator, endpoint, device_id)?;
    let id = device.get_id().map_err(|e| e.to_string())?;
    let name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "Audio device".into());
    Ok((id, name))
}

/// Lists active capture (microphone) devices, default device first.
pub fn list_mic_devices() -> Result<Vec<MicDevice>, String> {
    let _ = initialize_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let default_id = enumerator
        .get_default_device_for_role(Direction::Capture, Role::Multimedia)
        .ok()
        .and_then(|d| d.get_id().ok());
    let collection = enumerator
        .get_device_collection(Direction::Capture)
        .map_err(|e| e.to_string())?;
    let count = collection.get_nbr_devices().map_err(|e| e.to_string())?;
    let mut devices = Vec::new();
    for i in 0..count {
        let Ok(device) = collection.get_device_at_index(i) else {
            continue;
        };
        let Ok(id) = device.get_id() else {
            continue;
        };
        let name = device
            .get_friendlyname()
            .unwrap_or_else(|_| "Microphone".into());
        let is_default = default_id.as_deref() == Some(id.as_str());
        devices.push(MicDevice {
            id,
            name,
            is_default,
        });
    }
    devices.sort_by_key(|d| !d.is_default);
    Ok(devices)
}

pub fn spawn_capture(
    endpoint: Endpoint,
    device_id: Option<String>,
    stop: Arc<AtomicBool>,
    mut on_error: impl FnMut(String) + Send + 'static,
    on_pcm: impl FnMut(Vec<u8>) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        if let Err(err) = capture_loop(endpoint, device_id.as_deref(), &stop, on_pcm) {
            if !stop.load(Ordering::Relaxed) {
                on_error(err);
            }
        }
    })
}

fn capture_loop(
    endpoint: Endpoint,
    device_id: Option<&str>,
    stop: &AtomicBool,
    mut on_pcm: impl FnMut(Vec<u8>),
) -> Result<(), String> {
    let _ = initialize_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let device = find_device(&enumerator, endpoint, device_id)?;
    let mut client = device.get_iaudioclient().map_err(|e| e.to_string())?;

    // shortcut: let WASAPI autoconvert to 16 kHz mono s16; add manual resample if a driver refuses it.
    // Render endpoint + Direction::Capture = loopback; capture endpoint + Direction::Capture = mic.
    let format = WaveFormat::new(16, 16, SampleType::Int, SAMPLE_RATE, 1, None);
    let (default_period, _min_period) = client.get_device_period().map_err(|e| e.to_string())?;
    client
        .initialize_client(
            &format,
            Direction::Capture,
            StreamMode::EventsShared {
                autoconvert: true,
                buffer_duration_hns: default_period,
            },
            None,
        )
        .map_err(|_| "เปิดเสียงไม่สำเร็จ — ตรวจสอบอุปกรณ์เสียงแล้วลองใหม่".to_string())?;

    let event = client.set_get_eventhandle().map_err(|e| e.to_string())?;
    let buffer_frames = client.get_buffer_size().map_err(|e| e.to_string())? as usize;
    let capture = client.get_audiocaptureclient().map_err(|e| e.to_string())?;
    client.start_stream().map_err(|e| e.to_string())?;

    let mut buf = vec![0u8; (buffer_frames.max(1024) * 2) * 2];
    while !stop.load(Ordering::Relaxed) {
        match event.wait_for_event(200) {
            Ok(()) => {}
            Err(wasapi::WasapiError::EventTimeout) => continue,
            Err(_) => {
                let _ = client.stop_stream();
                return Err("เสียงขาดหาย — ตรวจสอบอุปกรณ์เสียงแล้วลองใหม่".to_string());
            }
        }
        loop {
            let (frames, _) = capture
                .read_from_device(&mut buf)
                .map_err(|e| e.to_string())?;
            if frames == 0 {
                break;
            }
            let bytes = frames as usize * 2;
            on_pcm(buf[..bytes].to_vec());
        }
    }
    let _ = client.stop_stream();
    Ok(())
}

/// 16 kHz mono s16 bytes from a capture thread -> i16 sample queue for the mixer.
pub fn pcm_sink(buffer: Arc<Mutex<VecDeque<i16>>>) -> impl FnMut(Vec<u8>) + Send + 'static {
    move |pcm| {
        let mut queue = buffer.lock().unwrap();
        for pair in pcm.chunks_exact(2) {
            queue.push_back(i16::from_le_bytes([pair[0], pair[1]]));
        }
        // Keep at most 1 s buffered; drop oldest if a source runs ahead.
        while queue.len() > SAMPLE_RATE {
            queue.pop_front();
        }
    }
}

/// Mixes system + mic into fixed 20 ms frames and sends them to Soniox.
pub fn spawn_mixer(
    system: Arc<Mutex<VecDeque<i16>>>,
    mic: Arc<Mutex<VecDeque<i16>>>,
    stop: Arc<AtomicBool>,
    tx: mpsc::Sender<Vec<u8>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut next = Instant::now();
        let mut system_chunk = [0i16; SAMPLE_RATE / 50];
        let mut mic_chunk = [0i16; SAMPLE_RATE / 50];
        let mut out: Vec<u8> = Vec::with_capacity(FRAME_BYTES);
        while !stop.load(Ordering::Relaxed) {
            next += Duration::from_millis(20);
            let now = Instant::now();
            if next > now {
                std::thread::sleep(next - now);
            } else if now - next > Duration::from_millis(200) {
                next = now;
            }
            fill_chunk(&system, &mut system_chunk);
            fill_chunk(&mic, &mut mic_chunk);
            out.clear();
            for i in 0..system_chunk.len() {
                let mixed = (system_chunk[i] as i32 + mic_chunk[i] as i32)
                    .clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                out.extend_from_slice(&mixed.to_le_bytes());
            }
            let _ = tx.try_send(out.clone());
        }
    })
}

fn fill_chunk(buffer: &Mutex<VecDeque<i16>>, out: &mut [i16]) {
    let mut queue = buffer.lock().unwrap();
    for slot in out.iter_mut() {
        *slot = queue.pop_front().unwrap_or(0);
    }
}
