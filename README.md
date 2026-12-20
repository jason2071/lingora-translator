# Lingora

แอปแปลภาษาแบบเรียลไทม์จากเสียงของระบบบน Windows — จับเสียงที่เล่นออกลำโพง/หูฟังผ่าน WASAPI loopback ส่งให้ Soniox แปลเป็นไทยแบบสด ๆ แสดงเป็นซับไตเติลลอยตัว (ไม่บันทึกประวัติ)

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

ผลลัพธ์ (มี WebView2 + DirectML.dll แนบในตัว):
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

## หน้าในแอป

| หน้า | หน้าที่ |
|---|---|
| `control.html` | การ์ดข้อความสดแยก Speaker 1/2/3/4 พร้อมเวลา, แหล่งเสียง (เสียงระบบ / ไมโครโฟน / เสียงระบบ + ไมโครโฟน), Overlay, **Agent** (แผงแชทเลื่อนจากขวา: สรุปย้อนหลัง + ถาม-ตอบจากที่แปลแล้ว), เริ่ม/หยุด, ตั้งค่า — อยู่ใน footer ทั้งหมด |
| `settings.html` | หน้าตั้งค่าแบบ **sidebar**: **ซับไตเติล** (ขนาด/ความทึบ), **Soniox** (คีย์เสียง), **OpenRouter** (คีย์ + โมเดลที่แผง Agent ใช้ + refresh/autocomplete รวมที่เดียว), **อัปเดต** (ตรวจสอบ + อัปเดตในแอป) |
| overlay | หน้าต่างซับไตเติลลอยตัวล่างกลางจอ (ค่าเริ่มต้นปิด กดสวิตช์ Overlay ในหน้าหลักจึงแสดง) คลิกทะลุ |

## ข้อมูลในเครื่อง

`%LOCALAPPDATA%\Lingora\` (ย้ายจาก `LingoraLive` เดิมอัตโนมัติ)
- `settings.json` — ค่า overlay, โมเดล OpenRouter, แหล่งเสียงที่เลือก
- `keys.json` — คีย์ที่กรอกผ่านหน้า คีย์ API (plaintext ในโฟลเดอร์ผู้ใช้; ถ้าไม่มีจะใช้จาก `.env`)
- ไม่มีการเก็บประวัติ/บันทึกข้อความเซสชันลงไฟล์

## ข้อจำกัด v1

- กรองเสียงด้วย Silero VAD (ฝังโมเดลในแอป ไม่มีค่าใช้จ่ายเพิ่ม): ช่วงที่ไม่มีเสียงพูด (เช่นเพลงล้วน/เงียบ) จะถูกแทนด้วยความเงียบก่อนส่ง Soniox → ไม่แปลเนื้อเพลงตอนไม่มีคนพูด; ช่วงที่มีคนพูด+BGM เบา ๆ ส่งเสียงเต็มเหมือนเดิม; เพลงร้องดัง ๆ ตอนไม่มีคนพูดอาจยังถูก VAD เข้าใจว่าเป็นเสียงพูดได้
- one-way เป็นไทย, language hints จีน + อังกฤษ
- การ์ดข้อความแบ่งใหม่เมื่อ Soniox ส่ง `<end>` (จบประโยค) หรือเมื่อการ์ดยาวเกิน ~100 ตัวอักษรต้นฉบับ/~280 ตัวอักษรคำแปล → คนเดียวพูดยาว ๆ จะได้หลายการ์ด อ่านง่าย; หน้าจอแสดง 400 การ์ดล่าสุด (ตัดข้อความต้นการ์ดทิ้งไม่ได้ — ไม่มีการตัดข้อความภายในบรรทัดแล้ว); เซสชันที่ยาวเกิน 400 การ์ดจะไม่แสดงการ์ดเก่าในหน้าจอ แต่ยังอยู่ในหน่วยความจำเซสชันให้ Agent ใช้
- OpenRouter ใช้เฉพาะแผง **Agent** (สรุปย้อนหลัง + ถามตอบจากเนื้อหาที่แปลแล้ว) — ไม่ได้ใช้เกลาคำแปล; **แยกตามเซสชัน**: เริ่มแปลใหม่จะล้างข้อความและประวัติแชท Agent ของเซสชันก่อน (คำตอบที่ค้างอยู่จะไม่ถูกนำมาใส่เซสชันใหม่); ไม่เก็บประวัติ/แชทลงไฟล์ ข้อมูลส่งเฉพาะตอนกดถาม/สรุป (ตัดบทที่ยาวเกิน ~40,000 ตัวอักษรท้ายสุด)
- แผง Agent: กดปุ่ม **Agent** ใน footer → เลื่อนออกจากขวา พิมพ์ถามเหมือนแชท หรือกด "สรุปย้อนหลัง"; ใช้โมเดลจาก ตั้งค่า → OpenRouter (ค่าเริ่มต้น `google/gemini-3.1-flash-lite`); บทสนทนา Agent ยังอยู่เมื่อปิด/เปิดแผงหรือสลับไปหน้าตั้งค่าแล้วกลับมา (จำผ่าน sessionStorage แยกตามเซสชัน) — จะล้างเมื่อเริ่มแปลเซสชันใหม่เท่านั้น
- ตำแหน่งเลื่อนอ่านข้อความถูกจำไว้เมื่อสลับหน้าไปตั้งค่าแล้วกลับมา (ถ้าอยู่ล่างสุดจะตามข้อความใหม่ต่อ; ถ้าเลื่อนขึ้นไปอ่านย้อนหลังจะค้างที่ตำแหน่งเดิม)
- **หน้าต่างเดียว**: เปิดแอปซ้ำไม่ได้ (`tauri-plugin-single-instance`) — ถ้ารัน exe ซ้ำจะโฟกัสหน้าต่างเดิมแทนการเปิดหน้าต่างใหม่; ภายในมีแค่หน้าต่างหลักกับ overlay เท่านั้น
- **หน้าต่างเดียว แบบ frameless (ไม่มี title bar ของ Windows)**: ใช้แถบไตเติลของแอปเอง (แบรนด์ + ปุ่มย่อ/ขยาย/ปิด มุมขวาบน, ลากหน้าต่างได้) กลืนเป็นเนื้อเดียวกับธีม; หน้าแปลมีแถบภาษา + การ์ดข้อความ และการ์ดควบคุมทั้งหมด (แหล่งเสียง / Overlay / เริ่ม-หยุด / ตั้งค่า) อยู่ใน footer; หน้าตั้งค่าเป็น sidebar + ปุ่มหน้าต่างลอยมุมขวาบน; มีแค่ overlay ที่เป็นหน้าต่างแยก
- กดหยุดแปล ข้อความล่าสุดค้างบนหน้าจอให้อ่าน; จะล้างเมื่อกดเริ่มแปลใหม่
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
