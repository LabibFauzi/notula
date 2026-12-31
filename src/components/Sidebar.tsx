import { memo, useEffect, useRef, useState } from "react";
import { FileAudio, FileText, Mic, Search, Settings, Square, Trash2, X } from "lucide-react";
import { on } from "../api";
import type {
  Meeting,
  RecordingMode,
  RecordingStatusPayload,
  SearchResult,
} from "../types";
import { dayGroup, formatDay, formatDuration, formatLength, formatTime } from "../types";

interface SidebarProps {
  meetings: Meeting[];
  results: SearchResult[] | null;
  query: string;
  selectedId: string | null;
  recordingId: string | null;
  settingsOpen: boolean;
  settingsNeedAttention: boolean;
  mode: RecordingMode;
  importing: boolean;
  onMode: (mode: RecordingMode) => void;
  onQuery: (q: string) => void;
  onSelect: (id: string) => void;
  onRecord: () => void;
  onStop: () => void;
  onImport: (file: File) => void;
  onPaste: () => void;
  onDelete: (id: string) => void;
  onSettings: () => void;
}

const MODES: { id: RecordingMode; label: string; hint: string }[] = [
  { id: "online", label: "Online", hint: "Merekam mikrofon dan suara dari PC" },
  { id: "in_person", label: "Tatap muka", hint: "Merekam mikrofon saja" },
];

function ElapsedClock() {
  const ref = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    const off = on<RecordingStatusPayload>("recording-tick", ({ levels }) => {
      if (ref.current && levels) ref.current.textContent = formatDuration(levels.elapsed_ms);
    });
    return () => {
      off.then((f) => f());
    };
  }, []);
  return (
    <span ref={ref} className="din text-[17px] font-semibold">
      00:00
    </span>
  );
}

function MeetingRow({
  meeting: m,
  active,
  recording,
  onSelect,
  onDelete,
}: {
  meeting: Meeting;
  active: boolean;
  recording: boolean;
  onSelect: () => void;
  onDelete: () => void;
}) {
  const [confirming, setConfirming] = useState(false);

  if (confirming) {
    return (
      <li className="rounded-lg bg-pressed px-3 py-2.5">
        <p className="text-[12.5px] leading-snug">
          Hapus “{m.title}” beserta audio dan notulensinya? Tidak bisa dikembalikan.
        </p>
        <div className="mt-2 flex gap-1.5">
          <button type="button" autoFocus className="btn btn-quiet" onClick={() => setConfirming(false)}>
            Batal
          </button>
          <button type="button" className="btn btn-bare !text-rec" onClick={onDelete}>
            Hapus rapat
          </button>
        </div>
      </li>
    );
  }
  return (
    <li className="group relative">
      <button
        type="button"
        onClick={onSelect}
        aria-current={active || undefined}
        className={`w-full rounded-lg px-3 py-2 text-left ${
          active ? "bg-raised" : "hover:bg-raised"
        }`}
      >
        <span className={`flex items-center gap-2 pr-6 text-[13.5px] leading-snug font-medium ${active ? "text-ink" : "text-soft"}`}>
          {recording && <span className="rec-dot" />}
          <span className="truncate">{m.title}</span>
        </span>
        <span className="flex justify-between text-[12px] text-dim">
          <span>{formatTime(m.created_at)}</span>
          {m.duration_ms > 0 && <span>{formatLength(m.duration_ms)}</span>}
        </span>
      </button>
      {!recording && (
        <button
          type="button"
          onClick={() => setConfirming(true)}
          aria-label={`Hapus ${m.title}`}
          className="absolute top-2 right-1.5 rounded p-1 text-dim opacity-0 group-hover:opacity-100 hover:text-ink focus-visible:opacity-100"
        >
          <Trash2 size={14} />
        </button>
      )}
    </li>
  );
}

export const Sidebar = memo(function Sidebar(p: SidebarProps) {
  const fileInput = useRef<HTMLInputElement>(null);

  const groups: [string, Meeting[]][] = [];
  for (const m of p.meetings) {
    const name = dayGroup(m.created_at);
    const last = groups.at(-1);
    if (last?.[0] === name) last[1].push(m);
    else groups.push([name, [m]]);
  }

  return (
    <aside className="no-print flex h-full w-[256px] shrink-0 flex-col border-r border-line select-none">
      <div className="px-4 pt-5 pb-4">
        <div className="din mb-4 text-[21px] leading-none font-bold">Notula</div>

        {p.recordingId ? (
          <div className="flex items-center justify-between rounded-lg bg-raised p-2 pl-3">
            <button
              type="button"
              onClick={() => p.onSelect(p.recordingId!)}
              aria-label="Buka rapat yang sedang direkam"
              className="flex items-center gap-2.5"
            >
              <span className="rec-dot" />
              <ElapsedClock />
            </button>
            <button type="button" onClick={p.onStop} className="btn btn-rec">
              <Square size={11} fill="currentColor" /> Stop
            </button>
          </div>
        ) : (
          <>
            <button type="button" onClick={p.onRecord} className="btn btn-main w-full !min-h-[40px] text-[14px]">
              <Mic size={16} /> Rekam rapat
            </button>
            <div role="radiogroup" aria-label="Jenis rapat" className="mt-2 flex gap-1">
              {MODES.map((m) => (
                <button
                  key={m.id}
                  type="button"
                  role="radio"
                  aria-checked={p.mode === m.id}
                  title={m.hint}
                  onClick={() => p.onMode(m.id)}
                  className={`btn flex-1 !min-h-[30px] ${p.mode === m.id ? "bg-pressed" : "btn-bare"}`}
                >
                  {m.label}
                </button>
              ))}
            </div>
          </>
        )}
      </div>

      <div className="relative px-4 pb-3">
        <Search size={14} className="pointer-events-none absolute top-[10px] left-7 text-dim" />
        <input
          type="search"
          value={p.query}
          onChange={(e) => p.onQuery(e.target.value)}
          placeholder="Cari di semua rapat"
          aria-label="Cari di semua rapat"
          className="field !pl-9 [&::-webkit-search-cancel-button]:hidden"
        />
        {p.query && (
          <button
            type="button"
            onClick={() => p.onQuery("")}
            aria-label="Hapus pencarian"
            className="absolute top-[9px] right-6 text-dim hover:text-ink"
          >
            <X size={15} />
          </button>
        )}
      </div>

      <nav aria-label="Daftar rapat" className="flex-1 overflow-y-auto px-2 pb-3">
        {p.results ? (
          <ul>
            {p.results.length === 0 && (
              <p className="px-3 py-3 text-[13px] text-dim">
                Tidak ada rapat yang menyebut “{p.query}”.
              </p>
            )}
            {p.results.map((hit) => (
              <li key={hit.meeting_id}>
                <button
                  type="button"
                  onClick={() => p.onSelect(hit.meeting_id)}
                  className={`w-full rounded-lg px-3 py-2 text-left hover:bg-raised ${
                    hit.meeting_id === p.selectedId ? "bg-raised" : ""
                  }`}
                >
                  <span className="block truncate text-[13.5px] font-medium">{hit.title}</span>
                  <span className="line-clamp-2 text-[12px] leading-snug text-soft">{hit.snippet}</span>
                  <span className="text-[12px] text-dim">{formatDay(hit.created_at)}</span>
                </button>
              </li>
            ))}
          </ul>
        ) : p.meetings.length === 0 ? (
          <p className="px-3 py-3 text-[13px] text-dim">Rapat yang direkam akan muncul di sini.</p>
        ) : (
          groups.map(([name, items]) => (
            <section key={name} className="mb-3">
              <h2 className="px-3 pt-1 pb-1 text-[12px] text-dim">{name}</h2>
              <ul>
                {items.map((m) => (
                  <MeetingRow
                    key={m.id}
                    meeting={m}
                    active={!p.settingsOpen && m.id === p.selectedId}
                    recording={m.id === p.recordingId}
                    onSelect={() => p.onSelect(m.id)}
                    onDelete={() => p.onDelete(m.id)}
                  />
                ))}
              </ul>
            </section>
          ))
        )}
      </nav>

      <div className="border-t border-line p-2">
        <input
          ref={fileInput}
          type="file"
          accept="audio/*,.m4a,.webm,.mp4"
          hidden
          onChange={(e) => {
            const file = e.target.files?.[0];
            e.target.value = "";
            if (file) p.onImport(file);
          }}
        />
        <button
          type="button"
          disabled={p.importing}
          onClick={() => fileInput.current?.click()}
          className="btn btn-bare w-full !justify-start"
        >
          <FileAudio size={15} /> {p.importing ? "Mengimpor audio" : "Impor file audio"}
        </button>
        <button type="button" onClick={p.onPaste} className="btn btn-bare w-full !justify-start">
          <FileText size={15} /> Tempel transkrip
        </button>
        <button
          type="button"
          onClick={p.onSettings}
          aria-current={p.settingsOpen || undefined}
          className={`btn w-full !justify-start ${p.settingsOpen ? "bg-raised" : "btn-bare"}`}
        >
          <Settings size={15} /> Pengaturan
          {p.settingsNeedAttention && (
            <span className="ml-auto h-2 w-2 rounded-full bg-you" title="Transkripsi belum siap" />
          )}
        </button>
      </div>
    </aside>
  );
});
