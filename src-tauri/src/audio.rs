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
    /// Default capture device (microphone).
    Mic,
}

/// Returns (device id, friendly name) of the default endpoint for the mode.
pub fn default_device(endpoint: Endpoint) -> Result<(String, String), String> {
    let _ = initialize_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let (direction, missing) = match endpoint {
        Endpoint::System => (Direction::Render, "ไม่พบอุปกรณ์เสียงออกสำหรับจับเสียงระบบ"),
        Endpoint::Mic => (Direction::Capture, "ไม่พบไมโครโฟน"),
    };
    let device = enumerator
        .get_default_device_for_role(direction, Role::Multimedia)
        .map_err(|_| missing.to_string())?;
    let id = device.get_id().map_err(|e| e.to_string())?;
    let name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "Audio device".into());
    Ok((id, name))
}

pub fn spawn_capture(
    endpoint: Endpoint,
    stop: Arc<AtomicBool>,
    mut on_error: impl FnMut(String) + Send + 'static,
    on_pcm: impl FnMut(Vec<u8>) + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        if let Err(err) = capture_loop(endpoint, &stop, on_pcm) {
            if !stop.load(Ordering::Relaxed) {
                on_error(err);
            }
        }
    })
}

fn capture_loop(
    endpoint: Endpoint,
    stop: &AtomicBool,
    mut on_pcm: impl FnMut(Vec<u8>),
) -> Result<(), String> {
    let _ = initialize_mta();
    let enumerator = DeviceEnumerator::new().map_err(|e| e.to_string())?;
    let (direction, missing) = match endpoint {
        Endpoint::System => (Direction::Render, "ไม่พบอุปกรณ์เสียงออกสำหรับจับเสียงระบบ"),
        Endpoint::Mic => (Direction::Capture, "ไม่พบไมโครโฟน"),
    };
    let device = enumerator
        .get_default_device_for_role(direction, Role::Multimedia)
        .map_err(|_| missing.to_string())?;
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
        .map_err(|e| format!("เปิดสตรีมเสียงไม่สำเร็จ: {e}"))?;

    let event = client.set_get_eventhandle().map_err(|e| e.to_string())?;
    let buffer_frames = client.get_buffer_size().map_err(|e| e.to_string())? as usize;
    let capture = client.get_audiocaptureclient().map_err(|e| e.to_string())?;
    client.start_stream().map_err(|e| e.to_string())?;

    let mut buf = vec![0u8; (buffer_frames.max(1024) * 2) * 2];
    while !stop.load(Ordering::Relaxed) {
        match event.wait_for_event(200) {
            Ok(()) => {}
            Err(wasapi::WasapiError::EventTimeout) => continue,
            Err(e) => {
                let _ = client.stop_stream();
                return Err(format!("เสียงหลุด: {e}"));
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
