/** Sample data for working on the UI in a normal browser. Never loaded in the desktop app. */
import type {
  ActionItem,
  AppSettings,
  Meeting,
  MeetingDetail,
  RecordingStatusPayload,
  Speaker,
} from "./types";

const LINES: [Speaker, string][] = [
  ["you", "Oke, kita mulai ya. Agenda hari ini tiga: jadwal rilis, pembayaran QRIS, sama dokumentasi."],
  ["other", "Siap. Dari sisi engineering, fitur pencarian sudah selesai kemarin sore."],
  ["other", "Hasil benchmark-nya juga bagus, seribu catatan masih di bawah dua puluh milidetik."],
  ["you", "Mantap. Berarti rilis versi dua bisa tetap hari Kamis?"],
  ["other", "Bisa, asal installer-nya dites dulu di Windows 10. Kemarin sempat ada masalah di sana."],
  ["you", "Raka, bisa pegang itu? Target Rabu siang sudah ada hasilnya."],
  ["other", "Bisa. Gue siapin installer sama catatan tesnya sebelum Rabu makan siang."],
  ["you", "Lanjut ke QRIS. Kemarin klien minta pembayaran langsung dari aplikasi."],
  ["other", "Menurut saya jangan dimasukkan ke rilis ini. Risikonya terlalu besar kalau buru-buru."],
  ["you", "Setuju. Kita pindah ke versi dua titik satu, nanti saya yang kabari klien hari ini."],
  ["other", "Untuk dokumentasi, saya butuh tangkapan layar versi final."],
  ["you", "Sinta ambil dari build hari Selasa saja, tampilannya sudah tidak berubah lagi."],
  ["other", "Oke, berarti dokumentasi selesai Jumat."],
  ["you", "Sip. Ada lagi? Kalau tidak, kita tutup. Makasih semuanya."],
];

const now = Date.now();
const iso = (hoursAgo: number) => new Date(now - hoursAgo * 3_600_000).toISOString();
const DURATION = 26 * 60_000;

function meeting(id: string, title: string, hoursAgo: number, minutes: number, audio = true): Meeting {
  return {
    id,
    title,
    mode: "online",
    status: "completed",
    duration_ms: minutes * 60_000,
    audio_path: audio ? "demo.wav" : null,
    mic_wav_path: null,
    loopback_wav_path: null,
    created_at: iso(hoursAgo),
    updated_at: iso(hoursAgo),
  };
}

let nextId = 100;
const segments = LINES.map(([speaker, text], i) => {
  const slot = DURATION / LINES.length;
  return {
    id: i + 1,
    meeting_id: "a",
    start_ms: Math.round(i * slot + 2_000),
    end_ms: Math.round((i + 0.55 + (text.length % 40) / 100) * slot),
    speaker,
    text,
  };
});

const store = new Map<string, MeetingDetail>();
const put = (m: Meeting, rest: Partial<MeetingDetail> = {}) =>
  store.set(m.id, { meeting: m, summary: null, action_items: [], segments: [], bookmarks: [], ...rest });

const action = (id: number, task: string, pic: string, due: string, completed = false): ActionItem => ({
  id,
  meeting_id: "a",
  task,
  pic,
  due_date: due,
  completed,
  sort_order: id,
});

put(meeting("a", "Rilis versi 2 dan rencana QRIS", 1, 26), {
  segments,
  bookmarks: [
    { id: 1, meeting_id: "a", timestamp_ms: 6.4 * 60_000, label: "Momen penting", created_at: iso(1) },
    { id: 2, meeting_id: "a", timestamp_ms: 17 * 60_000, label: "Momen penting", created_at: iso(1) },
  ],
  summary: {
    meeting_id: "a",
    brief:
      "Rilis versi 2 tetap hari Kamis karena pencarian sudah selesai dan hasil ujinya bagus. Syaratnya, installer harus lolos tes di Windows 10 lebih dulu. Pembayaran QRIS ditunda ke versi 2.1 supaya tidak menambah risiko.",
    decisions: [
      "Versi 2 dirilis hari Kamis",
      "Pembayaran QRIS pindah ke versi 2.1",
      "Dokumentasi memakai tangkapan layar dari build hari Selasa",
    ],
    moments: [
      {
        timestamp_ms: 6.4 * 60_000,
        quote: "Bisa, asal installer-nya dites dulu di Windows 10.",
        note: "Satu-satunya syarat untuk rilis hari Kamis",
      },
      {
        timestamp_ms: 17 * 60_000,
        quote: "Kita pindah ke versi dua titik satu.",
        note: "Klien perlu dikabari hari ini",
      },
    ],
    provider_used: "Contoh",
    updated_at: iso(1),
  },
  action_items: [
    action(1, "Tes installer di Windows 10 dan kirim catatannya", "Raka", "Rabu siang"),
    action(2, "Kabari klien soal penundaan QRIS", "Anda", "Hari ini", true),
    action(3, "Selesaikan dokumentasi versi 2", "Sinta", "Jumat"),
  ],
});
put(meeting("b", "Rapat 30 Dec 2026, 09:00", 4, 48));
put(meeting("c", "Wawancara kandidat desainer", 27, 41));
put(meeting("d", "Evaluasi vendor hosting", 75, 33));
put(meeting("e", "Rencana kuartal pertama", 24 * 20, 72));

let settings: AppSettings = {
  endpoints: [
    {
      id: "ep",
      name: "Router lokal",
      format: "openai_compatible",
      base_url: "http://localhost:20128/v1",
      model: "contoh-model",
      enabled: true,
    },
  ],
  stt: {
    mode: "whisper_api",
    api_base_url: "https://api.groq.com/openai/v1",
    api_model: "whisper-large-v3",
    language: "id",
    local_model_path: null,
    local_cli_path: null,
    vocabulary: "Raka, Sinta, QRIS",
    key_id: null,
  },
  auto_delete_wav: false,
  auto_process: false,
  theme: "dark",
  notes_language: "id",
};

const listeners = new Map<string, Set<(p: unknown) => void>>();
export function subscribe(event: string, fn: (p: unknown) => void) {
  const set = listeners.get(event) ?? new Set();
  listeners.set(event, set.add(fn));
  return () => {
    set.delete(fn);
  };
}
const emit = (event: string, payload: unknown) => listeners.get(event)?.forEach((fn) => fn(payload));

/** Speech-like loudness: syllables inside phrases, with pauses. */
const voice = (t: number, seed: number) =>
  Math.max(0, Math.sin(t * 0.9 + seed) + 0.35) *
  (0.03 + 0.07 * Math.abs(Math.sin(t * 7.3 + seed) * Math.sin(t * 2.1)));

let rec: { id: string; start: number; timer: number } | null = null;
const status = (): RecordingStatusPayload => {
  const ms = rec ? Date.now() - rec.start : 0;
  const t = ms / 1000;
  return {
    is_recording: !!rec,
    meeting_id: rec?.id ?? null,
    mode: rec ? "online" : null,
    levels: rec && {
      mic_rms: voice(t, 0),
      loopback_rms: voice(t, Math.PI),
      elapsed_ms: ms,
      dropped_frames: 0,
    },
  };
};

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function handle(cmd: string, a: any): unknown {
  const d = store.get(a.meetingId);
  switch (cmd) {
    case "list_meetings":
      return [...store.values()]
        .map((x) => x.meeting)
        .sort((x, y) => y.created_at.localeCompare(x.created_at));
    case "get_meeting_detail":
      return d ? structuredClone(d) : null;
    case "check_recoverable_meetings":
      return [];
    case "get_settings":
      return settings;
    case "save_settings":
      settings = a.settings;
      return;
    case "connect_provider":
      return (settings = { ...settings, stt: { ...settings.stt, key_id: a.providerId } });
    case "check_stt":
      return { ready: true, message: null };
    case "get_recording_status":
      return status();
    case "has_stt_api_key":
      return false;
    case "get_api_key_statuses":
      return { ep: true };
    case "test_endpoint_connection":
      return "Terhubung ke Router lokal: OK";
    case "get_local_whisper":
      return {
        ready: true,
        cli_found: true,
        active_model: "ggml-small-q5_1.bin",
        models: [
          { file: "s", label: "Ringan", note: "Contoh catatan model.", recommended: true, bytes: 190_085_487, path: "x", active: true, removable: true },
          { file: "t", label: "Lebih akurat", note: "Contoh catatan model.", recommended: false, bytes: 574_041_195, path: null, active: false, removable: false },
          { file: "b", label: "Paling kecil", note: "Contoh catatan model.", recommended: false, bytes: 59_707_625, path: null, active: false, removable: false },
        ],
      };
    case "start_recording":
    case "create_blank_meeting": {
      const m = meeting(String(++nextId), a.title ?? "Rapat baru", 0, 0, false);
      put(m);
      if (cmd === "start_recording") {
        rec = {
          id: m.id,
          start: Date.now(),
          timer: window.setInterval(() => emit("recording-tick", status()), 100),
        };
        emit("recording-state-changed", status());
      }
      return m;
    }
    case "stop_recording": {
      if (!rec) throw new Error("Tidak ada perekaman aktif.");
      const { id, start, timer } = rec;
      clearInterval(timer);
      rec = null;
      const m = store.get(id)!.meeting;
      m.duration_ms = Date.now() - start;
      m.audio_path = "demo.wav";
      emit("recording-state-changed", { ...status(), meeting_id: id });
      return m;
    }
    case "add_bookmark_now":
      if (rec)
        store.get(rec.id)!.bookmarks.push({
          id: ++nextId,
          meeting_id: rec.id,
          timestamp_ms: Date.now() - rec.start,
          label: a.label,
          created_at: iso(0),
        });
      emit("bookmark-added", null);
      return;
    case "get_waveform": {
      const segs = d?.segments ?? [];
      const lane = (who: Speaker, seed: number) =>
        Array.from({ length: a.buckets as number }, (_, i) => {
          const ms = (i / a.buckets) * d!.meeting.duration_ms;
          if (!segs.length) return voice(i / 6, seed);
          const on = segs.some((s) => s.speaker === who && ms >= s.start_ms && ms <= s.end_ms);
          return on ? 0.02 + 0.09 * Math.abs(Math.sin(i * 1.7 + seed) * Math.cos(i * 0.61)) : 0.0004;
        });
      return { mic: lane("you", 0), loopback: lane("other", 3) };
    }
    case "search_meetings": {
      const q = String(a.query).toLowerCase();
      return [...store.values()].flatMap((x) => {
        const hit = x.segments.find((s) => s.text.toLowerCase().includes(q));
        if (!hit && !x.meeting.title.toLowerCase().includes(q)) return [];
        const { id: meeting_id, title, created_at, duration_ms } = x.meeting;
        return [{ meeting_id, title, created_at, duration_ms, snippet: hit?.text ?? "" }];
      });
    }
    case "update_meeting_title":
      d!.meeting.title = a.title;
      return;
    case "delete_meeting":
      store.delete(a.meetingId);
      return;
    case "save_manual_transcript":
      d!.segments = a.segments.map((s: object) => ({ ...s, id: ++nextId, meeting_id: a.meetingId }));
      return;
    case "add_action_item":
      d!.action_items.push({ ...a.item, id: ++nextId, meeting_id: a.meetingId, sort_order: nextId });
      return;
    case "update_summary_content":
    case "update_segment":
    case "update_action_item":
    case "toggle_action_item":
    case "delete_action_item":
    case "toggle_floating_bar":
    case "set_stt_api_key":
    case "set_endpoint_api_key":
    case "delete_endpoint_api_key":
    case "cancel_processing":
    case "open_key_page":
    case "delete_whisper_model":
      return;
    default:
      throw new Error("Hanya tersedia di aplikasi desktop.");
  }
}
