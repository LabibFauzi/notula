import { useEffect, useRef, useState } from "react";
import { Flag, Maximize2, Square } from "lucide-react";
import { api, on } from "../api";
import type { RecordingStatusPayload } from "../types";
import { formatDuration } from "../types";

export function FloatingBar() {
  const clock = useRef<HTMLSpanElement>(null);
  const you = useRef<HTMLSpanElement>(null);
  const other = useRef<HTMLSpanElement>(null);
  const [marked, setMarked] = useState(false);

  useEffect(() => {
    let timer = 0;
    const level = (rms: number) => `scaleX(${Math.min(1, Math.pow(rms / 0.12, 0.55))})`;
    const tick = on<RecordingStatusPayload>("recording-tick", ({ levels }) => {
      if (!levels) return;
      if (clock.current) clock.current.textContent = formatDuration(levels.elapsed_ms);
      if (you.current) you.current.style.transform = level(levels.mic_rms);
      if (other.current) other.current.style.transform = level(levels.loopback_rms);
    });
    const mark = on("bookmark-added", () => {
      setMarked(true);
      clearTimeout(timer);
      timer = window.setTimeout(() => setMarked(false), 1_200);
    });
    return () => {
      clearTimeout(timer);
      tick.then((f) => f());
      mark.then((f) => f());
    };
  }, []);

  return (
    <div
      data-tauri-drag-region
      className="flex h-full items-center gap-2 border border-line px-3 select-none"
    >
      <span className="rec-dot pointer-events-none" />
      <span ref={clock} className="din pointer-events-none text-[17px] font-semibold">
        00:00
      </span>
      <span className="pointer-events-none mx-1 flex min-w-0 flex-1 flex-col gap-1" aria-hidden>
        <span ref={you} className="h-[3px] origin-left scale-x-0 bg-you" />
        <span ref={other} className="h-[3px] origin-left scale-x-0 bg-other" />
      </span>
      <button
        type="button"
        onClick={() => api.addBookmark("Momen penting").catch(() => {})}
        title="Tandai momen (Ctrl+Shift+M)"
        className="btn btn-quiet !min-h-[30px] !px-2.5"
      >
        <Flag size={13} fill={marked ? "currentColor" : "none"} />
        {marked ? "Ditandai" : "Tandai"}
      </button>
      <button
        type="button"
        onClick={() => api.toggleFloatingBar(false)}
        aria-label="Buka jendela utama"
        className="btn btn-quiet !min-h-[30px] w-[30px] !p-0"
      >
        <Maximize2 size={13} />
      </button>
      <button
        type="button"
        onClick={() => api.stopRecording().catch(() => {})}
        className="btn btn-rec !min-h-[30px] !px-2.5"
      >
        <Square size={10} fill="currentColor" /> Stop
      </button>
    </div>
  );
}
