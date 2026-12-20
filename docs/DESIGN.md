# Lingora — Real-time System Audio Translator

แอปแปลภาษาแบบเรียลไทม์จากเสียงของระบบ (system audio) บน Windows
ถอดเสียงด้วย **Soniox Realtime STT** แล้วให้ **AI Agent** เกลาคำแปลให้ถูกบริบท พร้อมซับไตเติลลอยตัวและหน้าต่างสรุป/ถามตอบ

> สถานะ: **Phase 1 (MVP) เสร็จแล้ว** — Rust + Tauri, แปลสดจากเสียงระบบ/ไมโครโฟนด้วย Soniox, overlay, ไม่เก็บประวัติ
> Phase ถัดไป: Phase 2 (AI Agent ผ่าน OpenRouter)

---

## 0. ข้อสรุปที่ล็อกแล้ว (v0.2)

| หัวข้อ | ข้อสรุป |
|---|---|
| ภาษาเป้าหมาย | **ไทย** (one-way: ภาษาอะไรก็ได้ → ไทย) |
| ต้นทางหลัก | **ภาษาจีนกลาง (Mandarin)** — คลิปและไลฟ์สด (language hints: `["zh", "en"]` เผื่อคำอังกฤษปน) |
| เนื้อหา | คลิป/ไลฟ์สดจากเสียงระบบบนเครื่อง (ไม่ใช่ประชุมสองทางใน v1) |
| เอาต์พุต | **ซับไตเติลเท่านั้น** ไม่มีเสียงพากย์/TTS |
| AI Agent | **OpenRouter** (fast lane = โมเดลเร็ว/ถูก, slow lane = โมเดลเก่งกว่า; เลือก model ID ใน config) |
| หน้าตา | **minimal** — glass dark, ฟอนต์บาง, ไม่มีปุ่มรก |
| UI Stack | **Rust + Tauri v2** (backend Rust, UI HTML/CSS/JS หลายหน้า, overlay เป็นหน้าต่างแยก transparent + click-through) |
| Agent model | default = โมเดลเร็ว/ถูกบน OpenRouter; เปลี่ยนใน Settings แล้ว **จำค่าไว้** (บันทึกใน settings) |
| ค่าใช้จ่าย | ไม่ตั้งเพดานบังคับ |
| API keys | `SONIOX_API_KEY`, `OPENROUTER_API_KEY` ใส่ใน `.env` เอง |
| Overlay | ค่าเริ่มต้นล่างกึ่งกลางจอ ฟอนต์ ~30px |
| ประวัติ | **ไม่เก็บประวัติ** (ตัดออกตามที่ตกลง) |
| สภาพแวดล้อมเครื่อง | Rust 1.95 (stable-x86_64-pc-windows-msvc) + VS Build Tools, Tauri v2 |

---

## 1. เป้าหมายและขอบเขต

| ข้อ | รายละเอียด |
|---|---|
| อินพุต | เสียงที่กำลังเล่นในเครื่อง (YouTube, Bilibili, Twitch, เกม, VOD) ผ่าน WASAPI loopback; ไมโครโฟนเป็นเฟสถัดไป |
| เอาต์พุต | ซับไตเติลลอยตัว (draft ทันที → Agent เกลา), control pill ขนาดเล็ก, แผง transcript/ประวัติแบบเลื่อนเปิด, export SRT/VTT/คัดลอกข้อความ |
| ภาษา | one-way: จีน (และภาษาอื่นที่ตรวจพบ) → ไทย; two-way เป็นเฟสถัดไป |
| แพลตฟอร์ม | Windows 10/11 ก่อน (สถาปัตยกรรมแยก audio capture ออกเพื่อต่อ macOS/Linux ทีหลัง) |
| ผู้ใช้ | คนเดียวบนเครื่อง (local-first) ไม่มีเซิร์ฟเวอร์กลาง |

**ไม่ทำใน v1:** เสียงพากย์/TTS (ยกเลิกตามที่ตกลง — เก็บเป็นทางเลือกอนาคต), แชร์เซสชันข้ามเครื่อง, มือถือ, two-way/ไมค์ (เฟส 3)

---

## 2. หลักการออกแบบ

1. **เร็วด้วย Soniox ก่อน แล้วค่อยเกลาด้วย Agent** — Soniox แปลแบบ token-by-token ในสตรีมเดียวกับ STT ทำให้เห็นคำแปลภายในไม่ถึงวินาที ส่วน AI Agent ทำงานระดับ *segment* (หลังจบประโยค) เพื่อแก้ศัพท์ บริบท สรรพนาม และชื่อเฉพาะ
2. **Draft ไม่ блокเอาต์พุต** — Agent ช้า/ล่มได้ แต่ผู้ใช้ยังเห็น draft จาก Soniox เสมอ; ผลจาก Agent แทนที่ draft แบบมีป้ายกำกับ
3. **Feedback loop ปิดได้** — เสียง TTS/เสียงแจ้งเตือนไม่ถูก loopback กลับเข้า STT (ดู §9)
4. **สมองแยกจากหู** — audio layer, STT layer, agent layer, UI layer คุยกันผ่าน event/ข้อความ ไม่ผูกกัน
5. **ทุกอย่างเก็บในเครื่อง** — API key อยู่ใน `keys.json` (หน้าคีย์ API) หรือ `.env` (ไม่อยู่ใน git), ข้อมูลเซสชันอยู่ใน `%LOCALAPPDATA%\Lingora`

---

## 3. สถาปัตยกรรมภาพรวม

```
┌──────────────────────────── Windows ────────────────────────────┐
│                                                                 │
│  [ลำโพง/หูฟัง output] ──WASAPI loopback──► ┌─────────────────┐  │
│                                             │ Audio Capture   │  │
│  [ไมค์] ──────────────────────────────────► │ downmix→16k mono│  │
│                                             │ PCM s16le 20ms  │  │
│                                             └────────┬────────┘  │
│                                                      │ frames    │
│                                                      ▼           │
│                                    ┌──────────────────────────┐  │
│                                    │ Session Orchestrator     │  │
│                                    │ asyncio · ring buffer    │  │
│                                    │ reconnect · metrics      │  │
│                                    └───────┬──────────┬───────┘  │
│                                            │ WS       │          │
│                                            ▼          ▼          │
│                              ┌──────────────────┐  ┌───────────┐ │
│                              │ Soniox Realtime  │  │ Segment   │ │
│                              │ STT + translation│  │ Builder   │ │
│                              │ stt-rt-v6        │  │ (final →  │ │
│                              │ tokens: original │  │ utterance)│ │
│                              │ + translation    │  └─────┬─────┘ │
│                              └────────┬─────────┘        │       │
│                                       │ draft tokens     │ seg   │
│                                       ▼                  ▼       │
│                              ┌────────────────────────────────┐  │
│                              │ Event Bus (in-process)         │  │
│                              │ transcript.draft / .final      │  │
│                              │ translation.draft / .refined   │  │
│                              └───┬───────────────┬────────────┘  │
│                                  │               │               │
│                  ┌───────────────▼──┐      ┌─────▼─────────────┐ │
│                  │ AI Agent         │      │ UI                │ │
│                  │ Translator       │      │ • Overlay subtitles│ │
│                  │ • refine per seg │      │ • Main window     │ │
│                  │ • glossary       │      │ • Agent chat      │ │
│                  │ • summary / Q&A  │      │ • Export          │ │
│                  └───────┬──────────┘      └───────────────────┘ │
│                          │ translation_terms ◄── feedback เข้า context │
│                          ▼                                        │
│                  ┌──────────────┐        ┌─────────────────────┐  │
│                  │ LLM provider │        │ SQLite (sessions,   │  │
│                  │ (configurable)│       │ segments, glossary) │  │
│                  └──────────────┘        └─────────────────────┘  │
│                                          │ history.json        │  │
└─────────────────────────────────────────────────────────────────┘
```

---

## 4. เลเยอร์และความรับผิดชอบ

### 4.1 Audio Capture (`audio/`)
- **แหล่งเสียง 3 โหมด** (`settings.audio_source`): `system` = default output loopback, `mic` = default ไมโครโฟน, `both` = มิกซ์เสียงระบบ + ไมโครโฟน (`spawn_mixer` เฟรมละ 20 ms) — ค่าเริ่มต้น `system`
- **VAD gate (Silero VAD ผ่าน crate `silero` + ONNX Runtime, โมเดลฝังในแอป ~2MB, ฟรี ไม่มีค่าใช้จ่ายเพิ่ม)**: แทรกหลัง capture/mixer ก่อนถึง Soniox (`vad.rs`) — ตรวจทีละ 32 ms (512 samples @16k), เกณฑ์เปิด 0.4 / ปิด 0.2, pre-roll 64 ms, hangover 450 ms; ช่วงไม่ใช่เสียงพูดถูกแทนด้วยความเงียบ (zeros) ยาวเท่าเดิม → สตรีมเดียวต่อเนื่อง ค่า Soniox เท่าเดิม ไม่มี API เพิ่ม
- โหมด `both` แหล่งเดียวเป็นสตรีมเดียว (มิกซ์ก่อนส่ง Soniox) เพื่อไม่ให้มีสองสตรีมซ้อนกัน
- ให้ WASAPI `autoconvert` เป็น **16 kHz mono s16le** ตรง ๆ (`WaveFormat::new(16,16,Int,16000,1)`) — ไม่มี resampler ในโค้ด
- คิวไป Soniox เป็น `tokio::sync::mpsc` ขนาด 200 เฟรม; เต็มแล้ว drop เฟรมใหม่ทิ้งเพื่อคุม latency
- ใช้ default output / default ไมโครโฟนของ Windows (ยังไม่มีอุปกรณ์ picker รายตัว)

### 4.2 Soniox Client (`soniox/`)
ใช้ WebSocket Realtime API ของ Soniox (`stt-rt-v6`) พร้อม config โดยประมาณ:

```json
{
  "model": "stt-rt-v6",
  "audio_format": "pcm_s16le",
  "sample_rate": 16000,
  "num_channels": 1,
  "language_hints": ["zh", "en"],
  "enable_language_identification": true,
  "enable_speaker_diarization": true,
  "enable_endpoint_detection": true,
  "translation": { "type": "one_way", "target_language": "th" },
  "context": {
    "general": [
      { "key": "domain", "value": "..." },
      { "key": "topic", "value": "..." }
    ],
    "terms": ["ชื่อเฉพาะ", "ศัพท์เทคนิค"],
    "translation_terms": [
      { "source": "Mr. Smith", "target": "คุณสมิธ" }
    ]
  }
}
```

- `two_way` ใช้ `language_a` / `language_b` (เฟส 3)
- `language_hints: ["zh", "en"]` เพราะไลฟ์สายเทค/เกมจีนมักปนคำอังกฤษ; ถ้าตรวจพบภาษาอื่น Soniox ยังถอดได้เพราะไม่ได้ fix ภาษา แต่ hint ช่วยความแม่นยำ
- `enable_speaker_diarization: true` — รวม token เป็นช่วงต่อผู้พูด (`Speaker 1..15` ตามที่ Soniox ตรวจได้) แสดงในหน้าหลักและบันทึกใน history; overlay เปิด/ปิดด้วยสวิตช์ในหน้าหลัก (ค่าเริ่มต้นปิด)
- **Token handling:** token ที่ `is_final: true` ต่อท้ายรายการสะสมเท่านั้น; non-final ถูกส่งซ้ำ/เปลี่ยนได้ → รีเซ็ตทุกครั้งที่ event ใหม่เข้ามา
- `translation_status` แยก `original` กับ `translation`; คำแปลไม่มี timestamp ให้จับคู่ตามลำดับกับ segment
- ** reconnect:** ต่อใหม่อัตโนมัติแบบ backoff, ส่ง `finalize` เมื่อหยุด/เปลี่ยนอุปกรณ์, เก็บ `final_audio_proc_ms` ไว้ทำ telemetry และ sync ซับ
- Context (`terms`, `translation_terms`) อัปเดตได้จาก Agent (ส่งเมื่อต่อ session ใหม่หรือตาม API รองรับ)

### 4.3 Segment Builder (`core/segmenter.py`)
รวม final tokens เป็น **utterance/segment** ตามเงื่อนไข:
- ตรวจ endpoint / เครื่องหมายวรรคตอน / หยุดพูด > ~700 ms
- เปลี่ยน speaker
- ความยาวสูงสุด ~8 วินาที (ตัดตรงช่องว่างคำ)
- อย่างช้าที่สุดทุก ~2.5 วินาที กรณีพูดต่อเนื่องไม่มีจังหวะหยุด

ผลลัพธ์ `Segment { id, source, speaker, start_ms, end_ms, text, lang, draft_translation }`

### 4.4 AI Agent — Translator Agent (`agent/`)
ทำงาน **ต่อ segment** ไม่ใช่ต่อ token เพื่อคุม latency และค่าใช้จ่าย

**อินพุตของ Agent**
- segment ปัจจุบัน (ต้นฉบับ + draft จาก Soniox)
- rolling context: 6–10 segment ก่อนหน้า + running summary ของเซสชัน
- glossary (คำศัพท์ที่ผู้ใช้กำหนด + คำที่ Agent ค้นพบ)
- โปรไฟล์สไตล์: ทางการ/กันเอง, คำลงท้าย, สรรพนาม, ข้อห้าม

**เอาต์พุตแบบ structured JSON**
```json
{
  "refined_translation": "...",
  "confidence": 0.94,
  "notes": "แก้ชื่อเฉพาะ / เลือกสรรพนามตามบริบท",
  "new_terms": [{ "source": "...", "target": "..." }],
  "speaker_label": "ผู้บรรยาย"
}
```

**สองเลน**
| เลน | เมื่อไหร่ | งาน |
|---|---|---|
| Fast lane | ทุกครั้งที่ segment จบ | เกลาคำแปล segment นั้น (timeout ~3 วิ; ถ้าเกิน → คง draft) |
| Slow lane | หลังหยุดพูด > 3 วิ / ทุก N segment / จบเซสชัน | ทบทวนหลาย segment, สรุป, อัปเดต glossary, จัด speaker label |

**Tools ของ Agent**
- `get_recent_context(n)` — ดึง segment ล่าสุด
- `lookup_glossary(term)` / `save_term(source, target)` — คลังศัพท์กลาง (sync กลับเป็น `translation_terms` ของ Soniox)
- `summarize_session()` — บันทึกย่อ/action items
- `answer_question(question)` — ถามตอบเกี่ยวกับเนื้อหาที่ผ่านมา (จาก transcript ที่เก็บไว้)

**Guardrails**
- System prompt: แปลเท่านั้น ห้ามเพิ่ม/ตัดเนื้อหา รักษาชื่อ ตัวเลข หน่วย
- บังคับ JSON schema + validate; parse ไม่ได้ → ใช้ draft
- Rate limit / circuit breaker: ถ้า fail ติดกัน 3 ครั้ง ลดเป็น slow lane only + แจ้งเตือนใน UI
- เลือก LLM provider ได้ผ่าน config (cloud หรือ local) — ไม่ hardcode เจ้าใดเจ้าหนึ่ง

### 4.5 UI (`ui/`)
**Overlay ซับไตเติล (หน้าต่างแยก transparent + click-through, HTML/CSS)**
- frameless, always-on-top, transparent, skip taskbar, `set_ignore_cursor_events(true)` (คลิกทะลุ), ซ่อนเมื่อไม่ได้แปล
- ดีไซน์ minimal: การ์ดกระจกสีดำโปร่ง (~70%) มุมโค้ง, ฟอนต์ไทยบาง (IBM Plex Sans Thai / Anuphan), ต้นฉบับบรรทัดเล็กสีจาง + คำแปลบรรทัดใหญ่สีขาว, ไม่มีขอบ/ปุ่มบน overlay
- สถานะ draft → refined แสดงด้วยความต่างเพียงเล็กน้อย: คำแปล draft เป็นสีขาว 80% และมีจุด breathing สีอ่อนมุมการ์ดระหว่างรอ Agent; เมื่อ refined เข้ามาเป็นสีขาว 100% แล้วจุดหายไป (ไม่ใช้ badge ตัวหนังสือ)
- ตั้งค่า: ฟอนต์, ขนาด, ความทึบ, จำนวนบรรทัด, ตำแหน่ง, จอ (multi-monitor), ซ่อนเมื่อไม่มีเสียง
- global hotkey เปิด/ปิด overlay และ start/stop

**UI แยกหลายหน้า (ไม่กองหน้าเดียว)**
- **หน้าต่าง frameless** (`decorations: false`): ไม่มี title bar ของ Windows; ใช้ `.titlebar` ภายในแอป (แบรนด์ + ปุ่มย่อ/ขยาย/ปิด เรียกคำสั่ง Rust `window_minimize` / `window_toggle_maximize` / `window_close`, ลากได้ด้วย `data-tauri-drag-region` + permission `core:window:allow-start-dragging`)
- หน้าตั้งค่า: ปุ่มหน้าต่างเป็น `.win-controls.floating` มุมขวาบน; sidebar มี `data-tauri-drag-region` ให้ลากได้
- `control.html` — แถบภาษา + การ์ดข้อความสดแยกผู้พูด + footer รวม control (แหล่งเสียง / Overlay / เริ่ม-หยุด / ตั้งค่า)
- `settings.html` — หน้าตั้งค่าแบบ sidebar: เมนู ซับไตเติล / AI Agent (OpenRouter model + refresh) / Soniox (คีย์เสียง) / OpenRouter (คีย์ Agent); แบรนด์อยู่ใน sidebar ไม่มี header bar
- overlay เป็นหน้าต่างแยกต่างหาก ไม่มีเมนู/ปุ่ม
- ทุกหน้า (ยกเว้น overlay) สลับในหน้าต่างหลักหน้าต่างเดียว: หน้าแปลไม่มี header bar (ปุ่มตั้งค่าอยู่ใน footer), หน้าตั้งค่าใช้ sidebar
- ธีมเดียวทั้งแอป: dark glass, accent เดียว, ระยะโปร่ง ไม่มีเส้นแบ่งหนา

**Control pill / หน้าต่างควบคุม**
- หน้าต่างหลักแบบ minimal: เริ่ม/หยุด, ตัวเลือกอุปกรณ์เสียง, ภาษา, ลิงก์ไปหน้า History / Settings (คนละหน้า)

### 4.6 Storage (`storage/`)
- JSON: `%LOCALAPPDATA%\Lingora\settings.json` (font, opacity, openrouter model, audio_source) และ `keys.json` (คีย์ที่กรอกจากหน้า คีย์ API — plaintext; ถ้าไม่มีใช้ `.env`) — ไม่บันทึกประวัติ/ข้อความเซสชัน
- API key: Windows Credential Manager (หรือ `.env` สำหรับ dev) — ห้ามฝังในโค้ด/ไฟล์ที่ commit
- Log แบบ JSONL ต่อเซสชัน (ไม่เก็บเสียงเป็นค่าเริ่มต้น; ผู้ใช้เปิดบันทึกเสียงเองได้)

---

## 5. เส้นทางข้อมูลและงบเวลา

```
เสียงพูด ──► loopback capture (20–40 ms)
         ──► Soniox WS ──► partial tokens (original + translation)      ~0.3–1.0 s
         ──► final tokens ──► Segment Builder                             ทันทีที่จบวลี
         ──► Overlay แสดง draft                                          < 50 ms หลังได้ token
         ──► Agent fast lane ──► refined translation                      +0.8–2.5 s หลังจบ segment
         ──► Overlay แทน draft ด้วย refined (มี badge)
```

เป้า: ผู้ใช้เห็นคำแปลบางส่วน **ภายใน ~1 วินาที** หลังเสียงพูด และได้คำแปลเกลาภายใน **2–3 วินาที** หลังจบประโยค

---

## 6. Tech Stack ที่แนะนำ (MVP)

| ส่วน | เลือก | เหตุผล |
|---|---|---|
| ภาษา | **Rust** (edition 2021) | เบา, exe เดียว, คุม latency ได้ |
| App shell | **Tauri v2** (WebView2) | หน้าต่างบาง, transparent overlay, แยกหน้าด้วย HTML/CSS ได้สวย |
| Audio | `wasapi` crate — render endpoint + `Direction::Capture` (loopback), `autoconvert` เป็น 16 kHz mono s16le | ไม่ต้องเขียน resampler เอง (ดูคอมเมนต์ `shortcut:` ใน `audio.rs`) |
| Soniox | `tokio-tungstenite` (Authorization header, ping ทุก 5 วิ, reconnect backoff, ส่ง empty text frame ปิดสตรีม) | ตรงกับ WebSocket API ปัจจุบันของ Soniox |
| Agent | OpenRouter ผ่าน HTTP (Phase 2; ตอนนี้เก็บ model ที่เลือกใน settings แล้ว) | เปลี่ยนโมเดลได้ |
| Storage | JSON files ใน `%LOCALAPPDATA%\Lingora` (`settings.json`, `keys.json`) | ไม่มีประวัติให้เก็บ |
| UI | HTML/CSS/JS ล้วน ไม่มี build step (`withGlobalTauri: true`, invoke ผ่าน `window.__TAURI__.core.invoke`) | แก้ style ง่าย |

> หมายเหตุ: เดิมวางแผน Python (uv/PyAudioWPatch/pywebview) แต่เปลี่ยนเป็น Rust + Tauri ตามที่ตกลง — ถ้า pywebview ใช้ transparent overlay บน Windows ไม่ได้จริง จึงเลือก Tauri ที่ transparent + `set_ignore_cursor_events(true)` พร้อมใช้

---

## 7. โครงสร้างโปรเจกต์ที่เสนอ

```
lingora/
├─ .env.example                       # SONIOX_API_KEY, OPENROUTER_API_KEY
├─ docs/DESIGN.md
├─ ui/                                # หลายหน้า แยกไฟล์ ไม่มี build step
│  ├─ theme.css
│  ├─ control.html                    # หน้าแปล + start/stop + เลือกแหล่งเสียง
│  ├─ settings.html                   # ตั้งค่าแบบ sidebar: ซับไตเติล / AI Agent / คีย์ API
│  └─ overlay.html                    # ซับไตเติลลอยตัว
└─ src-tauri/
   ├─ Cargo.toml
   ├─ build.rs
   ├─ tauri.conf.json
   ├─ capabilities/default.json
   ├─ icons/icon.ico
   └─ src/
      ├─ main.rs                      # Tauri commands + state + overlay window
      ├─ settings.rs                  # .env loader, settings.json, keys.json
      ├─ audio.rs                     # WASAPI loopback + ไมโครโฟน + มิกเซอร์
      └─ soniox.rs                    # WS client, token accumulator, reconnect
```

---

## 8. แผนพัฒนาเป็นเฟส

| เฟส | สิ่งที่ได้ | เกณฑ์เสร็จ |
|---|---|---|
| **1. MVP** (เสร็จแล้ว) | loopback → Soniox realtime (zh/en → th) → overlay minimal แสดง draft + control + เลือกอุปกรณ์ + settings + auto-save | ทดสอบจริง: จับเสียงจาก Sound Blaster GS3, ได้คำแปลไทยสด และบันทึกประวัติ |
| **2. Agent** | Segment Builder, fast lane เกลาผ่าน OpenRouter, slow lane สรุป, glossary, export SRT/VTT | overlay เปลี่ยนเป็น refined ภายใน 3 วิ, Agent ล่มแล้วยังเป็น draft |
| **3. เก็บงาน + ต่อยอด** | prompt สไตล์/glossary ใน UI, global hotkey, bundle exe/ตัวติดตั้ง, วัด latency; ต่อยอด two-way/ไมค์/TTS ถ้าต้องการภายหลัง | ติดตั้ง/รันได้โดยไม่ต้องใช้ terminal, วัด latency ผ่านเป้า |

---

## 9. ความเสี่ยงและวิธีลด

| ความเสี่ยง | ผลกระทบ | วิธีลด |
|---|---|---|
| **Audio feedback loop** (เฉพาะอนาคตถ้าเปิด TTS/ไมค์) | ถอดเสียงตัวเองวนซ้ำ | v1 ไม่มี TTS จึงไม่เกิด; ถ้าอนาคตเพิ่ม TTS ให้ใช้หูฟังและพักสตรีม loopback ระหว่างเล่น |
| DRM-protected audio ถูกตัดเสียงใน loopback | บางแอปไม่มีเสียงออก | แจ้งเตือนผู้ใช้; รองรับโหมดไมค์/เสียงจากไมค์; ระบุข้อจำกัดใน README |
| Sample rate/device เปลี่ยนกลางเซสชัน | เสียงเพี้ยน/หลุด | v1 ใช้ WASAPI autoconvert เป็น 16 kHz mono; เปลี่ยนอุปกรณ์ให้กดหยุดแล้วเริ่มใหม่ (device picker ถูก disable ระหว่างแปล); อนาคตฟัง device change event |
| Soniox WS หลุด/rate limit | ขาดช่วงเสียง | reconnect backoff + resend buffer สั้น ๆ; แจ้งสถานะใน UI; อ่าน limits & quotas ของบัญชีผู้ใช้ |
| Agent ช้า/แพง/ตอบผิดรูป | ดีเลย์หรือคำแปลพัง | draft-first, timeout 3 วิ, JSON validation, circuit breaker, ทำงานต่อ segment ไม่ใช่ต่อ token |
| คำแปลสองเลนไม่ตรงกัน (draft vs refined) | ผู้ใช้สับสน | UI แสดงสถานะชัด (draft สีเทา / refined สีขาว + badge), เก็บทั้งสองเวอร์ชันใน DB |
| API key รั่ว | ค่าใช้จ่าย/ความปลอดภัย | เก็บใน Credential Manager, `.env` อยู่ใน `.gitignore`, ไม่ log key |
| ค่าใช้จ่าย Soniox + LLM สะสม | บิลบานปลาย | แสดงเวลาใช้งาน/จำนวน segment; Agent เฉพาะ segment ที่ final; ตั้งเพดาน session; เลือกโมเดลเล็กสำหรับ fast lane |

---

## 10. สถานะการตัดสินใจ

**ล็อกครบทุกข้อแล้ว (v0.2)**
- เป้าหมาย: ไทย; ต้นทางหลัก: ภาษาจีน (คลิป + ไลฟ์สด); ซับเท่านั้น
- Agent: OpenRouter — default โมเดลเร็ว/ถูก, เปลี่ยนใน Settings แล้วจำค่า
- ไม่ตั้งเพดานค่าใช้จ่าย; keys อยู่ใน `.env`
- Overlay: ล่างกึ่งกลางจอ ฟอนต์ ~30px
- ไม่เก็บประวัติเซสชัน (ตัดออกตามที่ตกลง)
- UI แยกหลายหน้า ไม่กองหน้าเดียว
