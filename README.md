# Notula

**Notula** adalah aplikasi desktop Windows ringan berbasis **Rust + Tauri v2** untuk merekam rapat tanpa bot, mengubah suara jadi teks (lewat internet atau sepenuhnya di komputer sendiri), lalu menyusun ringkasan, keputusan, dan tugas.

## Struktur Workspace

```text
notula/
├── Cargo.toml                  # Cargo workspace root
├── src/                        # Frontend React + TypeScript + Tailwind CSS v4
├── src-tauri/                  # Aplikasi Tauri v2 (IPC, Global Shortcut, Floating Bar, Export)
└── crates/
    ├── notula-audio/           # Dual-channel Mic + WASAPI Loopback, penyelarasan dua saluran, resampling 16 kHz, pembuangan jeda hening, pemulihan WAV
    ├── notula-stt/             # Whisper lokal (whisper-rs opsional / whisper.cpp CLI) + auto speaker labeling (Anda vs Peserta Lain)
    ├── notula-llm/             # Ollama lokal + BYOK (Gemini, Groq, OpenRouter, OpenAI), Auto-Fallback Chain, Map-Reduce Chunking
    └── notula-store/           # SQLite + FTS5 + Windows Credential Manager (keyring)
```

## Menjalankan di Mode Development

1. Install dependensi frontend:
   ```powershell
   npm install
   ```
2. Jalankan aplikasi desktop Tauri v2:
   ```powershell
   npm run tauri dev
   ```
3. Jalankan unit test backend Rust:
   ```powershell
   cargo test --workspace
   ```

Untuk mengerjakan tampilan saja, `npm run dev` lalu buka `http://localhost:1420` di browser. Isinya data contoh dari `src/demo.ts`.

Supaya percobaan tidak menyentuh rapat asli, arahkan data ke folder lain:

```powershell
$env:NOTULA_DATA_DIR = "D:\notula-dev"; npm run tauri dev
```

Tes jalur suara PC butuh speaker, jadi dijalankan terpisah (memutar nada sangat pelan):

```powershell
cargo test -p notula-audio -- --ignored
```

## Suara ke teks

Diatur di **Pengaturan**.

| Pilihan | Cocok untuk | Cara pasang |
| --- | --- | --- |
| Lewat internet | Pemakaian harian | Tekan **Sambungkan** di Google Gemini atau Groq, buka halaman key, tempel. Satu key dipakai untuk transkrip dan notulensi. |
| Di komputer ini | Rapat rahasia atau tanpa internet | Tekan **Unduh**. Mesin whisper.cpp (9 MB) ikut terpasang. |

Diukur di laptop i7-1265U dengan 6 menit suara Bahasa Indonesia ([FLEURS](https://huggingface.co/datasets/google/fleurs), 30 klip, 534 kata):

| Model lokal | Ukuran | Kata yang salah | Waktu proses |
| --- | --- | --- | --- |
| `ggml-base` | 148 MB | 38,8% | 1 menit 50 detik |
| `ggml-small-q5_1` (disarankan) | 190 MB | 22,5% | 6 menit 56 detik |

- Unduhan dicek dengan SHA-256 dan bisa dilanjutkan kalau koneksi putus. Disimpan di folder data aplikasi (`models` dan `whisper`). `whisper-cli.exe` juga dicari di folder `whisper` di sebelah aplikasi; folder itu terhapus oleh `cargo clean`.
- Penyedia lain yang mengikuti format OpenAI `/audio/transcriptions` bisa diisi di **Atur manual**. Model chat tidak bisa dipakai di kolom itu.
- Kalau API gagal, Notula memakai model lokal kalau tersedia.
- **Bahasa rapat** bisa dipilih (19 bahasa) atau dideteksi otomatis. Transkrip selalu dalam bahasa aslinya. **Bahasa notulensi** diatur terpisah di bagian Penyusun notulensi, dan judul bagian di hasil salin/ekspor ikut menyesuaikan.
- Isi **Nama dan istilah yang sering disebut** supaya ejaannya benar.

### Whisper tertanam (opsional)

Butuh LLVM/libclang:

```powershell
cargo build --manifest-path src-tauri/Cargo.toml --features whisper-native
```

Dengan akselerasi GPU, ganti fiturnya menjadi `vulkan`.
