import { useEffect, useRef, useState } from "react";
import { Pause, Play } from "lucide-react";
import { api, on } from "../api";
import { player } from "../player";
import type {
  MeetingDetail,
  RecordingStatusPayload,
  Waveform,
} from "../types";
import { formatDuration } from "../types";

const HEIGHT = 112;
const FLAG_ROOM = 12;
const STEP = 3;
const BAR = 2;
const YOU = "#f4c84a";
const OTHER = "#7cc6ea";
const INK = "#f1f1ef";
const REC = "#ff4b45";

/** Draws at the element's real size and redraws when that changes. */
function useCanvas(draw: (ctx: CanvasRenderingContext2D, width: number) => void) {
  const ref = useRef<HTMLCanvasElement>(null);
  const latest = useRef(draw);
  latest.current = draw;

  const paint = useRef(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    const width = canvas.clientWidth;
    const dpr = window.devicePixelRatio || 1;
    if (canvas.width !== Math.round(width * dpr)) {
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(HEIGHT * dpr);
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, HEIGHT);
    latest.current(ctx, width);
  }).current;

  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    const observer = new ResizeObserver(paint);
    observer.observe(canvas);
    return () => observer.disconnect();
  }, [paint]);

  return [ref, paint] as const;
}

/** Loudness is heard logarithmically, so quiet speech must stay visible next to loud speech. */
const barHeight = (level: number, peak: number, room: number) =>
  level < 0.0008 ? 1 : Math.max(1.5, Math.pow(Math.min(1, level / peak), 0.55) * room);

interface Lanes {
  up: number[];
  /** Null when there was only one microphone. */
  down: number[] | null;
}

/** Without audio, the transcript still knows who spoke and when. */
function lanesFromSegments(detail: MeetingDetail, duration: number, n: number): Lanes {
  const up = new Array<number>(n).fill(0);
  const down = new Array<number>(n).fill(0);
  for (const seg of detail.segments) {
    const lane = seg.speaker === "other" ? down : up;
    const from = Math.floor((seg.start_ms / duration) * n);
    const to = Math.min(n, Math.ceil((seg.end_ms / duration) * n));
    for (let i = from; i < to; i++) lane[i] = 0.4;
  }
  const twoSided = detail.segments.some((s) => s.speaker !== "unknown");
  return { up, down: twoSided ? down : null };
}

function resample(values: number[], n: number): number[] {
  if (values.length === 0) return new Array<number>(n).fill(0);
  return Array.from({ length: n }, (_, i) => {
    const from = Math.floor((i * values.length) / n);
    const to = Math.max(from + 1, Math.floor(((i + 1) * values.length) / n));
    let max = 0;
    for (let k = from; k < to; k++) max = Math.max(max, values[k]);
    return max;
  });
}

function LaneNames({ single }: { single: boolean }) {
  if (single) return null;
  return (
    <div className="flex w-16 shrink-0 flex-col justify-around py-3 text-[12.5px] font-medium">
      <span className="text-you">Anda</span>
      <span className="text-other">Peserta</span>
    </div>
  );
}

/** The meeting as one strip: your voice above the line, everyone else below it. */
export function Tape({
  detail,
  onError,
}: {
  detail: MeetingDetail;
  onError: (msg: string) => void;
}) {
  const { meeting, segments, bookmarks } = detail;
  const [wave, setWave] = useState<Waveform | null>(null);
  const [playing, setPlaying] = useState(player.playing);
  const clock = useRef<HTMLSpanElement>(null);
  const slider = useRef<HTMLDivElement>(null);
  const hasAudio = !!meeting.audio_path;
  const duration = Math.max(
    meeting.duration_ms,
    segments.at(-1)?.end_ms ?? 0,
    1
  );

  useEffect(() => {
    setWave(null);
    if (!hasAudio) return;
    let stale = false;
    api
      .waveform(meeting.id, 1200)
      .then((w) => !stale && setWave(w))
      .catch(() => {});
    return () => {
      stale = true;
    };
  }, [meeting.id, hasAudio]);

  const cache = useRef<{ key: unknown[]; lanes: Lanes; peak: number } | null>(null);
  const lanesFor = (n: number) => {
    const key = [n, wave, segments, duration];
    if (!cache.current || key.some((k, i) => k !== cache.current!.key[i])) {
      const lanes = wave
        ? {
            up: resample(wave.mic, n),
            down: wave.loopback && resample(wave.loopback, n),
          }
        : lanesFromSegments(detail, duration, n);
      const peak = [...lanes.up, ...(lanes.down ?? [])].reduce(
        (a, b) => Math.max(a, b),
        0.02
      );
      cache.current = { key, lanes, peak };
    }
    return cache.current;
  };

  const [canvas, paint] = useCanvas((ctx, width) => {
    const n = Math.floor(width / STEP);
    const { lanes, peak } = lanesFor(n);
    const single = !lanes.down;
    const mid = FLAG_ROOM + (HEIGHT - FLAG_ROOM) / 2;
    const room = (HEIGHT - FLAG_ROOM) / 2 - 2;
    const head = (player.timeMs / duration) * width;
    const started = player.timeMs > 0;

    for (let i = 0; i < n; i++) {
      const x = i * STEP;
      ctx.globalAlpha = !started || x <= head ? 1 : 0.38;
      const up = barHeight(lanes.up[i], peak, room);
      ctx.fillStyle = single ? INK : YOU;
      if (single) {
        ctx.fillRect(x, mid - up, BAR, up * 2);
        continue;
      }
      ctx.fillRect(x, mid - 1 - up, BAR, up);
      ctx.fillStyle = OTHER;
      const down = barHeight(lanes.down![i], peak, room);
      ctx.fillRect(x, mid + 1, BAR, down);
    }
    ctx.globalAlpha = 1;

    ctx.fillStyle = INK;
    for (const b of bookmarks) {
      const x = Math.min(width - 1, (b.timestamp_ms / duration) * width);
      ctx.fillRect(x, 0, 1, HEIGHT);
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x + 9, 4);
      ctx.lineTo(x, 8);
      ctx.fill();
    }
    if (started) ctx.fillRect(Math.min(width - 2, head), FLAG_ROOM - 4, 2, HEIGHT);
  });

  useEffect(paint, [paint, wave, detail]);
  useEffect(() => {
    const update = () => {
      setPlaying(player.playing);
      if (clock.current) clock.current.textContent = formatDuration(player.timeMs);
      slider.current?.setAttribute("aria-valuenow", String(Math.round(player.timeMs / 1000)));
      paint();
    };
    update();
    return player.subscribe(update);
  }, [paint, meeting.id]);

  const seek = (ms: number) => {
    if (!hasAudio) return;
    player
      .playFrom(Math.max(0, Math.min(duration - 200, ms)))
      .catch((e) => onError(String(e)));
  };

  if (!hasAudio && segments.length === 0) return null;
  return (
    <div className="no-print">
      <div className="flex">
        <LaneNames
          single={wave ? !wave.loopback : segments.every((s) => s.speaker === "unknown")}
        />
        <div
          ref={slider}
          role={hasAudio ? "slider" : "img"}
          tabIndex={hasAudio ? 0 : undefined}
          aria-label={hasAudio ? "Posisi rekaman" : "Garis waktu pembicara"}
          aria-valuemin={hasAudio ? 0 : undefined}
          aria-valuemax={hasAudio ? Math.round(duration / 1000) : undefined}
          onClick={(e) => {
            const box = e.currentTarget.getBoundingClientRect();
            seek(((e.clientX - box.left) / box.width) * duration);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowRight") seek(player.timeMs + 5_000);
            if (e.key === "ArrowLeft") seek(player.timeMs - 5_000);
          }}
          className={`min-w-0 flex-1 rounded ${hasAudio ? "cursor-pointer" : ""}`}
        >
          <canvas ref={canvas} className="block w-full" style={{ height: HEIGHT }} />
        </div>
      </div>
      {hasAudio && (
        <div className="mt-2 flex items-center gap-3">
          <button
            type="button"
            className="btn btn-quiet btn-icon"
            aria-label={playing ? "Jeda" : "Putar rekaman"}
            onClick={() => player.toggle().catch((e) => onError(String(e)))}
          >
            {playing ? <Pause size={15} fill="currentColor" /> : <Play size={15} fill="currentColor" />}
          </button>
          <span className="din text-[15px] text-soft">
            <span ref={clock} className="text-ink">
              00:00
            </span>{" "}
            dari {formatDuration(duration)}
          </span>
        </div>
      )}
    </div>
  );
}

/** The same strip while it is being recorded. New sound enters on the right. */
export function LiveTape({ online }: { online: boolean }) {
  const history = useRef<{ mic: number; other: number }[]>([]);
  const clock = useRef<HTMLSpanElement>(null);
  const [micSilent, setMicSilent] = useState(false);
  const [pcSilent, setPcSilent] = useState(false);
  const loudest = useRef({ mic: 0, other: 0 });

  const [canvas, paint] = useCanvas((ctx, width) => {
    const mid = HEIGHT / 2;
    const n = Math.floor((width - 6) / STEP);
    const shown = history.current.slice(-n);
    const peak = Math.max(0.05, ...shown.map((s) => Math.max(s.mic, s.other)));
    shown.forEach((s, i) => {
      const x = width - 6 - (shown.length - i) * STEP;
      const up = barHeight(s.mic, peak, mid - 4);
      ctx.fillStyle = online ? YOU : INK;
      if (!online) {
        ctx.fillRect(x, mid - up, BAR, up * 2);
        return;
      }
      ctx.fillRect(x, mid - 1 - up, BAR, up);
      ctx.fillStyle = OTHER;
      ctx.fillRect(x, mid + 1, BAR, barHeight(s.other, peak, mid - 4));
    });
    ctx.fillStyle = REC;
    ctx.fillRect(width - 3, 0, 3, HEIGHT);
  });

  useEffect(() => {
    paint();
    const off = on<RecordingStatusPayload>("recording-tick", ({ levels }) => {
      if (!levels) return;
      history.current.push({ mic: levels.mic_rms, other: levels.loopback_rms });
      if (history.current.length > 2_000) history.current.splice(0, 1_000);
      const peak = loudest.current;
      peak.mic = Math.max(peak.mic, levels.mic_rms);
      peak.other = Math.max(peak.other, levels.loopback_rms);
      // Quiet while listening is normal. Total silence since the start is not.
      setMicSilent(levels.elapsed_ms > 8_000 && peak.mic < 0.002);
      setPcSilent(levels.elapsed_ms > 20_000 && peak.other < 0.0005);
      if (clock.current) clock.current.textContent = formatDuration(levels.elapsed_ms);
      paint();
    });
    return () => {
      off.then((f) => f());
    };
  }, [paint]);

  return (
    <div>
      <div className="mb-3 flex items-center gap-3">
        <span className="rec-dot" />
        <span ref={clock} className="din text-[40px] leading-none font-semibold">
          00:00
        </span>
      </div>
      <div className="flex">
        <LaneNames single={!online} />
        <canvas
          ref={canvas}
          className="block min-w-0 flex-1"
          style={{ height: HEIGHT }}
          aria-hidden
        />
      </div>
      {micSilent && (
        <p role="alert" className="mt-3 text-[13px] text-rec">
          Belum ada suara dari mikrofon. Cek apakah mikrofon dibisukan atau salah
          perangkat di Setelan Suara Windows.
        </p>
      )}
      {online && pcSilent && (
        <p role="status" className="mt-3 max-w-[640px] text-[13px] text-soft">
          Belum ada suara peserta. Yang direkam adalah speaker default Windows, jadi
          pastikan aplikasi rapat memakai speaker atau headset yang sama.
        </p>
      )}
    </div>
  );
}
