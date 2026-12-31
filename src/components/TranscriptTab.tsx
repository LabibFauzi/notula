import { memo, useMemo, useState, useSyncExternalStore } from "react";
import { Flag } from "lucide-react";
import { player } from "../player";
import type {
  MeetingDetail,
  NewTranscriptSegment,
  Speaker,
  TranscriptSegment,
} from "../types";
import { formatDuration, speakerLabel } from "../types";

const NEXT_SPEAKER: Record<Speaker, Speaker> = {
  you: "other",
  other: "unknown",
  unknown: "you",
};
const SPEAKER_COLOR: Record<Speaker, string> = {
  you: "text-you",
  other: "text-other",
  unknown: "text-soft",
};

interface TranscriptTabProps {
  detail: MeetingDetail;
  onEdit: (seg: TranscriptSegment) => void;
  onPlayFrom?: (ms: number) => void;
  onPaste: (segments: NewTranscriptSegment[]) => void;
}

export function TranscriptTab({ detail, onEdit, onPlayFrom, onPaste }: TranscriptTabProps) {
  const { segments, bookmarks } = detail;
  const [filter, setFilter] = useState("");

  // Changes only when playback crosses into another line, so the list is not redrawn every frame.
  const playingId = useSyncExternalStore(player.subscribe, () => {
    if (!player.playing) return null;
    const t = player.timeMs;
    return segments.find((s) => t >= s.start_ms && t < s.end_ms)?.id ?? null;
  });

  const flagged = useMemo(
    () =>
      new Set(
        bookmarks.map((b) => segments.findLast((s) => s.start_ms <= b.timestamp_ms)?.id)
      ),
    [segments, bookmarks]
  );

  if (segments.length === 0) return <PasteTranscript onPaste={onPaste} />;

  const needle = filter.trim().toLowerCase();
  const shown = needle
    ? segments.filter((s) => s.text.toLowerCase().includes(needle))
    : segments;

  return (
    <div className="max-w-[820px] pb-20">
      <div className="no-print mb-3 flex items-center gap-4">
        <input
          type="search"
          value={filter}
          onChange={(e) => setFilter(e.target.value)}
          placeholder="Cari di transkrip ini"
          aria-label="Cari di transkrip ini"
          className="field max-w-[260px]"
        />
        <span className="text-[13px] text-dim">
          {needle
            ? `${shown.length} dari ${segments.length} baris`
            : "Klik teks untuk mengoreksi, klik nama untuk mengganti pembicara."}
        </span>
      </div>
      {shown.map((seg, i) => (
        <SegmentRow
          key={seg.id}
          seg={seg}
          showSpeaker={i === 0 || shown[i - 1].speaker !== seg.speaker}
          flagged={flagged.has(seg.id)}
          playing={seg.id === playingId}
          onEdit={onEdit}
          onPlayFrom={onPlayFrom}
        />
      ))}
    </div>
  );
}

const SegmentRow = memo(function SegmentRow({
  seg,
  showSpeaker,
  flagged,
  playing,
  onEdit,
  onPlayFrom,
}: {
  seg: TranscriptSegment;
  showSpeaker: boolean;
  flagged: boolean;
  playing: boolean;
  onEdit: (seg: TranscriptSegment) => void;
  onPlayFrom?: (ms: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const finish = () => {
    const text = draft?.trim();
    setDraft(null);
    if (text && text !== seg.text) onEdit({ ...seg, text });
  };

  return (
    <div
      className={`segment-row grid grid-cols-[72px_84px_1fr] rounded-md ${showSpeaker ? "pt-2.5" : ""}`}
    >
      <button
        type="button"
        disabled={!onPlayFrom}
        onClick={() => onPlayFrom?.(seg.start_ms)}
        title={onPlayFrom && "Putar dari sini"}
        className="din flex h-7 items-center gap-1.5 text-[13.5px] text-dim enabled:hover:text-ink disabled:opacity-100"
      >
        {formatDuration(seg.start_ms)}
        {flagged && <Flag size={11} fill="currentColor" className="text-ink" aria-label="Ditandai" />}
      </button>
      <div>
        {showSpeaker && (
          <button
            type="button"
            onClick={() => onEdit({ ...seg, speaker: NEXT_SPEAKER[seg.speaker] })}
            title="Ganti pembicara"
            className={`h-7 text-[13px] font-semibold hover:underline ${SPEAKER_COLOR[seg.speaker]}`}
          >
            {speakerLabel(seg.speaker)}
          </button>
        )}
      </div>
      {draft === null ? (
        <p
          role="button"
          tabIndex={0}
          onClick={() => {
            if (!window.getSelection()?.toString()) setDraft(seg.text);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              setDraft(seg.text);
            }
          }}
          className={`inline-edit !mx-0 cursor-text text-[14.5px] leading-[1.55] ${playing ? "!bg-pressed" : ""}`}
        >
          {seg.text}
        </p>
      ) : (
        <textarea
          autoFocus
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
          onBlur={finish}
          onKeyDown={(e) => {
            if (e.key === "Escape") setDraft(null);
            if (e.key === "Enter" && !e.shiftKey) {
              e.preventDefault();
              finish();
            }
          }}
          aria-label="Koreksi teks"
          className="inline-edit !mx-0 w-full text-[14.5px] leading-[1.55]"
        />
      )}
    </div>
  );
});

function PasteTranscript({
  onPaste,
}: {
  onPaste: (segments: NewTranscriptSegment[]) => void;
}) {
  const [text, setText] = useState("");
  return (
    <form
      className="max-w-[720px]"
      onSubmit={(e) => {
        e.preventDefault();
        const segments = parsePasted(text);
        if (segments.length) onPaste(segments);
      }}
    >
      <label htmlFor="paste" className="heading mb-1 block">
        Tempel transkrip
      </label>
      <p className="mb-3 text-[13.5px] text-soft">
        Satu kalimat per baris. Awali dengan “Anda:” atau “Peserta:” kalau ingin
        pembicaranya dibedakan.
      </p>
      <textarea
        id="paste"
        value={text}
        onChange={(e) => setText(e.target.value)}
        rows={9}
        placeholder={"Anda: Kita mulai dari jadwal rilis.\nPeserta: Installer siap hari Rabu."}
        className="field !p-4 text-[14px] leading-[1.7]"
      />
      <button type="submit" disabled={!text.trim()} className="btn btn-main mt-3">
        Simpan transkrip
      </button>
    </form>
  );
}

function parsePasted(text: string): NewTranscriptSegment[] {
  return text
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean)
    .map((line, i) => {
      const you = /^anda\s*:\s*/i;
      const other = /^peserta(\s+lain)?\s*:\s*/i;
      const speaker: Speaker = you.test(line) ? "you" : other.test(line) ? "other" : "unknown";
      return {
        start_ms: i * 5_000,
        end_ms: (i + 1) * 5_000,
        speaker,
        text: line.replace(you, "").replace(other, ""),
      };
    });
}
