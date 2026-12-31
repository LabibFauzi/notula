import { useRef, useState } from "react";
import { Flag, Plus, Trash2 } from "lucide-react";
import type {
  ActionItem,
  BookmarkedMoment,
  MeetingDetail,
  NewActionItem,
} from "../types";
import { formatDuration } from "../types";

interface NotesTabProps {
  detail: MeetingDetail;
  onSaveSummary: (brief: string, decisions: string[]) => void;
  onAddAction: (item: NewActionItem) => void;
  onUpdateAction: (item: ActionItem) => void;
  onToggleAction: (item: ActionItem) => void;
  onDeleteAction: (item: ActionItem) => void;
  /** Undefined when the audio has been deleted. */
  onPlayFrom?: (ms: number) => void;
}

/** Give each section a key that changes when new notes are generated, so drafts start fresh. */
export function NotesTab(props: NotesTabProps) {
  const { detail } = props;
  return (
    <div className="max-w-[720px] space-y-9 pb-20">
      <Summary {...props} />
      <Actions {...props} />
      <Moments detail={detail} onPlayFrom={props.onPlayFrom} />
    </div>
  );
}

function Summary({ detail, onSaveSummary }: NotesTabProps) {
  const [brief, setBrief] = useState(detail.summary?.brief ?? "");
  const [decisions, setDecisions] = useState(detail.summary?.decisions ?? []);
  const rows = useRef<(HTMLTextAreaElement | null)[]>([]);

  const save = (nextBrief = brief, nextDecisions = decisions) => {
    const clean = nextDecisions.map((d) => d.trim()).filter(Boolean);
    const before = detail.summary;
    if (
      nextBrief.trim() === (before?.brief ?? "") &&
      JSON.stringify(clean) === JSON.stringify(before?.decisions ?? [])
    )
      return;
    onSaveSummary(nextBrief.trim(), clean);
  };
  const focusRow = (i: number) => setTimeout(() => rows.current[i]?.focus());

  return (
    <>
      <section>
        <h2 className="heading mb-1.5">Ringkasan</h2>
        <textarea
          value={brief}
          onChange={(e) => setBrief(e.target.value)}
          onBlur={() => save()}
          aria-label="Ringkasan"
          placeholder="Inti rapat dalam beberapa kalimat"
          className="inline-edit w-[calc(100%+16px)] text-[15px] leading-[1.7]"
        />
      </section>

      <section>
        <h2 className="heading mb-1.5">Keputusan</h2>
        <ul>
          {decisions.map((d, i) => (
            <li key={i} className="flex gap-3">
              <span aria-hidden className="mt-[15px] h-[2px] w-3 shrink-0 bg-soft" />
              <textarea
                ref={(el) => {
                  rows.current[i] = el;
                }}
                value={d}
                onChange={(e) =>
                  setDecisions(decisions.map((x, k) => (k === i ? e.target.value : x)))
                }
                onBlur={() => save()}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    setDecisions(decisions.toSpliced(i + 1, 0, ""));
                    focusRow(i + 1);
                  } else if (e.key === "Backspace" && d === "") {
                    e.preventDefault();
                    const next = decisions.toSpliced(i, 1);
                    setDecisions(next);
                    save(brief, next);
                    focusRow(Math.max(0, i - 1));
                  }
                }}
                aria-label={`Keputusan ${i + 1}`}
                className="inline-edit min-w-0 flex-1 text-[15px]"
              />
            </li>
          ))}
        </ul>
        <AddButton
          label="Tambah keputusan"
          onClick={() => {
            setDecisions([...decisions, ""]);
            focusRow(decisions.length);
          }}
        />
      </section>
    </>
  );
}

function AddButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="no-print btn btn-bare mt-1 -ml-[13px]">
      <Plus size={14} /> {label}
    </button>
  );
}

function Actions({
  detail,
  onAddAction,
  onUpdateAction,
  onToggleAction,
  onDeleteAction,
}: NotesTabProps) {
  const [task, setTask] = useState("");
  const items = detail.action_items;
  const done = items.filter((i) => i.completed).length;

  return (
    <section>
      <h2 className="heading mb-1.5 flex items-baseline gap-3">
        Tindak lanjut
        {items.length > 0 && (
          <span className="din text-[14px] font-normal text-dim">
            {done} dari {items.length} selesai
          </span>
        )}
      </h2>
      <ul>
        {items.map((item) => (
          <ActionRow
            key={item.id}
            item={item}
            onUpdate={onUpdateAction}
            onToggle={onToggleAction}
            onDelete={onDeleteAction}
          />
        ))}
      </ul>
      <form
        className="no-print mt-2 flex gap-2"
        onSubmit={(e) => {
          e.preventDefault();
          if (!task.trim()) return;
          onAddAction({ task: task.trim(), pic: null, due_date: null, completed: false });
          setTask("");
        }}
      >
        <input
          value={task}
          onChange={(e) => setTask(e.target.value)}
          placeholder="Tambah tugas, lalu tekan Enter"
          aria-label="Tugas baru"
          className="field"
        />
      </form>
    </section>
  );
}

function ActionRow({
  item,
  onUpdate,
  onToggle,
  onDelete,
}: {
  item: ActionItem;
  onUpdate: (item: ActionItem) => void;
  onToggle: (item: ActionItem) => void;
  onDelete: (item: ActionItem) => void;
}) {
  const [draft, setDraft] = useState(item);
  const save = () => {
    const next = {
      ...item,
      task: draft.task.trim() || item.task,
      pic: draft.pic?.trim() || null,
      due_date: draft.due_date?.trim() || null,
    };
    setDraft(next);
    if (
      next.task !== item.task ||
      next.pic !== item.pic ||
      next.due_date !== item.due_date
    )
      onUpdate(next);
  };
  return (
    <li className="group flex items-start gap-3 py-0.5">
      <input
        type="checkbox"
        checked={item.completed}
        onChange={() => onToggle(item)}
        aria-label={`Selesai: ${item.task}`}
        className="check mt-[7px]"
      />
      <div className="flex min-w-0 flex-1 flex-wrap items-start gap-x-5">
        <textarea
          value={draft.task}
          onChange={(e) => setDraft({ ...draft, task: e.target.value })}
          onBlur={save}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          aria-label="Tugas"
          className={`inline-edit min-w-[240px] flex-1 text-[15px] ${
            item.completed ? "text-dim line-through" : ""
          }`}
        />
        <input
          value={draft.pic ?? ""}
          onChange={(e) => setDraft({ ...draft, pic: e.target.value })}
          onBlur={save}
          placeholder="Siapa"
          aria-label="Penanggung jawab"
          className="inline-edit mt-[1px] w-24 text-[13.5px] text-soft"
        />
        <input
          value={draft.due_date ?? ""}
          onChange={(e) => setDraft({ ...draft, due_date: e.target.value })}
          onBlur={save}
          placeholder="Tenggat"
          aria-label="Tenggat"
          className="inline-edit mt-[1px] w-28 text-[13.5px] text-soft"
        />
      </div>
      <button
        type="button"
        onClick={() => onDelete(item)}
        aria-label={`Hapus tugas ${item.task}`}
        className="no-print mt-1 rounded p-1.5 text-dim opacity-0 group-hover:opacity-100 hover:text-ink focus-visible:opacity-100"
      >
        <Trash2 size={14} />
      </button>
    </li>
  );
}

function Moments({
  detail,
  onPlayFrom,
}: {
  detail: MeetingDetail;
  onPlayFrom?: (ms: number) => void;
}) {
  const written = detail.summary?.moments ?? [];
  const moments: BookmarkedMoment[] = written.length
    ? written
    : detail.bookmarks.map((b) => ({ timestamp_ms: b.timestamp_ms, quote: "", note: b.label ?? "" }));
  if (moments.length === 0) return null;

  return (
    <section>
      <h2 className="heading mb-2">Momen penting</h2>
      <ul className="space-y-3">
        {moments.map((m, i) => (
          <li key={i} className="flex gap-4">
            <button
              type="button"
              disabled={!onPlayFrom}
              onClick={() => onPlayFrom?.(m.timestamp_ms)}
              title={onPlayFrom && "Putar dari sini"}
              className="din flex h-6 w-16 shrink-0 items-center gap-1.5 text-[14px] text-soft enabled:hover:text-ink disabled:opacity-100"
            >
              <Flag size={12} fill="currentColor" />
              {formatDuration(m.timestamp_ms)}
            </button>
            <div className="min-w-0 text-[15px]">
              {m.quote && <p>“{m.quote}”</p>}
              {m.note && <p className={m.quote ? "text-[13.5px] text-soft" : ""}>{m.note}</p>}
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
