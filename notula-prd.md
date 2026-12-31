# Notula — Product Requirements Document (PRD)

**Notula** adalah aplikasi desktop ringan berbasis **Rust + Tauri v2** untuk merekam rapat (online maupun tatap muka) secara lokal tanpa bot, mentranskripsi suara ke teks secara offline, dan menyusun notulensi yang rapi, ringkas, dan siap dibagikan.

---

## 1. Problem Statement & Value Proposition

### Masalah Nyata
- **Bot rapat mengganggu:** Layanan seperti Fireflies/Otter memasukkan bot ke Google Meet/Zoom yang sering membuat klien atau peserta canggung.
- **Privasi & biaya:** Audio rapat internal/rahasia di-upload ke server pihak ketiga dan memerlukan langganan bulanan mahal.
- **Transkrip mentah susah dibaca:** Rekaman biasa hanya menghasilkan audio panjang atau teks tembok tanpa pemisahan pembicara dan tanpa daftar tugas yang jelas.

### Solusi Notula
- **Tanpa Bot (No-Bot Recording):** Merekam langsung 2 jalur audio di Windows (**Mic** untuk suara pengguna + **WASAPI Loopback** untuk suara peserta rapat).
- **100% Transkripsi Lokal:** Memakai `whisper-rs` (`whisper.cpp`) secara offline — gratis, tanpa limit, akurat untuk Bahasa Indonesia & campur Inggris (*Indoglish*).
- **Hybrid Summarizer + Anti-Limit:** Mendukung **Ollama lokal** (100% offline, 0 limit) maupun **BYOK Cloud API** (Gemini, Groq, OpenRouter, OpenAI) dengan **Auto-Fallback Chain** dan **Map-Reduce Chunking** untuk rapat panjang.
- **Antarmuka Tenang & Bebas "AI Slop":** Terasa seperti buku catatan modern (seperti Bear / Notion / Granola), bukan dashboard AI penuh gradasi neon atau tombol berlebihan.

---

## 2. Target Pengguna
- Product Manager, Engineer, Konsultan, Freelancer, Mahasiswa, dan Admin yang rutin mengikuti rapat 30–120 menit dan membutuhkan notulensi + daftar *Action Items* dalam hitungan detik setelah rapat selesai.

---

## 3. Ruang Lingkup Fitur (MVP — v1.0)

### 3.1 Perekaman Audio (`qc-audio`)
- **Dual-Channel Capture (Windows):**
  - Channel A: Input Microphone (`Anda`).
  - Channel B: System Audio via WASAPI Loopback (`Peserta Lain`).
  - Mode pilihan: **Rapat Online (Mic + Audio PC)** atau **Tatap Muka (Mic Saja)**.
- **Voice Activity Detection (VAD):** Memotong jeda hening panjang otomatis sebelum masuk ke Whisper agar transkripsi lebih cepat dan tidak halusinasi.
- **Tombol Tandai Momen (`Ctrl + Shift + M`):** Saat rapat berjalan, pengguna bisa menekan shortcut atau klik 1 tombol untuk menandai timestamp penting. Momen ini mendapat prioritas tinggi saat dirangkum.
- **Mini Floating Bar:** Saat jendela utama diminimize, tampil bar kecil tipis di tepi layar (indikator rekam, durasi, tombol Tandai, tombol Stop) agar tidak menutupi slide presentasi.

### 3.2 Transkripsi Lokal (`qc-transcribe`)
- Menggunakan `whisper-rs` dengan pilihan model sesuai spek PC:
  - `base` / `small` (~150–460 MB): cepat di laptop CPU biasa.
  - `medium` / `large-v3-turbo`: akurasi maksimal untuk istilah teknis & Bahasa Indonesia campur Inggris (akselerasi GPU Vulkan/CUDA jika tersedia).
- **Auto Speaker Labeling:** Berdasarkan perbandingan amplitudo Channel A (Mic) vs Channel B (Loopback), setiap segmen otomatis diberi label **`Anda`** atau **`Peserta Lain`**.
- **Simpan Aman Sebelum Ringkas:** Transkrip mentah langsung disimpan ke SQLite (`rusqlite` + FTS5) sebelum memanggil LLM, sehingga data rapat **tidak pernah hilang** walau internet mati atau API limit.

### 3.3 Penyusunan Notulensi & Manajemen Limit (`qc-summarize`)
- **Output Terstruktur & Dapat Diedit:**
  1. **Ringkasan Singkat** (2–4 kalimat padat).
  2. **Keputusan Utama** (bullet point jelas).
  3. **Action Items / Tindak Lanjut** (checklist interaktif: tugas, PIC, tenggat).
  4. **Momen yang Ditandai** (kutipan di sekitar timestamp *bookmark*).
- **Strategi Anti-Limit (Rate Limit 429 / Quota Habis):**
  1. **Auto-Fallback Chain:** Pengguna dapat menyusun prioritas (contoh: `1. Gemini` → `2. Groq` → `3. Ollama Lokal`). Jika penyedia #1 mengembalikan HTTP `429` atau error jaringan, aplikasi otomatis beralih ke penyedia berikutnya.
  2. **Map-Reduce Chunking:** Transkrip rapat panjang (> 20 menit) dipecah per segmen, dirangkum bertahap dengan jeda *exponential backoff*, lalu disatukan agar tidak menabrak batas token.
  3. **Tombol Darurat "Salin Transkrip + Prompt":** Jika semua API limit dan PC tidak menjalankan Ollama, 1 klik menyalin transkrip + prompt siap tempel ke chat web gratis.
- **Penyimpanan API Key Aman:** Disimpan terenkripsi melalui **Windows Credential Manager** (`keyring` crate), bukan plain text.

### 3.4 Pencarian & Export
- **Pencarian Instan:** Full-text search di seluruh notulensi & transkrip lama menggunakan SQLite FTS5.
- **Export 1 Klik:**
  - **Salin untuk WhatsApp / Slack** (format teks rapi dengan `*bold*` dan checklist).
  - **Export Markdown (`.md`)** (kompatibel langsung dengan Obsidian/Notion).
  - **Export PDF / Word (`.docx`)**.
- **Opsi Privasi:** Pilihan otomatis hapus file audio `.wav` mentah setelah transkripsi selesai (hanya menyimpan teks).

---

## 4. UI / UX Preferences (Anti-AI-Slop Design System)

Agar aplikasi terasa matang, tenang, dan profesional:
1. **Palet Warna Tenang:**
   - Mengikuti tema OS (Light / Dark) dengan warna permukaan netral, batas garis halus `1px`, dan kontras teks tinggi.
   - **Larangan keras:** Tidak ada gradasi ungu-pink neon, tidak ada ikon kilau/sparkle (`✨`) berlebihan, tidak ada istilah gimmicky (*"AI Magic!"*), dan tidak ada grafik statistik palsu.
   - Gunakan maksimal **1 warna aksen fungsional** (merah hangat hanya untuk status aktif merekam, aksen utama bersih untuk tombol aksi primer).
2. **Tipografi Editorial:**
   - Fokus pada keterbacaan seperti dokumen catatan (`14px` body, line-height lega `1.6`, lebar baca nyaman, hierarki judul jelas).
3. **Layout 2 Kolom Sederhana:**
   - **Sidebar Kiri (220px):** Tombol `+ Rekam Baru`, kolom cari, dan daftar rapat terbaru yang bersih.
   - **Kanvas Utama:** Header judul rapat (bisa langsung diedit), bar kontrol rekam/playback yang ringkas, 3 tab bersih (`Notulensi`, `Transkrip`, `Pengaturan AI`), dan tombol export 1-klik di pojok kanan atas.
4. **Feedback Jujur & Tenang:**
   - Status proses ditampilkan jelas dan konkret (*"Mentranskripsi lokal (64%)..."* → *"Menyusun notulensi via Gemini..."* → *"Gemini limit, beralih ke Ollama lokal..."*).

---

## 5. Performance & Resource Targets

| Aspek | Target | Strategi di Rust |
| :--- | :--- | :--- |
| **RAM Saat Idle / Membaca** | **< 45 MB** | Tauri v2 (WebView2 native) + backend Rust tanpa Node/Electron runtime. |
| **CPU Saat Merekam** | **< 2%** | Audio capture WASAPI native di thread khusus, langsung tulis streaming ke disk (bukan menumpuk di RAM). |
| **Zero Audio Glitch** | **0 dropped frames** | Lock-free ring buffer (`rtrb` / `crossbeam-channel`) antara audio callback dan disk writer. |
| **Kecepatan Transkripsi** | **≥ 4× real-time** | `whisper-rs` + VAD (hanya memproses segmen bicara) + dukungan akselerasi GPU Vulkan/CUDA opsional. |
| **Pencarian 1.000 Rapat** | **< 20 ms** | SQLite FTS5 terindeks lokal. |
| **Ketahanan Crash** | **Auto-Recovery** | Audio ditulis bertahap per 5 detik ke disk; jika laptop mati mendadak saat rapat, rekaman tetap bisa dipulihkan saat app dibuka lagi. |

---

## 6. Arsitektur Cargo Workspace

```text
notula/
├── Cargo.toml
├── src-tauri/                  # Aplikasi Tauri v2 (UI + IPC commands)
└── crates/
    ├── notula-audio/           # WASAPI Loopback + Mic capture, resampling 16kHz, VAD
    ├── notula-stt/             # Wrapper whisper-rs + auto speaker labeling (Anda vs Peserta)
    ├── notula-llm/             # OpenAI-compatible client, Gemini, Ollama + Fallback & Chunking
    └── notula-store/           # SQLite + FTS5 + Windows Credential Manager (keyring)
```

---

## 7. Master Prompt (Siap Pakai untuk Membangun MVP)

```markdown
Bangun aplikasi desktop Windows bernama **Notula** menggunakan **Rust + Tauri v2** (frontend React/Svelte + Tailwind CSS) untuk merekam rapat tanpa bot, mentranskripsi secara offline, dan menghasilkan notulensi terstruktur.

### Prinsip Desain (Anti-AI-Slop)
- Desain bersih, tenang, dan editorial seperti Notion/Bear/Granola.
- DILARANG menggunakan gradasi neon/ungu-pink, ikon sparkle (✨), atau dekorasi AI berlebihan.
- Ikuti tema OS (Light/Dark) dengan garis batas halus 1px, tipografi rapi, dan maksimal 1 warna aksen.

### Arsitektur Backend (Rust Workspace)
1. `notula-audio`: Rekam 2 jalur simultan di Windows (Mic + WASAPI Loopback via `windows`/`cpal`) dengan lock-free ring buffer, resample ke 16kHz mono untuk Whisper, dan tulis streaming ke file `.wav` agar aman dari crash.
2. `notula-stt`: Integrasi `whisper-rs` lokal untuk Bahasa Indonesia & Inggris + pemisahan label pembicara otomatis (`Anda` vs `Peserta Lain`) dari perbandingan energi 2 channel + dukungan bookmark timestamp (`Ctrl+Shift+M`).
3. `notula-llm`: Client ringkasan yang mendukung Ollama lokal dan API cloud BYOK (Gemini, Groq, OpenRouter, OpenAI). Wajib implementasikan:
   - Auto-fallback chain saat terkena HTTP 429 / error.
   - Map-Reduce chunking untuk transkrip panjang (> 20 menit).
   - Simpan API key secara aman menggunakan crate `keyring` (Windows Credential Manager).
4. `notula-store`: Simpan riwayat rapat, transkrip, bookmark, dan notulensi di SQLite (`rusqlite`) dengan FTS5 untuk pencarian instan.

### Frontend (Tauri v2)
- Layout 2 kolom (sidebar daftar rapat + kanvas catatan) dengan 3 tab: `Notulensi`, `Transkrip`, dan `Pengaturan AI`.
- Sediakan mode **Mini Floating Bar** saat merekam agar tidak menutupi layar rapat.
- Action Items berupa checklist interaktif yang tersimpan ke SQLite.
- Sediakan tombol ekspor 1-klik: **Salin untuk WhatsApp**, **Export Markdown**, dan **Salin Transkrip + Prompt** (fallback darurat).

### Tahapan Eksekusi
Mulai dari Fase 1: inisialisasi Tauri v2 + workspace crates, implementasi perekaman dual-channel + penyimpanan WAV, UI utama yang bersih, dan integrasi Ollama/BYOK summarizer dengan fallback chain.
```
