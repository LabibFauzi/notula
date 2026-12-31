import { useCallback, useEffect, useId, useState } from "react";
import { ArrowDown, ArrowUp, Check, Download, ExternalLink, Trash2 } from "lucide-react";
import { api, errorText, on } from "../api";
import type {
  ApiEndpointConfig,
  AppSettings,
  LocalWhisperStatus,
  ModelDownloadEvent,
  ProviderId,
  SttConfig,
  SttMode,
  SttReadiness,
  WhisperModel,
} from "../types";

interface SettingsViewProps {
  settings: AppSettings;
  readiness: SttReadiness | null;
  onSave: (next: AppSettings) => Promise<void>;
  /** A pasted key was accepted and the settings were changed to use it. */
  onConnected: (next: AppSettings, name: string) => void;
  onError: (msg: string) => void;
}

const LANGUAGE_NAMES: Record<string, string> = {
  id: "Indonesia",
  en: "Inggris",
  ar: "Arab",
  nl: "Belanda",
  tl: "Filipino",
  hi: "Hindi",
  it: "Italia",
  ja: "Jepang",
  de: "Jerman",
  ko: "Korea",
  zh: "Mandarin",
  ms: "Melayu",
  pt: "Portugis",
  fr: "Prancis",
  ru: "Rusia",
  es: "Spanyol",
  th: "Thai",
  tr: "Turki",
  vi: "Vietnam",
};
const MEETING_LANGUAGES = Object.keys(LANGUAGE_NAMES);
/** Languages the export headings are translated to, see labels.rs. */
const NOTES_LANGUAGES = MEETING_LANGUAGES.filter(
  (c) => !["tl", "hi", "ru", "th", "tr", "vi"].includes(c)
);

function LanguageOptions({ codes }: { codes: string[] }) {
  return codes.map((c) => (
    <option key={c} value={c}>
      {LANGUAGE_NAMES[c]}
    </option>
  ));
}

const STT_CHOICES: { mode: SttMode; label: string; text: string }[] = [
  {
    mode: "whisper_api",
    label: "Lewat internet",
    text: "Paling akurat dan cepat, laptop tidak terbebani. Cukup tempel satu key gratis. Audio dikirim ke penyedia yang Anda pilih.",
  },
  {
    mode: "whisper_local",
    label: "Di komputer ini",
    text: "Unduh model sekali, lalu jalan tanpa internet dan tanpa batas. Audio tidak pernah keluar dari komputer.",
  },
];

const PROVIDERS: {
  id: ProviderId;
  name: string;
  text: string;
  step: string;
  note: string;
}[] = [
  {
    id: "google",
    name: "Google Gemini",
    text: "Disarankan. Rapat panjang dirangkum utuh, istilah khusus dikenali.",
    step: "Masuk dengan akun Google, tekan Create API key, lalu salin.",
    note: "Di paket gratis, Google boleh memakai isi rapat untuk mengembangkan produknya. Untuk rapat rahasia, pakai paket berbayar atau pilih “Di komputer ini”.",
  },
  {
    id: "groq",
    name: "Groq",
    text: "Sangat cepat. Paket gratis sekitar 30 menit audio per jam, 2 jam per hari.",
    step: "Daftar atau masuk, tekan Create API Key, lalu salin.",
    note: "Rapat lebih dari 30 menit bisa kena batas gratis. Kalau itu terjadi, Notula pindah ke model di komputer ini.",
  },
];

const STT_PRESETS = [
  {
    label: "Groq, akurat",
    url: "https://api.groq.com/openai/v1",
    model: "whisper-large-v3",
    keys: "console.groq.com/keys",
  },
  {
    label: "Groq, hemat",
    url: "https://api.groq.com/openai/v1",
    model: "whisper-large-v3-turbo",
    keys: "console.groq.com/keys",
  },
  {
    label: "OpenAI",
    url: "https://api.openai.com/v1",
    model: "whisper-1",
    keys: "platform.openai.com/api-keys",
  },
];

const LLM_PRESETS: Pick<ApiEndpointConfig, "name" | "format" | "base_url">[] = [
  {
    name: "Gemini",
    format: "gemini",
    base_url: "https://generativelanguage.googleapis.com/v1beta",
  },
  { name: "Groq", format: "openai_compatible", base_url: "https://api.groq.com/openai/v1" },
  {
    name: "OpenRouter",
    format: "openai_compatible",
    base_url: "https://openrouter.ai/api/v1",
  },
  {
    name: "Ollama di komputer ini",
    format: "openai_compatible",
    base_url: "http://localhost:11434/v1",
  },
];

export function SettingsView({ settings, readiness, onSave, onConnected, onError }: SettingsViewProps) {
  const save = (patch: Partial<AppSettings>) =>
    onSave({ ...settings, ...patch }).catch((e) => onError(errorText(e)));
  const saveStt = (patch: Partial<SttConfig>) => save({ stt: { ...settings.stt, ...patch } });
  const { stt } = settings;
  const isChosen = (mode: SttMode) =>
    (mode === "whisper_local") === (stt.mode === "whisper_local");

  return (
    <div className="max-w-[720px] space-y-11 pb-20">
      <h1 className="din text-[30px] leading-tight font-semibold">Pengaturan</h1>

      <section>
        <h2 className="heading">Suara ke teks</h2>
        {readiness?.message && (
          <p role="status" className="mt-2 text-[13.5px] text-you">
            {readiness.message}
          </p>
        )}
        <div role="radiogroup" aria-label="Cara transkripsi" className="mt-3 space-y-1">
          {STT_CHOICES.map((c) => (
            <label
              key={c.mode}
              className={`-mx-3 flex gap-3 rounded-lg px-3 py-2.5 ${
                isChosen(c.mode) ? "bg-raised" : "hover:bg-raised"
              }`}
            >
              <input
                type="radio"
                name="stt-mode"
                checked={isChosen(c.mode)}
                onChange={() => saveStt({ mode: c.mode })}
                className="check mt-0.5"
              />
              <span>
                <span className="block font-semibold">{c.label}</span>
                <span className="block text-[13px] text-soft">{c.text}</span>
              </span>
            </label>
          ))}
        </div>

        <div className="mt-6 space-y-6">
          {stt.mode !== "whisper_local" && (
            <div>
              <Providers stt={stt} onConnected={onConnected} />
              <details className="mt-3" open={stt.mode === "direct_multimodal"}>
                <summary className="text-[13px] text-soft hover:text-ink">
                  Atur manual, untuk OpenAI atau server sendiri
                </summary>
                <div className="mt-4 space-y-4">
                  <SttApi stt={stt} onSave={saveStt} onError={onError} />
                  <Toggle
                    checked={stt.mode === "direct_multimodal"}
                    onChange={(v) => saveStt({ mode: v ? "direct_multimodal" : "whisper_api" })}
                    label="Kirim audio langsung ke AI penyusun notulensi"
                    text="Hanya untuk model yang bisa mendengar, dan hanya untuk rekaman pendek."
                  />
                </div>
              </details>
            </div>
          )}
          {stt.mode !== "direct_multimodal" && (
            <LocalModels stt={stt} onSave={saveStt} onError={onError} />
          )}

          <div className="grid grid-cols-[1fr_200px] gap-4">
            <TextField
              label="Nama dan istilah yang sering disebut"
              hint="Pisahkan dengan koma. Membantu ejaan nama orang, produk, dan singkatan."
              value={stt.vocabulary}
              placeholder="Raka, Sinta, Notula, QRIS, sprint"
              onSave={(vocabulary) => saveStt({ vocabulary })}
            />
            <label className="block">
              <span className="mb-1.5 block text-[13px] text-soft">Bahasa rapat</span>
              <select
                value={stt.language}
                onChange={(e) => saveStt({ language: e.target.value })}
                className="field"
              >
                <option value="auto">Deteksi otomatis</option>
                <LanguageOptions codes={MEETING_LANGUAGES} />
              </select>
            </label>
          </div>
          <p className="text-[12.5px] text-dim">
            Transkrip ditulis dalam bahasa aslinya. Pakai deteksi otomatis kalau bahasa rapat Anda
            berganti-ganti.
          </p>
        </div>
      </section>

      <Endpoints settings={settings} onSave={save} onError={onError} />

      <section>
        <h2 className="heading mb-2">Rekaman</h2>
        <Toggle
          checked={settings.auto_process}
          onChange={(auto_process) => save({ auto_process })}
          label="Buat notulensi otomatis setelah rekaman berhenti"
          text="Transkripsi dan penyusunan langsung jalan tanpa perlu ditekan."
        />
        <Toggle
          checked={settings.auto_delete_wav}
          onChange={(auto_delete_wav) => save({ auto_delete_wav })}
          label="Hapus audio setelah transkrip jadi"
          text="Hemat tempat dan lebih privat, tetapi rekaman tidak bisa diputar atau ditranskripsi ulang."
        />
      </section>
    </div>
  );
}

function Toggle({
  checked,
  onChange,
  label,
  text,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  text: string;
}) {
  return (
    <label className="flex gap-3 py-2">
      <input
        type="checkbox"
        checked={checked}
        onChange={(e) => onChange(e.target.checked)}
        className="check mt-0.5"
      />
      <span>
        <span className="block">{label}</span>
        <span className="block text-[13px] text-soft">{text}</span>
      </span>
    </label>
  );
}

/** Saves when you leave the field. */
function TextField({
  label,
  hint,
  value,
  placeholder,
  onSave,
}: {
  label: string;
  hint?: string;
  value: string;
  placeholder?: string;
  onSave: (v: string) => void;
}) {
  const [draft, setDraft] = useState(value);
  const id = useId();
  useEffect(() => setDraft(value), [value]);
  return (
    <div className="min-w-0">
      <label htmlFor={id} className="mb-1.5 block text-[13px] text-soft">
        {label}
      </label>
      <input
        id={id}
        value={draft}
        placeholder={placeholder}
        onChange={(e) => setDraft(e.target.value)}
        onBlur={() => draft.trim() !== value && onSave(draft.trim())}
        onKeyDown={(e) => e.key === "Enter" && e.currentTarget.blur()}
        className="field"
      />
      {hint && <p className="mt-1.5 text-[12.5px] text-dim">{hint}</p>}
    </div>
  );
}

function KeyField({
  label,
  saved,
  hint,
  onSave,
}: {
  label: string;
  saved: boolean;
  hint?: string;
  onSave: (key: string) => Promise<void>;
}) {
  const [draft, setDraft] = useState("");
  const id = useId();
  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault();
        if (!draft.trim()) return;
        await onSave(draft.trim());
        setDraft("");
      }}
    >
      <label htmlFor={id} className="mb-1.5 flex items-center gap-2 text-[13px] text-soft">
        {label}
        {saved && (
          <span className="flex items-center gap-1 text-ink">
            <Check size={13} /> tersimpan
          </span>
        )}
      </label>
      <div className="flex gap-2">
        <input
          id={id}
          type="password"
          autoComplete="off"
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          placeholder={saved ? "Isi untuk mengganti key" : "Tempel API key"}
          className="field"
        />
        <button type="submit" disabled={!draft.trim()} className="btn btn-quiet">
          Simpan key
        </button>
      </div>
      {hint && <p className="mt-1.5 text-[12.5px] text-dim">{hint}</p>}
    </form>
  );
}

function Providers({
  stt,
  onConnected,
}: {
  stt: SttConfig;
  onConnected: (next: AppSettings, name: string) => void;
}) {
  const [open, setOpen] = useState<ProviderId | null>(null);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const field = useId();

  const show = (id: ProviderId | null) => {
    setOpen(id);
    setKey("");
    setProblem(null);
  };

  return (
    <ul className="divide-y divide-line border-y border-line">
      {PROVIDERS.map((p) => {
        const connected = stt.key_id === p.id;
        return (
          <li key={p.id} className="py-3">
            <div className="flex items-center gap-4">
              <div className="min-w-0 flex-1">
                <p className="font-semibold">{p.name}</p>
                <p className="text-[13px] text-soft">{p.text}</p>
              </div>
              {connected && (
                <span className="flex items-center gap-1.5 text-[13px]">
                  <Check size={14} /> Tersambung
                </span>
              )}
              <button
                type="button"
                aria-expanded={open === p.id}
                onClick={() => show(open === p.id ? null : p.id)}
                className={`btn ${connected || open === p.id ? "btn-quiet" : "btn-main"}`}
              >
                {open === p.id ? "Tutup" : connected ? "Ganti key" : "Sambungkan"}
              </button>
            </div>

            {open === p.id && (
              <form
                className="mt-4 mb-2 space-y-4"
                onSubmit={async (e) => {
                  e.preventDefault();
                  setBusy(true);
                  setProblem(null);
                  try {
                    const next = await api.connectProvider(p.id, key.trim());
                    show(null);
                    onConnected(next, p.name);
                  } catch (err) {
                    setProblem(errorText(err));
                  } finally {
                    setBusy(false);
                  }
                }}
              >
                <div className="flex items-center gap-4">
                  <p className="min-w-0 flex-1">
                    <span className="din mr-3 text-dim">1</span>
                    {p.step}
                  </p>
                  <button
                    type="button"
                    onClick={() => api.openKeyPage(p.id).catch((e) => setProblem(errorText(e)))}
                    className="btn btn-quiet"
                  >
                    <ExternalLink size={14} /> Buka halaman key
                  </button>
                </div>
                <div>
                  <label htmlFor={field} className="mb-1.5 block">
                    <span className="din mr-3 text-dim">2</span>
                    Tempel key di sini.
                  </label>
                  <div className="flex gap-2">
                    <input
                      id={field}
                      type="password"
                      autoComplete="off"
                      value={key}
                      onChange={(e) => setKey(e.target.value)}
                      className="field"
                    />
                    <button type="submit" disabled={busy || !key.trim()} className="btn btn-main">
                      {busy ? "Mengecek key" : "Sambungkan"}
                    </button>
                  </div>
                </div>
                {problem && (
                  <p role="alert" className="text-[13px] text-rec">
                    {problem}
                  </p>
                )}
                <p className="text-[12.5px] text-dim">
                  {p.note} Key disimpan di Windows Credential Manager.
                </p>
              </form>
            )}
          </li>
        );
      })}
    </ul>
  );
}

function SttApi({
  stt,
  onSave,
  onError,
}: {
  stt: SttConfig;
  onSave: (patch: Partial<SttConfig>) => Promise<void>;
  onError: (msg: string) => void;
}) {
  const [hasKey, setHasKey] = useState(false);
  useEffect(() => {
    api.hasSttKey().then(setHasKey).catch(() => {});
  }, []);
  const preset = STT_PRESETS.find((p) => p.url === stt.api_base_url && p.model === stt.api_model);

  return (
    <div className="space-y-4">
      <div>
        <p className="mb-1.5 text-[13px] text-soft">Isi cepat</p>
        <div className="flex flex-wrap gap-1.5">
          {STT_PRESETS.map((p) => (
            <button
              key={p.label}
              type="button"
              aria-pressed={p === preset}
              onClick={() => onSave({ api_base_url: p.url, api_model: p.model, key_id: null })}
              className={`btn ${p === preset ? "btn-main" : "btn-quiet"}`}
            >
              {p.label}
            </button>
          ))}
        </div>
      </div>
      <div className="grid grid-cols-2 gap-4">
        <TextField
          label="Alamat API"
          value={stt.api_base_url}
          placeholder="https://api.groq.com/openai/v1"
          onSave={(api_base_url) => onSave({ api_base_url, key_id: null })}
        />
        <TextField
          label="Model"
          value={stt.api_model}
          placeholder="whisper-large-v3"
          onSave={(api_model) => onSave({ api_model })}
        />
      </div>
      <KeyField
        label="API key transkripsi"
        saved={hasKey}
        hint={`${preset ? `Buat key di ${preset.keys}. ` : ""}Disimpan di Windows Credential Manager, bukan di file.`}
        onSave={async (key) => {
          try {
            await api.setSttKey(key);
            setHasKey(true);
            await onSave({ key_id: null });
          } catch (e) {
            onError(errorText(e));
          }
        }}
      />
    </div>
  );
}

function LocalModels({
  stt,
  onSave,
  onError,
}: {
  stt: SttConfig;
  onSave: (patch: Partial<SttConfig>) => Promise<void>;
  onError: (msg: string) => void;
}) {
  const [status, setStatus] = useState<LocalWhisperStatus | null>(null);
  const [download, setDownload] = useState<ModelDownloadEvent | null>(null);
  const [deleting, setDeleting] = useState<string | null>(null);

  const refresh = useCallback(() => {
    api.localWhisper().then(setStatus).catch((e) => onError(errorText(e)));
  }, [onError]);
  useEffect(refresh, [refresh, stt]);
  useEffect(() => {
    const off = on<ModelDownloadEvent>("model-download", setDownload);
    return () => {
      off.then((f) => f());
    };
  }, []);

  const start = async (file: string, total: number) => {
    setDownload({ file, received: 0, total });
    try {
      const path = await api.downloadModel(file);
      await onSave({ local_model_path: path });
    } catch (e) {
      const reason = errorText(e);
      if (reason !== "Unduhan dibatalkan.") onError(reason);
    } finally {
      setDownload(null);
      refresh();
    }
  };
  const remove = async (m: WhisperModel) => {
    setDeleting(null);
    try {
      await api.deleteModel(m.file);
      if (m.active) await onSave({ local_model_path: null });
    } catch (e) {
      onError(errorText(e));
    } finally {
      refresh();
    }
  };
  const mb = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;

  if (!status) return null;
  const outsideCatalog = status.active_model && !status.models.some((m) => m.active);
  return (
    <div>
      <p className="text-[13px] text-soft">
        {stt.mode === "whisper_api" ? "Cadangan di komputer ini" : "Model di komputer ini"}
      </p>
      {outsideCatalog && (
        <p className="mt-1 text-[13.5px]">Yang dipakai sekarang: {status.active_model}</p>
      )}
      <ul className="mt-1 divide-y divide-line">
        {status.models.map((m) => {
          const busy = download?.file === m.file ? download : null;
          return (
            <li key={m.file} className="flex items-center gap-4 py-2.5">
              <div className="min-w-0 flex-1">
                <p className="font-semibold">
                  {m.label} <span className="din font-normal text-dim">{mb(m.bytes)}</span>
                  {m.recommended && (
                    <span className="ml-3 text-[12.5px] font-normal text-soft">Disarankan</span>
                  )}
                </p>
                <p className="text-[13px] text-soft">{m.note}</p>
                {busy && (
                  <progress
                    value={busy.received}
                    max={busy.total}
                    aria-label={`Mengunduh ${m.label}`}
                    className="tape-progress mt-2"
                  />
                )}
              </div>
              {busy ? (
                <button type="button" onClick={() => api.cancelDownload()} className="btn btn-bare">
                  Batal ({mb(busy.received)})
                </button>
              ) : m.active ? (
                <span className="flex items-center gap-1.5 px-3 text-[13px]">
                  <Check size={14} /> Dipakai
                </span>
              ) : m.path ? (
                <button
                  type="button"
                  onClick={() => onSave({ local_model_path: m.path })}
                  className="btn btn-quiet"
                >
                  Pakai
                </button>
              ) : (
                <button
                  type="button"
                  disabled={!!download}
                  onClick={() => start(m.file, m.bytes)}
                  className={`btn ${m.recommended && !status.ready ? "btn-main" : "btn-quiet"}`}
                >
                  <Download size={14} /> Unduh
                </button>
              )}
              {m.removable &&
                !busy &&
                (deleting === m.file ? (
                  <button
                    type="button"
                    autoFocus
                    onBlur={() => setDeleting(null)}
                    onClick={() => remove(m)}
                    className="btn btn-bare !text-rec"
                  >
                    Hapus {mb(m.bytes)}
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => setDeleting(m.file)}
                    aria-label={`Hapus model ${m.label}`}
                    className="btn btn-bare btn-icon"
                  >
                    <Trash2 size={15} />
                  </button>
                ))}
            </li>
          );
        })}
      </ul>
      <details className="mt-1">
        <summary className="text-[13px] text-soft hover:text-ink">Pakai file sendiri</summary>
        <div className="mt-3 grid grid-cols-2 gap-4">
          <PathField
            label="Model GGML (.bin)"
            value={stt.local_model_path}
            extensions={["bin", "gguf"]}
            onSave={(local_model_path) => onSave({ local_model_path })}
          />
          <PathField
            label="whisper-cli.exe"
            value={stt.local_cli_path}
            extensions={["exe"]}
            onSave={(local_cli_path) => onSave({ local_cli_path })}
          />
        </div>
      </details>
    </div>
  );
}

function PathField({
  label,
  value,
  extensions,
  onSave,
}: {
  label: string;
  value: string | null;
  extensions: string[];
  onSave: (path: string | null) => void;
}) {
  return (
    <div className="flex items-end gap-2">
      <TextField
        label={label}
        value={value ?? ""}
        placeholder="Dicari otomatis"
        onSave={(v) => onSave(v || null)}
      />
      <button
        type="button"
        onClick={async () => {
          const path = await api.pickFile(label, extensions);
          if (path) onSave(path);
        }}
        className="btn btn-quiet"
      >
        Pilih
      </button>
    </div>
  );
}

function Endpoints({
  settings,
  onSave,
  onError,
}: {
  settings: AppSettings;
  onSave: (patch: Partial<AppSettings>) => Promise<void>;
  onError: (msg: string) => void;
}) {
  const { endpoints } = settings;
  const [keys, setKeys] = useState<Record<string, boolean>>({});
  const [tests, setTests] = useState<Record<string, string>>({});

  const refreshKeys = useCallback(() => {
    api.endpointKeys().then(setKeys).catch(() => {});
  }, []);
  useEffect(refreshKeys, [refreshKeys, endpoints.length]);

  const patch = (id: string, change: Partial<ApiEndpointConfig>) =>
    onSave({ endpoints: endpoints.map((e) => (e.id === id ? { ...e, ...change } : e)) });
  const swap = (i: number, k: number) => {
    const next = [...endpoints];
    [next[i], next[k]] = [next[k], next[i]];
    onSave({ endpoints: next });
  };
  const add = (preset: Pick<ApiEndpointConfig, "name" | "format" | "base_url">) =>
    onSave({
      endpoints: [...endpoints, { ...preset, id: `ep-${Date.now()}`, model: "", enabled: true }],
    });
  const test = async (ep: ApiEndpointConfig) => {
    setTests((t) => ({ ...t, [ep.id]: "Mencoba terhubung" }));
    const result = await api.testEndpoint(ep).catch(errorText);
    setTests((t) => ({ ...t, [ep.id]: result }));
  };

  return (
    <section>
      <h2 className="heading">Penyusun notulensi</h2>
      <p className="mt-1 text-[13.5px] text-soft">
        Mengubah transkrip menjadi ringkasan, keputusan, dan tugas. Dicoba dari atas; kalau
        satu gagal, lanjut ke bawahnya.
      </p>
      <label className="mt-4 flex items-center justify-between gap-4">
        <span>
          <span className="block font-semibold">Bahasa notulensi</span>
          <span className="block text-[13px] text-soft">
            Boleh beda dari bahasa rapat. Berlaku untuk notulensi yang dibuat setelah ini.
          </span>
        </span>
        <select
          value={settings.notes_language}
          onChange={(e) => onSave({ notes_language: e.target.value })}
          className="field !w-[240px] shrink-0"
        >
          <option value="same">Sama dengan rapatnya</option>
          <LanguageOptions codes={NOTES_LANGUAGES} />
        </select>
      </label>

      <ul className="mt-3 divide-y divide-line">
        {endpoints.map((ep, i) => (
          <li key={ep.id} className="space-y-3 py-4">
            <div className="flex items-center gap-2">
              <label className="flex min-w-0 flex-1 items-center gap-3 font-semibold">
                <input
                  type="checkbox"
                  checked={ep.enabled}
                  onChange={(e) => patch(ep.id, { enabled: e.target.checked })}
                  className="check"
                />
                <span className="truncate">{ep.name}</span>
              </label>
              <button type="button" disabled={!ep.model} onClick={() => test(ep)} className="btn btn-quiet">
                Tes koneksi
              </button>
              <button
                type="button"
                disabled={i === 0}
                onClick={() => swap(i, i - 1)}
                aria-label={`Naikkan ${ep.name}`}
                className="btn btn-bare btn-icon"
              >
                <ArrowUp size={15} />
              </button>
              <button
                type="button"
                disabled={i === endpoints.length - 1}
                onClick={() => swap(i, i + 1)}
                aria-label={`Turunkan ${ep.name}`}
                className="btn btn-bare btn-icon"
              >
                <ArrowDown size={15} />
              </button>
              <button
                type="button"
                onClick={async () => {
                  await api.deleteEndpointKey(ep.id).catch(() => {});
                  onSave({ endpoints: endpoints.filter((e) => e.id !== ep.id) });
                }}
                aria-label={`Hapus ${ep.name}`}
                className="btn btn-bare btn-icon"
              >
                <Trash2 size={15} />
              </button>
            </div>
            <div className="grid grid-cols-2 gap-4">
              <TextField
                label="Alamat API"
                value={ep.base_url}
                onSave={(base_url) => patch(ep.id, { base_url })}
              />
              <TextField
                label="Model"
                value={ep.model}
                placeholder="Nama model dari penyedia"
                onSave={(model) => patch(ep.id, { model })}
              />
            </div>
            <KeyField
              label="API key"
              saved={!!keys[ep.id]}
              hint={
                /\/\/(localhost|127\.0\.0\.1)[:/]/.test(ep.base_url) && !keys[ep.id]
                  ? "Server di komputer ini biasanya tidak perlu key."
                  : undefined
              }
              onSave={async (key) => {
                try {
                  await api.setEndpointKey(ep.id, key);
                  refreshKeys();
                } catch (e) {
                  onError(errorText(e));
                }
              }}
            />
            {tests[ep.id] && (
              <p role="status" className="text-[13px] break-words text-soft">
                {tests[ep.id]}
              </p>
            )}
          </li>
        ))}
      </ul>

      <p className="mt-3 mb-1.5 text-[13px] text-soft">Tambah koneksi</p>
      <div className="flex flex-wrap gap-1.5">
        {LLM_PRESETS.map((p) => (
          <button key={p.name} type="button" onClick={() => add(p)} className="btn btn-quiet">
            {p.name}
          </button>
        ))}
        <button
          type="button"
          onClick={() => add({ name: "Koneksi lain", format: "openai_compatible", base_url: "" })}
          className="btn btn-quiet"
        >
          Lainnya
        </button>
      </div>
    </section>
  );
}
