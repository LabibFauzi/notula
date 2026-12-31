import { useCallback, useEffect, useRef, useState } from "react";
import {
  AudioLines,
  Check,
  Copy,
  FileText,
  FileType,
  Flag,
  MoreHorizontal,
  PictureInPicture2,
  Printer,
  RotateCcw,
  Square,
  X,
} from "lucide-react";
import { api, errorText, isDesktop, on } from "./api";
import { importAudio } from "./importAudio";
import { player } from "./player";
import { FloatingBar } from "./components/FloatingBar";
import { NotesTab } from "./components/NotesTab";
import { SettingsView } from "./components/SettingsView";
import { Sidebar } from "./components/Sidebar";
import { LiveTape, Tape } from "./components/Tape";
import { TranscriptTab } from "./components/TranscriptTab";
import type {
  AppSettings,
  Meeting,
  MeetingDetail,
  PipelineStatusEvent,
  RecordingMode,
  RecordingStatusPayload,
  SearchResult,
  SttReadiness,
  TranscriptSegment,
} from "./types";
import { formatDay, formatLength, formatTime } from "./types";

type Tab = "notes" | "transcript";
interface Job {
  meetingId: string;
  message: string;
  progress: number | null;
}

export default function App() {
  return window.location.hash === "#/floating" ? <FloatingBar /> : <Workspace />;
}

function Workspace() {
  const [meetings, setMeetings] = useState<Meeting[]>([]);
  const [loaded, setLoaded] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<MeetingDetail | null>(null);
  const [tab, setTab] = useState<Tab>("notes");
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<SearchResult[] | null>(null);
  const [mode, setMode] = useState<RecordingMode>("online");
  const [recording, setRecording] = useState<{ id: string; mode: RecordingMode } | null>(null);
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [readiness, setReadiness] = useState<SttReadiness | null>(null);
  const [recoverable, setRecoverable] = useState<Meeting[]>([]);
  const [job, setJob] = useState<Job | null>(null);
  const [importing, setImporting] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  /** Bumped when notes are generated, so open editors pick up the new text. */
  const [notesRevision, setNotesRevision] = useState(0);

  const fail = useCallback((err: unknown) => setError(errorText(err)), []);

  // Event handlers registered once still need to see the current values.
  const live = useRef({ selectedId, settings, job });
  live.current = { selectedId, settings, job };

  const refreshList = useCallback(async () => {
    const list = await api.listMeetings();
    setMeetings(list);
    return list;
  }, []);

  const show = useCallback((next: MeetingDetail | null) => {
    if (next && next.meeting.id === live.current.selectedId) setDetail(next);
  }, []);

  const reload = useCallback(
    async (id: string) => show(await api.getMeeting(id)),
    [show]
  );

  const open = useCallback((id: string) => {
    setSettingsOpen(false);
    setSelectedId(id);
  }, []);

  useEffect(() => {
    Promise.all([
      refreshList(),
      api.getSettings(),
      api.recordingStatus(),
      api.listRecoverable(),
      api.checkStt(),
    ])
      .then(([list, cfg, rec, lost, stt]) => {
        setSelectedId(rec.meeting_id ?? list[0]?.id ?? null);
        setSettings(cfg);
        setReadiness(stt);
        if (rec.is_recording && rec.meeting_id)
          setRecording({ id: rec.meeting_id, mode: rec.mode ?? "online" });
        setRecoverable(lost.filter((m) => m.id !== rec.meeting_id));
      })
      .catch(fail)
      .finally(() => setLoaded(true));
  }, [refreshList, fail]);

  useEffect(() => {
    player.select(selectedId);
    setDetail(null);
    if (!selectedId) return;
    api.getMeeting(selectedId).then(show).catch(fail);
  }, [selectedId, show, fail]);

  useEffect(() => {
    const q = query.trim();
    if (!q) {
      setResults(null);
      return;
    }
    let stale = false;
    const timer = setTimeout(() => {
      api
        .search(q)
        .then((r) => !stale && setResults(r))
        .catch(fail);
    }, 120);
    return () => {
      stale = true;
      clearTimeout(timer);
    };
  }, [query, fail]);

  useEffect(() => {
    if (!notice) return;
    const timer = setTimeout(() => setNotice(null), 3_500);
    return () => clearTimeout(timer);
  }, [notice]);

  const run = useCallback(
    async (id: string, step: "process" | "summarize") => {
      if (live.current.job) return;
      setError(null);
      setJob({ meetingId: id, message: "Menyiapkan", progress: null });
      try {
        if (step === "process") {
          const { detail: next, warning } = await api.process(id);
          show(next);
          if (warning) setError(warning);
          setTab(next.summary ? "notes" : "transcript");
        } else {
          show(await api.summarize(id));
          setTab("notes");
        }
        setNotesRevision((n) => n + 1);
      } catch (err) {
        fail(err);
        await reload(id).catch(() => {});
      } finally {
        setJob(null);
        refreshList().catch(() => {});
      }
    },
    [show, reload, refreshList, fail]
  );

  useEffect(() => {
    const subscriptions = [
      on<RecordingStatusPayload>("recording-state-changed", async (p) => {
        if (p.is_recording && p.meeting_id) {
          setRecording({ id: p.meeting_id, mode: p.mode ?? "online" });
          return;
        }
        setRecording(null);
        const id = p.meeting_id;
        if (!id) return;
        await refreshList();
        open(id);
        await reload(id);
        // Also runs when the recording is stopped from the mini bar.
        if (live.current.settings?.auto_process) run(id, "process");
      }),
      on<PipelineStatusEvent>("pipeline-status", (p) =>
        setJob((j) =>
          j ? { meetingId: p.meeting_id, message: p.message, progress: p.progress } : j
        )
      ),
      on("bookmark-added", () => setNotice("Momen ditandai")),
    ];
    return () => subscriptions.forEach((s) => s.then((f) => f()));
  }, [refreshList, reload, open, run]);

  const record = useCallback(async () => {
    setError(null);
    player.pause();
    try {
      const m = await api.startRecording(mode);
      setRecording({ id: m.id, mode });
      await refreshList();
      open(m.id);
    } catch (err) {
      fail(err);
    }
  }, [mode, refreshList, open, fail]);

  const stop = useCallback(() => {
    api.stopRecording().catch(fail);
  }, [fail]);

  const importFile = useCallback(
    async (file: File) => {
      setImporting(true);
      setError(null);
      try {
        const m = await importAudio(file);
        await refreshList();
        open(m.id);
      } catch (err) {
        fail(err);
      } finally {
        setImporting(false);
      }
    },
    [refreshList, open, fail]
  );

  const paste = useCallback(async () => {
    try {
      const m = await api.createBlankMeeting(null, "in_person");
      await refreshList();
      open(m.id);
      setTab("transcript");
    } catch (err) {
      fail(err);
    }
  }, [refreshList, open, fail]);

  const remove = useCallback(
    async (id: string) => {
      try {
        await api.deleteMeeting(id);
        const list = await refreshList();
        setSelectedId((cur) => (cur === id ? (list[0]?.id ?? null) : cur));
      } catch (err) {
        fail(err);
      }
    },
    [refreshList, fail]
  );

  /** Show the change at once, save it, and go back to the stored version if saving fails. */
  const edit = useCallback(
    (id: string, change: (d: MeetingDetail) => MeetingDetail, save: () => Promise<unknown>) => {
      setDetail((d) => (d?.meeting.id === id ? change(d) : d));
      save().catch((err) => {
        fail(err);
        reload(id).catch(() => {});
      });
    },
    [fail, reload]
  );

  const editSegment = useCallback(
    (seg: TranscriptSegment) =>
      edit(
        seg.meeting_id,
        (d) => ({ ...d, segments: d.segments.map((s) => (s.id === seg.id ? seg : s)) }),
        () => api.updateSegment(seg.id, seg.speaker, seg.text)
      ),
    [edit]
  );

  const playFrom = useCallback((ms: number) => void player.playFrom(ms).catch(fail), [fail]);

  const toggleSettings = useCallback(() => setSettingsOpen(true), []);

  const copy = async (text: Promise<string>, done: string) => {
    try {
      await api.copy(await text);
      setNotice(done);
    } catch (err) {
      fail(err);
    }
  };

  const exportFile = async (d: MeetingDetail, format: "md" | "docx") => {
    try {
      const name = d.meeting.title.replace(/[\\/:*?"<>|]/g, "").trim() || "Notulensi";
      const path = await api.pickSavePath(name, format);
      if (!path) return;
      await api.exportFile(d.meeting.id, format, path);
      setNotice(`Tersimpan di ${path}`);
    } catch (err) {
      fail(err);
    }
  };

  const id = detail?.meeting.id ?? "";
  const isLive = !!recording && recording.id === selectedId;
  const activeJob = job && job.meetingId === selectedId ? job : null;
  const canPlay = !!detail?.meeting.audio_path;

  return (
    <div className="flex h-full overflow-hidden">
      <Sidebar
        meetings={meetings}
        results={results}
        query={query}
        selectedId={selectedId}
        recordingId={recording?.id ?? null}
        settingsOpen={settingsOpen}
        settingsNeedAttention={!!readiness?.message}
        mode={mode}
        importing={importing}
        onMode={setMode}
        onQuery={setQuery}
        onSelect={open}
        onRecord={record}
        onStop={stop}
        onImport={importFile}
        onPaste={paste}
        onDelete={remove}
        onSettings={toggleSettings}
      />

      <main className="relative min-w-0 flex-1 overflow-y-auto">
        <div className="mx-auto max-w-[1080px] px-10 pt-8">
          {error && (
            <div role="alert" className="no-print mb-6 flex items-start gap-3 rounded-lg bg-raised py-2.5 pr-2 pl-4 text-[13.5px]">
              <span className="mt-[7px] h-2 w-2 shrink-0 rounded-full bg-rec" />
              <p className="min-w-0 flex-1 break-words">{error}</p>
              <button type="button" onClick={() => setError(null)} aria-label="Tutup pesan" className="p-1 text-dim hover:text-ink">
                <X size={15} />
              </button>
            </div>
          )}

          {recoverable[0] && (
            <div className="no-print mb-6 flex items-center gap-4 rounded-lg bg-raised py-2.5 pr-3 pl-4 text-[13.5px]">
              <p className="flex-1">
                “{recoverable[0].title}” terhenti sebelum selesai. Audionya masih ada.
              </p>
              <button
                type="button"
                className="btn btn-main"
                onClick={async () => {
                  try {
                    const m = await api.recover(recoverable[0].id);
                    setRecoverable((r) => r.slice(1));
                    await refreshList();
                    open(m.id);
                    await reload(m.id);
                  } catch (err) {
                    fail(err);
                  }
                }}
              >
                Pulihkan rekaman
              </button>
            </div>
          )}

          {settingsOpen && settings ? (
            <SettingsView
              settings={settings}
              readiness={readiness}
              onError={setError}
              onConnected={async (next, name) => {
                setSettings(next);
                setReadiness(await api.checkStt());
                setNotice(`${name} tersambung untuk transkrip dan notulensi`);
              }}
              onSave={async (next) => {
                setSettings(next);
                await api.saveSettings(next);
                setReadiness(await api.checkStt());
              }}
            />
          ) : loaded && !selectedId ? (
            <Welcome readiness={readiness} onSettings={toggleSettings} />
          ) : detail ? (
            <>
              <Header
                key={id}
                detail={detail}
                live={isLive}
                onRename={(title) => {
                  edit(
                    id,
                    (d) => ({ ...d, meeting: { ...d.meeting, title } }),
                    async () => {
                      await api.updateTitle(id, title);
                      await refreshList();
                    }
                  );
                }}
              >
                {!isLive && detail.segments.length > 0 && (
                  <>
                    <button
                      type="button"
                      onClick={() => copy(api.whatsappText(id), "Notulensi disalin")}
                      disabled={!detail.summary && detail.action_items.length === 0}
                      className="btn btn-quiet"
                    >
                      <Copy size={14} /> Salin untuk WhatsApp
                    </button>
                    <Menu
                      items={[
                        { icon: <FileText size={15} />, label: "Simpan sebagai Markdown", run: () => exportFile(detail, "md") },
                        { icon: <FileType size={15} />, label: "Simpan sebagai Word", run: () => exportFile(detail, "docx") },
                        {
                          icon: <Printer size={15} />,
                          label: "Cetak atau simpan PDF",
                          run: () => {
                            setTab("notes");
                            setTimeout(() => window.print(), 100);
                          },
                        },
                        {
                          icon: <Copy size={15} />,
                          label: "Salin transkrip dan prompt AI",
                          run: () => copy(api.promptText(id), "Transkrip dan prompt disalin"),
                        },
                        null,
                        {
                          icon: <RotateCcw size={15} />,
                          label: "Susun ulang notulensi",
                          disabled: !!job,
                          run: () => run(id, "summarize"),
                        },
                        {
                          icon: <AudioLines size={15} />,
                          label: "Transkripsi ulang dari audio",
                          disabled: !!job || !canPlay,
                          run: () => run(id, "process"),
                        },
                      ]}
                    />
                  </>
                )}
              </Header>

              {isLive ? (
                <div className="pt-4">
                  <LiveTape online={recording.mode === "online"} />
                  <div className="mt-7 flex flex-wrap gap-2">
                    <button
                      type="button"
                      onClick={async () => {
                        try {
                          await api.addBookmark("Momen penting");
                          await reload(id);
                        } catch (err) {
                          fail(err);
                        }
                      }}
                      className="btn btn-quiet"
                    >
                      <Flag size={14} /> Tandai momen
                    </button>
                    <button
                      type="button"
                      onClick={() => api.toggleFloatingBar(true).catch(fail)}
                      className="btn btn-quiet"
                    >
                      <PictureInPicture2 size={15} /> Kecilkan ke bar
                    </button>
                    <button type="button" onClick={stop} className="btn btn-rec">
                      <Square size={11} fill="currentColor" /> Hentikan rekaman
                    </button>
                  </div>
                  <p className="mt-5 text-[13.5px] text-soft">
                    Tekan Ctrl+Shift+M dari aplikasi mana pun untuk menandai momen.
                    {detail.bookmarks.length > 0 && ` ${detail.bookmarks.length} momen sudah ditandai.`}
                  </p>
                </div>
              ) : (
                <>
                  <Tape key={`tape-${id}`} detail={detail} onError={setError} />

                  {activeJob ? (
                    <JobStatus job={activeJob} />
                  ) : (
                    <NextStep detail={detail} busy={!!job} readiness={readiness} onRun={run} onSettings={toggleSettings} />
                  )}

                  {(detail.segments.length > 0 || detail.summary || !canPlay) && (
                    <>
                      <div role="tablist" aria-label="Isi rapat" className="no-print mt-8 mb-6 flex gap-6 border-b border-line">
                        {(
                          [
                            ["notes", "Notulensi"],
                            ["transcript", "Transkrip"],
                          ] as const
                        ).map(([key, label]) => (
                          <button
                            key={key}
                            type="button"
                            role="tab"
                            aria-selected={tab === key}
                            onClick={() => setTab(key)}
                            className={`-mb-px border-b-2 pb-2.5 text-[14px] font-medium ${
                              tab === key ? "border-ink" : "border-transparent text-dim hover:text-ink"
                            }`}
                          >
                            {label}
                          </button>
                        ))}
                      </div>
                      {tab === "notes" ? (
                        <NotesTab
                          key={`${id}-${notesRevision}`}
                          detail={detail}
                          onPlayFrom={canPlay ? playFrom : undefined}
                          onSaveSummary={(brief, decisions) => {
                            const moments = detail.summary?.moments ?? [];
                            edit(
                              id,
                              (d) => ({
                                ...d,
                                summary: {
                                  meeting_id: id,
                                  provider_used: "manual",
                                  updated_at: new Date().toISOString(),
                                  ...d.summary,
                                  brief,
                                  decisions,
                                  moments,
                                },
                              }),
                              () => api.updateSummary(id, brief, decisions, moments)
                            );
                          }}
                          onAddAction={(item) =>
                            api
                              .addAction(id, item)
                              .then(() => reload(id))
                              .catch(fail)
                          }
                          onUpdateAction={(item) =>
                            edit(
                              id,
                              (d) => ({
                                ...d,
                                action_items: d.action_items.map((a) => (a.id === item.id ? item : a)),
                              }),
                              () => api.updateAction(item)
                            )
                          }
                          onToggleAction={(item) =>
                            edit(
                              id,
                              (d) => ({
                                ...d,
                                action_items: d.action_items.map((a) =>
                                  a.id === item.id ? { ...a, completed: !item.completed } : a
                                ),
                              }),
                              () => api.toggleAction(item.id, !item.completed)
                            )
                          }
                          onDeleteAction={(item) =>
                            edit(
                              id,
                              (d) => ({
                                ...d,
                                action_items: d.action_items.filter((a) => a.id !== item.id),
                              }),
                              () => api.deleteAction(item.id)
                            )
                          }
                        />
                      ) : (
                        <TranscriptTab
                          key={id}
                          detail={detail}
                          onEdit={editSegment}
                          onPlayFrom={canPlay ? playFrom : undefined}
                          onPaste={async (segments) => {
                            try {
                              await api.saveTranscript(id, segments);
                              await reload(id);
                            } catch (err) {
                              fail(err);
                            }
                          }}
                        />
                      )}
                    </>
                  )}
                </>
              )}
            </>
          ) : null}
        </div>

        {notice && (
          <div
            role="status"
            className="no-print fixed right-6 bottom-6 flex max-w-[420px] items-center gap-2 rounded-lg bg-ink px-4 py-2.5 text-[13.5px] font-medium text-black"
          >
            <Check size={15} className="shrink-0" /> <span className="min-w-0 break-words">{notice}</span>
          </div>
        )}
        {!isDesktop && (
          <p className="no-print fixed bottom-3 left-[272px] text-[12px] text-dim">
            Pratinjau browser dengan data contoh
          </p>
        )}
      </main>
    </div>
  );
}

function Header({
  detail,
  live,
  onRename,
  children,
}: {
  detail: MeetingDetail;
  live: boolean;
  onRename: (title: string) => void;
  children: React.ReactNode;
}) {
  const { meeting } = detail;
  const [title, setTitle] = useState(meeting.title);
  useEffect(() => setTitle(meeting.title), [meeting.title]);

  const facts = [
    `${formatDay(meeting.created_at)}, ${formatTime(meeting.created_at)}`,
    !live && meeting.duration_ms > 0 && formatLength(meeting.duration_ms),
  ].filter(Boolean);

  return (
    <header className="mb-6 flex items-start gap-6">
      <div className="min-w-0 flex-1">
        <textarea
          value={title}
          rows={1}
          onChange={(e) => setTitle(e.target.value.replace(/\n/g, " "))}
          onBlur={() => {
            const next = title.trim();
            if (!next) setTitle(meeting.title);
            else if (next !== meeting.title) onRename(next);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              e.currentTarget.blur();
            }
          }}
          aria-label="Judul rapat"
          className="din inline-edit w-[calc(100%+16px)] text-[30px] leading-[1.2] font-semibold"
        />
        <p className="mt-1 flex gap-5 text-[13.5px] text-soft">
          {facts.map((f) => (
            <span key={String(f)}>{f}</span>
          ))}
        </p>
      </div>
      <div className="no-print flex shrink-0 gap-1.5 pt-1">{children}</div>
    </header>
  );
}

function JobStatus({ job }: { job: Job }) {
  return (
    <div role="status" className="no-print mt-7">
      <div className="mb-2 flex items-center justify-between gap-4">
        <span className="text-[14px]">
          {job.message}
          {job.progress !== null && job.progress > 0 && (
            <span className="din ml-3 text-soft">{job.progress}%</span>
          )}
        </span>
        <button type="button" onClick={() => api.cancelProcessing()} className="btn btn-bare">
          Batal
        </button>
      </div>
      <progress
        className="tape-progress"
        max={100}
        value={job.progress ?? undefined}
        aria-label="Kemajuan"
      />
    </div>
  );
}

/** Exactly one suggested action, depending on how far this meeting has come. */
function NextStep({
  detail,
  busy,
  readiness,
  onRun,
  onSettings,
}: {
  detail: MeetingDetail;
  busy: boolean;
  readiness: SttReadiness | null;
  onRun: (id: string, step: "process" | "summarize") => void;
  onSettings: () => void;
}) {
  const { meeting, segments, summary } = detail;
  const needsTranscript = segments.length === 0 && !!meeting.audio_path;
  const needsNotes = segments.length > 0 && !summary;
  if (!needsTranscript && !needsNotes) return null;

  const blocked = needsTranscript && readiness?.ready === false;
  return (
    <div className="no-print mt-7 flex flex-wrap items-center gap-4">
      {blocked ? (
        <button type="button" onClick={onSettings} className="btn btn-main">
          Siapkan transkripsi
        </button>
      ) : (
        <button
          type="button"
          disabled={busy}
          onClick={() => onRun(meeting.id, needsTranscript ? "process" : "summarize")}
          className="btn btn-main"
        >
          {needsTranscript ? "Buat notulensi" : "Susun notulensi"}
        </button>
      )}
      <p className="max-w-[560px] text-[13.5px] text-soft">
        {needsTranscript
          ? (readiness?.message ??
            "Audio ditulis jadi teks, lalu dirangkum menjadi keputusan dan tugas.")
          : "Transkrip sudah tersimpan. Tinggal dirangkum menjadi keputusan dan tugas."}
      </p>
    </div>
  );
}

function Welcome({
  readiness,
  onSettings,
}: {
  readiness: SttReadiness | null;
  onSettings: () => void;
}) {
  return (
    <div className="max-w-[560px] pt-[14vh]">
      <h1 className="din text-[40px] leading-[1.12] font-semibold">
        Fokus ke obrolannya. Notula yang mencatat.
      </h1>
      <p className="mt-4 text-[15px] text-soft">
        Tekan Rekam rapat di kiri. Suara Anda dan suara peserta direkam terpisah
        langsung dari PC ini, tanpa bot yang ikut masuk ke rapat.
      </p>
      {readiness?.message && (
        <div className="mt-7">
          <p className="mb-3 text-[13.5px] text-you">{readiness.message}</p>
          <button type="button" onClick={onSettings} className="btn btn-quiet">
            Siapkan transkripsi
          </button>
        </div>
      )}
    </div>
  );
}

type MenuItem = {
  icon: React.ReactNode;
  label: string;
  run: () => void;
  disabled?: boolean;
} | null;

function Menu({ items }: { items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const outside = (e: Event) => {
      if (!root.current?.contains(e.target as Node)) setOpen(false);
    };
    const escape = (e: KeyboardEvent) => e.key === "Escape" && setOpen(false);
    window.addEventListener("mousedown", outside);
    window.addEventListener("keydown", escape);
    return () => {
      window.removeEventListener("mousedown", outside);
      window.removeEventListener("keydown", escape);
    };
  }, [open]);

  return (
    <div ref={root} className="relative">
      <button
        type="button"
        aria-label="Pilihan lain"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
        className="btn btn-quiet btn-icon"
      >
        <MoreHorizontal size={17} />
      </button>
      {open && (
        <div role="menu" className="absolute right-0 z-20 mt-1.5 w-72 rounded-lg border border-line bg-raised p-1">
          {items.map((item, i) =>
            item ? (
              <button
                key={item.label}
                type="button"
                role="menuitem"
                disabled={item.disabled}
                onClick={() => {
                  setOpen(false);
                  item.run();
                }}
                className="flex w-full items-center gap-3 rounded-md px-3 py-2 text-left text-[13.5px] enabled:hover:bg-pressed"
              >
                <span className="text-soft">{item.icon}</span>
                {item.label}
              </button>
            ) : (
              <hr key={i} className="my-1 border-line" />
            )
          )}
        </div>
      )}
    </div>
  );
}
