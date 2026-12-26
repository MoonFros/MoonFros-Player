/// Cinematic timeline: buffered track, played track, intro/credits bands,
/// chapter ticks, hover/drag preview bubble and keyboard seeking. It is a
/// sibling overlay (never part of the video surface), so dragging it can never
/// move or resize the picture.

import { useRef, useState, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import type { OpenChapter, TimeRange } from "./types";
import { clamp, clock } from "./util";

export function Scrubber({
  position,
  duration,
  buffered,
  chapters = [],
  intro = null,
  credits = null,
  onPreview,
  onCommit,
  onScrubbingChange,
  disabled = false,
  compact = false,
  label = "Seek",
}: {
  position: number;
  duration: number;
  buffered: number;
  chapters?: OpenChapter[];
  intro?: TimeRange | null;
  credits?: TimeRange | null;
  onPreview: (position: number | null) => void;
  onCommit: (position: number) => void;
  onScrubbingChange?: (scrubbing: boolean) => void;
  disabled?: boolean;
  compact?: boolean;
  label?: string;
}) {
  const trackRef = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const activeId = useRef<number | null>(null);
  const [dragFrac, setDragFrac] = useState<number | null>(null);
  const [hoverFrac, setHoverFrac] = useState<number | null>(null);
  const safeDur = duration > 0 ? duration : 0;
  const played = safeDur > 0 ? clamp(position / safeDur, 0, 1) : 0;
  const loaded = safeDur > 0 ? clamp(Math.max(buffered, position) / safeDur, 0, 1) : 0;
  const shown = dragFrac ?? played;
  const previewFrac = dragFrac ?? hoverFrac;

  function fracFromEvent(e: ReactPointerEvent): number {
    const el = trackRef.current;
    if (!el) return 0;
    const rect = el.getBoundingClientRect();
    return clamp((e.clientX - rect.left) / Math.max(rect.width, 1), 0, 1);
  }

  function onPointerDown(e: ReactPointerEvent<HTMLDivElement>) {
    if (disabled || safeDur <= 0 || (e.pointerType === "mouse" && e.button !== 0)) return;
    e.stopPropagation();
    dragging.current = true;
    activeId.current = e.pointerId;
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      /* older webviews */
    }
    const frac = fracFromEvent(e);
    setDragFrac(frac);
    onScrubbingChange?.(true);
    onPreview(frac * safeDur);
  }

  function onPointerMove(e: ReactPointerEvent<HTMLDivElement>) {
    if (dragging.current && e.pointerId === activeId.current) {
      const frac = fracFromEvent(e);
      setDragFrac(frac);
      onPreview(frac * safeDur);
      return;
    }
    if (e.pointerType === "mouse" && safeDur > 0) {
      setHoverFrac(fracFromEvent(e));
    }
  }

  function finish(e: ReactPointerEvent<HTMLDivElement>, commit: boolean) {
    if (!dragging.current || e.pointerId !== activeId.current) return;
    dragging.current = false;
    activeId.current = null;
    const frac = fracFromEvent(e);
    setDragFrac(null);
    onScrubbingChange?.(false);
    if (commit && safeDur > 0) onCommit(frac * safeDur);
    else onPreview(null);
  }

  function onKeyDown(e: KeyboardEvent<HTMLDivElement>) {
    if (disabled || safeDur <= 0) return;
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") return;
    // The player's global keyboard map must not also seek on the same press.
    e.stopPropagation();
    e.preventDefault();
    const step = e.shiftKey || e.ctrlKey ? 30 : 5;
    let target = position;
    if (e.key === "ArrowLeft") target = position - step;
    else if (e.key === "ArrowRight") target = position + step;
    else if (e.key === "Home") target = 0;
    else if (e.key === "End") target = Math.max(0, safeDur - 0.5);
    onPreview(clamp(target, 0, safeDur));
    onCommit(clamp(target, 0, safeDur));
  }

  const pct = (sec: number) => (safeDur > 0 ? `${clamp(sec / safeDur, 0, 1) * 100}%` : "0%");
  const band = (range: TimeRange | null) => {
    if (!range || safeDur <= 0) return null;
    const start = clamp(range.start / safeDur, 0, 1);
    const end = clamp(range.end / safeDur, 0, 1);
    if (end - start <= 0.002) return null;
    return { left: `${start * 100}%`, width: `${(end - start) * 100}%` };
  };
  const introBand = band(intro);
  const creditsBand = band(credits);

  return (
    <div
      className={"mfp-scrub" + (compact ? " mfp-scrub-compact" : "") + (dragFrac != null ? " is-dragging" : "")}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <div
        ref={trackRef}
        className="mfp-scrub-track"
        role="slider"
        tabIndex={disabled ? -1 : 0}
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={Math.round(safeDur)}
        aria-valuenow={Math.round(position)}
        aria-valuetext={`${clock(position)} of ${clock(safeDur)}`}
        aria-disabled={disabled}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={(e) => finish(e, true)}
        onPointerCancel={(e) => finish(e, false)}
        onPointerLeave={() => { if (!dragging.current) setHoverFrac(null); }}
        onKeyDown={onKeyDown}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <span className="mfp-scrub-rail" />
        {safeDur > 0 && <span className="mfp-scrub-buffer" style={{ width: `${loaded * 100}%` }} />}
        {safeDur > 0 && <span className="mfp-scrub-played" style={{ width: `${shown * 100}%` }} />}
        <span className="mfp-scrub-bands" aria-hidden="true">
          {introBand && <span className="mfp-scrub-band intro" style={introBand} />}
          {creditsBand && <span className="mfp-scrub-band credits" style={creditsBand} />}
          {safeDur > 0 &&
            chapters.map((chapter) => (
              <span key={chapter.index} className="mfp-scrub-chapter" style={{ left: pct(chapter.start) }} />
            ))}
        </span>
        {safeDur > 0 && (
          <span className="mfp-scrub-thumb" style={{ left: `${shown * 100}%` }}>
            {previewFrac != null && safeDur > 0 && (
              <span className="mfp-scrub-bubble">{clock(previewFrac * safeDur)}</span>
            )}
          </span>
        )}
      </div>
    </div>
  );
}
