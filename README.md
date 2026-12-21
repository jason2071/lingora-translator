# Lingora

แอปแปลภาษาแบบเรียลไทม์จากเสียงของระบบบน Windows — จับเสียงที่เล่นออกลำโพง/หูฟังผ่าน WASAPI loopback ส่งให้ Soniox แปลเป็นไทยแบบสด ๆ แสดงเป็นซับไตเติลลอยตัว (บันทึกเซสชันล่าสุดในเครื่อง เปิดแอปใหม่ยังอยู่จนกว่าจะกด Clear)

Stack: Rust + Tauri v2 (WebView2) + HTML/CSS/JS ล้วน ไม่มี build step ฝั่ง UI

## เริ่มใช้งาน

1. ใส่คีย์ได้ 2 ทาง
   - **ในแอป**: ไปที่ ตั้งค่า → เมนู **คีย์ API** (sidebar ซ้าย) กรอกแล้วกดบันทึก — เก็บที่ `%LOCALAPPDATA%\Lingora\keys.json`
     - `SONIOX_API_KEY` — ใช้ `stt-rt-v6` + one-way translation
     - `OPENROUTER_API_KEY` — สำหรับ AI Agent (Phase 2)
   - หรือคัดลอก `.env.example` เป็น `.env` ที่โฟลเดอร์โปรเจกต์ (คีย์ที่บันทึกในแอปจะทับ `.env`)
2. รันจากโฟลเดอร์โปรเจกต์ (ต้องมี Rust + MSVC Build Tools + WebView2)

```powershell
make run          # โหมด dev
make build        # release exe ที่ src-tauri/target/release/lingora.exe
make test         # unit tests
```

## สร้างตัวติดตั้ง (Installer) + ไฟล์อัปเดต

ต้องมี Tauri CLI ครั้งเดียว:

```powershell
make installer-cli     # = cargo install tauri-cli --version "^2" --locked
```

 signing key สำหรับ auto-update อยู่ที่ `%USERPROFILE%\.lingora\updater.key` (อย่า commit/ทำหาย — Makefile ตั้ง `TAURI_SIGNING_PRIVATE_KEY` ให้อัตโนมัติ)

```powershell
make installer         # NSIS setup + .sig (updater artifact)
make manifest          # เขียน latest.json สำหรับ Tauri Updater
```

ผลลัพธ์ (มี WebView2 + DLL ของ sherpa-onnx/ONNX Runtime แนบในตัว):
- `src-tauri/target/release/bundle/nsis/Lingora_<version>_x64-setup.exe`
- `src-tauri/target/release/bundle/nsis/Lingora_<version>_x64-setup.exe.sig`
- `src-tauri/target/release/bundle/latest.json`

## อัปเดตเวอร์ชัน / ปล่อย Release

เวอร์ชันเก็บอยู่ที่ `src-tauri/Cargo.toml`, `Cargo.lock`, `tauri.conf.json` และตัวเลข `vX.Y.Z` ใน UI — ใช้สคริปต์แก้ให้ครบ:

```powershell
make version VERSION=0.2.0   # bump ไฟล์ทั้งหมด (ยังไม่ commit)
make installer               # build NSIS + .sig
make manifest                # latest.json
make release VERSION=0.2.0   # bump + commit + tag + push (ทำก่อน/หลัง build ก็ได้)
gh release create v0.2.0 `
  src-tauri/target/release/bundle/nsis/Lingora_0.2.0_x64-setup.exe `
  src-tauri/target/release/bundle/nsis/Lingora_0.2.0_x64-setup.exe.sig `
  src-tauri/target/release/bundle/latest.json `
  --title "Lingora v0.2.0" --notes "what's new"
```

- ในแอป: ตั้งค่า → เมนู **อัปเดต** → ตรวจสอบอัปเดต → กด "อัปเดตเป็น vX.Y.Z" (ดาวน์โหลด+ติดตั้ง+รีสตาร์ตเอง)
- endpoint ของ updater: `https://github.com/jason2071/lingora-translator/releases/latest/download/latest.json`
- MSI ถูกตัดออก เพราะ Tauri auto-update บน Windows ใช้ได้กับ NSIS เท่านั้น

หรือเรียกตรง: `node scripts/version.mjs bump 0.2.0` / `tag --push` / `release 0.2.0`

หรือใช้ cargo ตรง ๆ: `cd src-tauri; cargo run` / `cargo build --release`

3. เปิดคลิป/ไลฟ์สดให้มีเสียงออกลำโพงหรือหูฟัง แล้วกด **เริ่มแปล**

## โหมด Local (ฟรี) — ไม่ใช้ Soniox

- ไปที่ **ตั้งค่า → เอนจิน** → เลือกการ์ด `Local (ฟรี)` (สลับกับ `Soniox (คลาวด์)` ได้ตลอด มีผลเมื่อกดเริ่มแปลครั้งถัดไป)
- ไปที่ **ตั้งค่า → Local (โมเดล)** กด **โหลดโมเดล (~250MB)** ครั้งเดียว (SenseVoiceSmall + speaker embedding → `%LOCALAPPDATA%\Lingora\models\local\`)
- เปิด LM Studio โหลดโมเดล **`google/gemma-4-e4b`** (ค่าเริ่มต้น; ไทยล้วน เสถียรกว่า) และ Start Server พอร์ต **1235** (auto ได้) → กด "เชื่อมต่อ / ดึงรายการ" เลือกโมเดล (ถ้าใช้ `qwen2.5-7b-instruct` แอปจะตรวจคำแปลและลองใหม่ไม่ให้จีนหลุด)
- กดเริ่มแปลเหมือนเดิม: เสียงระบบ → Silero VAD (sherpa-onnx) → SenseVoiceSmall ASR → Speaker → แปลไทยผ่าน LM Studio → การ์ด/overlay/Agent เดิม
- ASR รันบน CPU, แปลใช้ GPU ของ LM Studio; ต้องมี LM Studio server เปิดไว้ตอนใช้โหมด Local
- Agent (สรุป/ถามตอบ) ยังใช้ OpenRouter เหมือนเดิม; ข้อความแปล + แชท Agent เก็บในเครื่องที่ `session.json` จนกว่าจะกด Clear

## หน้าในแอป

| หน้า | หน้าที่ |
|---|---|
| `control.html` | การ์ดข้อความสดแยก Speaker 1/2/3/4 พร้อมเวลา, แหล่งเสียง (เสียงระบบ / ไมโครโฟน / เสียงระบบ + ไมโครโฟน), Overlay, **Agent** (แผงแชทเลื่อนจากขวา: สรุปย้อนหลัง + ถาม-ตอบจากที่แปลแล้ว), เริ่ม/หยุด, ตั้งค่า — อยู่ใน footer ทั้งหมด |
| `settings.html` | หน้าตั้งค่าแบบ **sidebar**: **เอนจิน** (การ์ดเลือก Soniox คลาวด์ / Local ฟรี + สรุปสถานะคีย์ โมเดล LM Studio; สลับได้ตลอด), **ซับไตเติล** (ขนาด/ความทึบการ์ดซับ + ขนาดตัวอักษรแผง Agent; ค่าเริ่มต้น 14px ปรับได้ 12–24px), **Soniox (คีย์)** (คีย์เสียง + แถบสถานะว่าใช้อยู่ไหม), **Local (โมเดล)** (โหลดโมเดล ASR + LM Studio 1235 + แยกผู้พูด + แถบสถานะ), **OpenRouter (Agent)** (คีย์ + โมเดล + refresh/autocomplete รวมที่เดียว), **อัปเดต** (ตรวจสอบ + อัปเดตในแอป) |
| overlay | หน้าต่างซับไตเติลลอยตัวล่างกลางจอ (ค่าเริ่มต้นปิด กดสวิตช์ Overlay ในหน้าหลักจึงแสดง) — เปิด overlay ครั้งแรกแสดงสถานะ **รอข้อความ** ทันทีแม้ยังไม่มีข้อความ; ปิด/เปิด overlay ข้อความเดิมยังอยู่; **Speaker คนเดิมพูดต่อ จะต่อข้อความท้ายบล็อกเดิม** (ทั้งคำแปลและต้นฉบับ) แบบ **ชิดซ้ายต่อท้ายเรื่อย ๆ** ไม่จัดกลาง/ไม่จัดบรรทัดใหม่ให้กระโดด, ปกติแสดงได้สูงสุด **3 บรรทัด** และ **ขยาย overlay สูงขึ้นแล้วจำนวนบรรทัดเพิ่มตามจนเต็มพื้นที่** (เกินแล้วค่อยเลื่อนตัดด้านบน); Speaker เปลี่ยนจึงขึ้นบล็อกใหม่ และแสดงย้อนหลังได้ 2 บล็อก; **ลากการ์ดเพื่อย้ายได้ตลอด**, **ลากมุมขวาล่างเพื่อขยายได้ตลอด**, จำตำแหน่ง/ขนาดใน `settings.json` อัตโนมัติ; ปุ่มรูปตาขวาบนสำหรับ **โชว์/ซ่อนข้อความต้นฉบับ**; default ฟอนต์ 20px (ปรับแล้วจำค่าไว้) |

## ข้อมูลในเครื่อง

`%LOCALAPPDATA%\Lingora\` (ย้ายจาก `LingoraLive` เดิมอัตโนมัติ)
- `settings.json` — ค่า overlay, โมเดล OpenRouter, แหล่งเสียงที่เลือก
- `keys.json` — คีย์ที่กรอกผ่านหน้า คีย์ API (plaintext ในโฟลเดอร์ผู้ใช้; ถ้าไม่มีจะใช้จาก `.env`)
- `session.json` — ข้อความที่แปลแล้ว + ประวัติแชท Agent ของเซสชันปัจจุบัน (กู้คืนอัตโนมัติเมื่อเปิดแอปใหม่; ลบถาวรเมื่อกด **Clear** เท่านั้น)

## ข้อจำกัด v1

- กรองเสียงด้วย Silero VAD (ฝังโมเดลในแอป ไม่มีค่าใช้จ่ายเพิ่ม): ช่วงที่ไม่มีเสียงพูด (เช่นเพลงล้วน/เงียบ) จะถูกแทนด้วยความเงียบก่อนส่ง Soniox → ไม่แปลเนื้อเพลงตอนไม่มีคนพูด; ช่วงที่มีคนพูด+BGM เบา ๆ ส่งเสียงเต็มเหมือนเดิม; เพลงร้องดัง ๆ ตอนไม่มีคนพูดอาจยังถูก VAD เข้าใจว่าเป็นเสียงพูดได้
- one-way เป็นไทย, language hints จีน + อังกฤษ
- การ์ดข้อความแบ่งย่อหน้าถี่ขึ้น: Soniox `<end>` + endpoint เร่ง (`endpoint_latency_adjustment_level: 2`, `endpoint_sensitivity: 0.3`, `max_endpoint_delay_ms: 1200`) + เพดานการ์ด ~80 ตัวอักษรต้นฉบับ/~220 คำแปล; Local ตัด chunk ทุก ~5.0 วิ (overlap 0.30 วิ) หรือเงียบ ~480 ms + จับคู่ speaker แบบผ่อนปรนสำหรับ chunk สั้น/มีเสียงรบกวน
- **ผู้พูดคนเดียวกันต่อเนื่อง = การ์ดเดิม**: แต่ละย่อหน้า (Line) แสดงเป็นบล็อกคั่นเส้นบาง ๆ ในการ์ดเดียว; ขึ้นการ์ดใหม่เฉพาะเมื่อเปลี่ยนผู้พูด (หรือผู้พูดเดิมกลับมาหลังคนอื่น); หน้าจอแสดงทุกบรรทัดของเซสชัน (ไม่ตัดทิ้ง; ไม่ตัดข้อความในบรรทัด)
- **เซสชันถาวรจนกว่าจะกด Clear**: ปิด/เปิดแอปใหม่ ข้อความแปลและแชท Agent ยังอยู่เหมือนเดิม (บันทึกที่ `%LOCALAPPDATA%\Lingora\session.json` ทุกครั้งที่มีบรรทัดใหม่/คำแปล/แชท تغییر); กดเริ่ม/หยุดแปลซ้ำไม่ล้างข้อความ — จะลบเมื่อกดปุ่ม **Clear** (ถังขยะใน footer) เท่านั้น: หยุดแปล + ล้างข้อความบนจอ + ล้างแชท Agent + ลบ `session.json` + เริ่ม session ใหม่ (คำตอบ Agent ที่ค้างอยู่ของเซสชันเก่าจะถูกทิ้ง)
- OpenRouter ใช้เฉพาะแผง **Agent** (สรุปย้อนหลัง + ถามตอบจากเนื้อหาที่แปลแล้ว) — ไม่ได้ใช้เกลาคำแปล; ข้อมูลส่งเฉพาะตอนกดถาม/สรุป; บทที่ส่งให้ Agent เก็บย้อนหลังได้ถึง ~160,000 ตัวอักษรท้ายสุด (ไม่ตัดแค่ 400 บรรทัดเหมือนหน้าจอ); prompt สรุปสั่งให้ครอบคลุมทุกประเด็นเรียงตามเวลา ไม่จำกัด 3–6 ข้อ
- แผง Agent: กดปุ่ม **Agent** ใน footer → เลื่อนออกจากขวา พิมพ์ถามเหมือนแชท หรือกด "สรุปย้อนหลัง"; ใช้โมเดลจาก ตั้งค่า → OpenRouter (ค่าเริ่มต้น `google/gemini-3.1-flash-lite`); ขนาดตัวอักษรค่าเริ่มต้น 14px ปรับได้ที่ ตั้งค่า → ซับไตเติล → แผง Agent (12–24px); บทสนทนา Agent เก็บใน `session.json` และกู้คืนเมื่อเปิดแอปใหม่ — จะล้างเมื่อกด Clear เท่านั้น
- ตำแหน่งเลื่อนอ่านข้อความถูกจำไว้เมื่อสลับหน้าไปตั้งค่าแล้วกลับมา (ถ้าอยู่ล่างสุดจะตามข้อความใหม่ต่อ; ถ้าเลื่อนขึ้นไปอ่านย้อนหลังจะค้างที่ตำแหน่งเดิม)
- **หน้าต่างเดียว**: เปิดแอปซ้ำไม่ได้ (`tauri-plugin-single-instance`) — ถ้ารัน exe ซ้ำจะโฟกัสหน้าต่างเดิมแทนการเปิดหน้าต่างใหม่; ภายในมีแค่หน้าต่างหลักกับ overlay เท่านั้น
- **หน้าต่างเดียว แบบ frameless (ไม่มี title bar ของ Windows)**: ค่าเริ่มต้นขนาด **920×740**, ปรับขนาดได้ (ต่ำสุด 460×460); ใช้แถบไตเติลของแอปเอง (แบรนด์ + ปุ่มย่อ/ขยาย/ปิด มุมขวาบน, ลากหน้าต่างได้) กลืนเป็นเนื้อเดียวกับธีม; หน้าแปลมีแถบภาษา + การ์ดข้อความ (กว้างสุด 760px) และ footer แบ่ง 3 โซน: ซ้าย = แหล่งเสียง + Overlay, กลาง = ปุ่มเริ่ม/หยุด (อยู่กึ่งกลางจริง), ขวา = Agent + ตั้งค่า + เส้นคั่น + Clear สีแดง (กันกดพลาด рядомปุ่มหลัก); หน้าตั้งค่าเป็น sidebar + ปุ่มหน้าต่างลอยมุมขวาบน; มีแค่ overlay ที่เป็นหน้าต่างแยก
- กดหยุดแปล ข้อความค้างบนหน้าจอ; กดเริ่มแปลใหม่จะแปลต่อและ append ต่อจากข้อความเดิม (ไม่ล้าง); ใช้ปุ่ม **Clear** (ถังขยะ) เพื่อล้างข้อความทั้งหมดและเริ่ม session ใหม่
- overlay อยู่ล่างกลางจอตายตัว ยังลากย้ายไม่ได้; เปิด/ปิดด้วยปุ่มไอคอน Overlay ใน footer หน้าหลัก (ชี้แล้วมี tooltip)
- แหล่งเสียงมี 3 โหมด: เสียงระบบ (default output loopback), ไมโครโฟน (default mic), เสียงระบบ + ไมโครโฟน (มิกซ์เป็น 16 kHz mono) — ยังเลือกอุปกรณ์รายตัวไม่ได้ ใช้ค่า default ของ Windows
- แอปแสดงข้อความ/ซับเท่านั้น ไม่มีเสียงออก
- ใช้ WASAPI autoconvert เป็น 16 kHz mono s16le (ถ้าไดรเวอร์บางตัวไม่รับ จะขึ้นข้อความ error)
- ต้องมีเสียงเล่นออกอุปกรณ์ที่เลือก; แอปที่ป้องกัน DRM อาจไม่มีเสียงใน loopback

## ทดสอบ

```powershell
cd src-tauri
cargo test
```
