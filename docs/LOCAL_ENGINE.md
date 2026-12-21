# Lingora — โหมด Local (ฟรี) สำหรับ Windows 11 + RTX 4070

> สถานะ: **implemented** (v0.2.0) — โหมด Local เพิ่มไว้ข้าง Soniox เดิม; installer แนบ `sherpa-onnx-c-api.dll`, `sherpa-onnx-cxx-api.dll`, `onnxruntime.dll`, `onnxruntime_providers_shared.dll` ไว้ข้าง exe (`bundle.resources`)
> หมายเหตุตอนทำจริง: เปลี่ยน VAD จาก crate `silero`/`ort` มาใช้ `sherpa-onnx::VoiceActivityDetector` (Silero VAD model เดิมฝังใน `src-tauri/models/silero_vad.onnx`) เพราะ ONNX Runtime ของ `sherpa-onnx` ชนกับ `ort` (คนละ API version — System32/onnxruntime.dll 1.17.1 ด้วย); ตอนนี้ใช้ ONNX Runtime เดียวกันทั้ง VAD/ASR/Speaker
> โมเดล: SenseVoiceSmall int8 (~239MB, HuggingFace), CAM++ speaker embedding (~28MB, GitHub sherpa-onnx) ดาวน์โหลดผ่านปุ่มในหน้าตั้งค่า; แปลผ่าน LM Studio `http://127.0.0.1:1235/v1` (auto) ด้วย `google/gemma-4-e4b` (`reasoning_effort: "none"`) — Qwen2.5-7B-Instruct มักหลุดภาษาจีน/แปลไม่ครบ จึงเปลี่ยนค่าเริ่มต้น (settings เดิมที่ยังเป็น qwen จะ migrate อัตโนมัติ); ทุกคำแปลตรวจว่าต้องเป็นไทยและไม่มีอักษร CJK/Kana/Hangul ไม่งั้นลองใหม่สูงสุด 3 ครั้ง
> ทดสอบ: fixture TTS wav ผ่าน ASR→Speaker→LM Studio แปลไทยได้จริง (env-gated test); เส้นทาง VAD แยก unit test; ยังไม่ได้วัดกับไลฟ์จริง/เสียงหลายคนจริง
> เป้าหมาย: เพิ่ม **เอนจินที่ 2** ทำงานในเครื่อง 100% ฟรี ไม่ใช้ Soniox — โดยไม่แก้/ไม่กระทบโหมด Soniox เดิม

## 0. ข้อสรุปที่ล็อกแล้ว

| หัวข้อ | ข้อสรุป |
|---|---|
| เครื่องเป้าหมาย | Windows 11 x64 + RTX 4070 12GB |
| เอนจิน | เพิ่มโหมด `local` ไว้ข้าง `soniox` (เลือกในหน้าตั้งค่า) — Soniox เดิมไม่แตะ |
| เอาต์พุต | แปลงเป็นไทยเรียลไทม์เหมือนเดิม: การ์ดข้อความ + Speaker + overlay + Agent |
| ยอมรับ | latency +1–3 วิ, คุณภาพไทยต่ำกว่า Soniox |
| การใช้งาน | ดูไลฟ์ยาว ๆ ได้ไม่จำกัด (ไม่มีค่า API) |
| ASR | **SenseVoiceSmall** (sherpa-onnx, ONNX int8 ~230MB) — ดี+เบาสุดที่รองรับจีน/อังกฤษ |
| แยกผู้พูด | ต้องมี — sherpa-onnx speaker embedding + clustering (Speaker 1..N) |
| แปล | **LM Studio** (OpenAI-compatible local server) + โมเดลค่าเริ่มต้น: **Gemma 4 E4B (`google/gemma-4-e4b`, reasoning ปิด)** (~6.3GB); ตัวสำรอง: Qwen2.5-7B-Instruct (มักหลุดจีน) / Qwen3-8B (ปิด thinking) / Gemma 4 12B |
| Agent (สรุป/ถามตอบ) | คงใช้ **OpenRouter** ตามเดิม (ไม่เกี่ยวกับ Soniox) |
| โหลดโมเดล | ASR/แยกผู้พูดโหลดผ่านปุ่มในแอป (เก็บ `%LOCALAPPDATA%\Lingora\models\local`); LLM จัดการใน LM Studio |

## 1. สถาปัตยกรรม

```
[WASAPI loopback / mic / both] (เดิม)
        │ PCM 16k mono s16le
        ▼
[Silero VAD gate] (เดิม + ส่ง speech flag)
        │ speech-only chunks + จุดเริ่ม/หยุดพูด
        ▼
[Chunker]  ── ตัด chunk 2.0 วิ (overlap 0.3 วิ) / จบเมื่อ VAD หยุด / ไม่เกิน 4 วิ
        ▼
[ASR worker: SenseVoiceSmall (sherpa-onnx)]
        │ ข้อความ + ภาษา (zh/en) + punctuation
        ▼
[Dedup overlap] ── ตัดคำซ้ำหัว chunk ด้วย suffix/prefix matching
        ▼
[Diarizer] ── speaker embedding + centroid cosine (สร้าง/คง Speaker 1..N)
        ▼
[Segmenter] ── รวมเป็น Line (speaker, ts, original) แบ่งการ์ดตาม speaker/ความยาว
        ▼
[Translator worker: LM Studio /v1/chat/completions] ── คิวเรียงลำดับ, streaming หรือรอจบ
        │ translation (ไทย)
        ▼
[State: live.lines] ──► การ์ดข้อความ / overlay / Agent (OpenRouter) เดิมทั้งหมด
```

### 1.1 Audio + VAD
- ใช้ `audio.rs` เดิม (3 โหมดแหล่งเสียง) และ `vad.rs` เดิม
- ปรับ VAD ให้ส่ง `speech: bool` ต่อ chunk (ตอนนี้ส่งเฉพาะ PCM/zeros) — โหมด Soniox แค่มองข้าม flag
- เฉพาะเสียงพูดถูกส่งเข้า ASR (เสียงเพลงล้วน = เงียบ → ไม่เข้า ASR → ไม่แปลเนื้อเพลง)
- คิวแบบ bounded (drop-oldest เมื่อ ASR/LLM ช้า) เพื่อคุม latency และหน่วยความจำตอนไลฟ์ยาว

### 1.2 ASR — SenseVoiceSmall
- ไฟล์: `model.int8.onnx` (~230MB) + `tokens.txt` (sherpa-onnx release ของ SenseVoiceSmall)
- Wan: 2.0 วิ (overlap 0.3 วิ), ส่งเป็น 16k f32
- ทำงานบน ONNX Runtime: ใช้ CUDA EP ถ้ามี ไม่งั้น CPU (SenseVoiceSmall เร็วพอ) — ไม่บล็อก LM Studio GPU
- ได้ `original` + ภาษา; เก็บ partial ล่าสุดไว้โชว์เป็นการ์ด draft (ต้นฉบับ ยังไม่มีคำแปล) ระหว่างรอ
- Chunking:
  - ขณะมีเสียงพูด: ทุก 2.0 วิ ตัด chunk ที่ยังไม่ final (มี 0.3 วิท้ายทับกับ chunk ถัดไป) → ส่ง ASR → finalize ข้อความ
  - VAD หยุดพูด (hangover เดิม 450ms) → flush chunk สุดท้ายทันที
  - เพดาน chunk 4 วิ กันการ์ดยาว/หน่วงเกิน
- Dedup: ตัด overlap ของข้อความด้วยการเทียบ suffix ของข้อความที่ commit แล้ว กับ prefix ของ hypothesis ใหม่ (normalize ช่องว่าง/เครื่องหมาย)

### 1.3 แยกผู้พูด (Diarizer)
- ใช้ sherpa-onnx speaker embedding model (เช่น 3D-Speaker/WeSpeaker 16k ONNX ~20–30MB)
- ต่อ chunk ที่ final: สกัด embedding → cosine กับ centroid ของแต่ละ Speaker
  - ≥ threshold (~0.6): assign Speaker เดิม + อัปเดต centroid แบบ running mean
  - ต่ำกว่า: สร้าง Speaker ใหม่ (สูงสุด 15)
- กันเหนียว: ถ้าคะแนนใกล้เส้น超過/chunk สั้นเกิน (<0.6 วิ) → คง Speaker ล่าสุด
- ข้อจำกัดที่ยอมรับ: สลับผู้พูดกลาง chunk 2 วิ อาจหลุด; เพลงร้อง/เสียงรบกวนทำให้ embedding เพี้ยน
- ตั้งค่าเปิด/ปิด "แยกผู้พูด" ได้ (ปิด = ทุกอย่าง Speaker 1)

### 1.4 แปล — LM Studio
- ผู้ใช้เปิด LM Studio → โหลดโมเดล → Developer → Start server พอร์ต **1235** → `http://127.0.0.1:1235/v1`
- แอปเรียก `GET /v1/models` เพื่อดึง model id (ปุ่ม refresh เหมือน OpenRouter) และ `POST /v1/chat/completions`
- แปลงเป็น **คิวเดี่ยว (concurrency 1)** เรียงตามลำดับ segment; รองรับ streaming SSE (อย่างน้อย non-stream ก็พอ v1)
- Prompt:
  - system: แปลงข้อความจีน/อังกฤษ → ไทยเป็นธรรมชาติ กระชับ เหมาะกับซับ; รักษาชื่อ/ตัวเลข/คำทับศัพท์; ส่งเฉพาะคำแปล ห้ามอธิบาย
  - context: 4–6 คู่ ก่อนหน้า (ต้นฉบับ+คำแปล) เพื่อความต่อเนื่อง; ไม่ส่งทั้งเซสชัน
  - `temperature` ต่ำ (~0.2), `max_tokens` จำกัดตามความยาว segment (~1.5x)
- Partial: v1 แปลเฉพาะ segment ที่ final (การ์ดโชว์ต้นฉบับก่อน → คำแปลตามมา); ถ้า streaming ทำได้จะอัปเดตคำแปลทีละคำ
- Error: LM Studio ปิด/โมเดลหลุด → การ์ดยังมีต้นฉบับ + ข้อความสถานะ; retry segment ถัดไป; ไม่ทำให้ stream ตาย

### 1.5 Agent (สรุป/ถามตอบ)
- คงใช้ OpenRouter/โมเดลเดิม — อ่าน `live.lines` เหมือนโหมด Soniox
- แชทแยกตามเซสชัน: เก็บใน `session.json` จนกว่าจะกด Clear
- ถ้าไม่ใส่คีย์ OpenRouter: ดูได้/แปลได้ครบ แค่กด Agent จะขึ้นข้อความให้ไปตั้งค่า

## 2. หน้าตา/การตั้งค่า (เพิ่มเท่านั้น)

- หน้าตั้งค่า sidebar แยก **เอนจิน** (การ์ดเลือก `Soniox (คลาวด์)` / `Local (ฟรี)` — ค่าเริ่มต้นเป็น Soniox; สรุปสถานะคีย์, โมเดล ASR/Speaker, LM Studio) ออกจากหน้า **Local (โมเดล)**:
  - ในหน้า Local/Soniox มีแถบสถานะบอกว่ากำลังใช้เอนจินนี้อยู่หรือไม่ + ปุ่มไปหน้าเอนจิน
  - **สถานะโมเดล ASR**: ยังไม่โหลด / พร้อมใช้ + ปุ่ม **ดาวน์โหลดโมเดล** (SenseVoiceSmall + speaker embedding) พร้อม progress
  - **LM Studio**: URL (`http://127.0.0.1:1235/v1` — ตั้งค่าได้), ปุ่ม refresh ดึงรายการโมเดล, เลือกโมเดล, ปุ่มทดสอบเชื่อมต่อ
  - สวิตช์ "แยกผู้พูด (Speaker)"
- หน้าแปล/overlay/การ์ด/Agent: ใช้ UI เดิมทั้งหมด; ถ้าเลือก Local แล้วยังไม่พร้อม กดเริ่มแปลจะขึ้นข้อความบอกว่าต้องทำอะไรต่อ
- ข้อมูลที่เก็บ: `settings.json` เพิ่ม `engine`, `local_base_url`, `local_model`, `local_diarize`; โมเดลอยู่ `%LOCALAPPDATA%\Lingora\models\local\`

## 3. โมเดล/ขนาด/ทรัพยากร

| ส่วน | โมเดล | ขนาดโหลด | หน่วยความจำ |
|---|---|---|---|
| VAD | Silero VAD (มีในแอปแล้ว) | ~2MB | CPU |
| ASR | SenseVoiceSmall ONNX int8 | ~230MB | ~0.3–1.5GB (CPU/CUDA) |
| แยกผู้พูด | WeSpeaker/3D-Speaker embedding ONNX | ~20–30MB | ~0.1–0.3GB |
| แปล | Gemma 4 E4B (LM Studio, reasoning off) | ~6.3GB | ~7–8GB + context |
| Agent | OpenRouter (เหมือนเดิม) | — | — |

- รวมดิสก์ที่แอปโหลดเอง ~260MB + โมเดลใน LM Studio ~6.3GB
- VRAM รวม ~8–9GB / 12GB (เผื่อ headroom)
- ตัวเลือก모เดลแปล: Gemma 4 E4B (เบา/เร็ว ที่มีอยู่), Qwen3-8B (ปิด thinking), Gemma 4 12B (ไทยดีกว่าแต่กิน VRAM/ช้า)

## 4. Latency คาดหวัง

| ขั้น | เวลา |
|---|---|
| chunk ASR (2 วิ + overlap) | ~0.3–0.8 วิ หลังจบ chunk |
| แปล segment (Gemma 4 E4B, reasoning off บน 4070) | ~0.2–0.6 วิ |
| รวม: จบประโยค → คำแปลขึ้น | **~1–3 วิ** |
| แสดงต้นฉบับระหว่างพูด | หลังประมวลผล chunk แรก ~0.3–1 วิ |

## 5. โครงสร้างโค้ดที่จะเพิ่ม (ไม่แตะ Soniox)

```
src-tauri/src/
  local/
    mod.rs        # เริ่ม/หยุด pipeline local, คิว, state เดียวกับ Live
    chunker.rs    # ตัด chunk + overlap + dedup ข้อความ
    asr.rs        # sherpa-onnx SenseVoiceSmall
    diarize.rs    # embedding + clustering
    translate.rs  # LM Studio client (models/chat completions)
    models.rs     # path, download progress, checksum
  vad.rs          # + speech flag (ใช้ร่วม)
  main.rs         # settings เพิ่ม fields, command Start แยก engine, commands Local models
ui/settings.html  # เพิ่มเมนู Local (ฟรี)
ui/control.html   # error/status ถ้า local ยังไม่พร้อม (ไม่เปลี่ยน layout)
```
- `Running` ใน main.rs รองรับ handle ของ local threads/tasks เพิ่ม
- ใช้ `Line` model เดิม (`speaker`, `ts`, `original`, `translation`) → UI/overlay/Agent ไม่ต้องแก้_LOGIC

## 6. ความเสี่ยง/ข้อจำกัด

- BGM ดัง/เสียงร้อง: SenseVoice/ASR อาจถอดเนื้อเพลงหรือ hallucinate → พึ่ง VAD + ตรวจสัดส่วนเสียงพูด
- คุณภาพไทย: ทดสอบ Qwen2.5-7B แล้วหลุดจีน/แปลไม่ครบหลายประโยค → ใช้ Gemma 4 E4B (reasoning off) เป็นค่าเริ่มต้น + ตรวจผลและ retry; ถ้ายังไม่พอเปลี่ยนเป็น Gemma 4 12B
- สลับผู้พูดเร็ว/ผู้พูดเสียงคล้ายกัน: diarization อาจสลับ speaker
- LM Studio ปิด/โมเดลหลุด: ต้องแสดงสถานะชัด ไม่ค้าง
- sherpa-onnx + ONNX Runtime GPU DLL: ต้องแพ็ก/ดาวน์โหลด runtime ให้ถูก (fallback CPU)
- ไลฟ์ยาว: คิวต้อง bounded; เซสชันเก็บใน `session.json` (ในเครื่อง) จนกด Clear; Agent ส่งบทได้สูงสุด ~160,000 ตัวอักษรท้ายสุด

## 7. แผนทำ (หลังอนุมัติ)

1. Settings model + หน้าตั้งค่า Local + model downloader (SenseVoice + speaker embedding)
2. Chunker + ASR worker → การ์ดต้นฉบับ + Speaker (ยังไม่แปล)
3. LM Studio client + แปล segment + streaming/fallback
4. แยกผู้พูดจริง, status/error, ปุ่มทดสอบ, agent ใช้ได้เหมือนเดิม
5. ทดสอบไลฟ์จีนยาว: latency, VRAM, ความแม่น, การ์ด/overlay/Agent
