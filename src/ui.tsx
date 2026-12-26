import { useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { artwork } from "./artwork";

/* -------------------------------------------------------------------------- */
/* Frameless window controls                                                  */
/* -------------------------------------------------------------------------- */

export function WindowControls() {
  const [maximized, setMaximized] = useState(false);
  useEffect(() => {
    let alive = true;
    const sync = async () => {
      try {
        const value = await getCurrentWindow().isMaximized();
        if (alive) setMaximized(value);
      } catch {
        /* browser preview has no native window */
      }
    };
    void sync();
    window.addEventListener("resize", sync);
    return () => {
      alive = false;
      window.removeEventListener("resize", sync);
    };
  }, []);

  async function action(kind: "min" | "max" | "close") {
    try {
      const window = getCurrentWindow();
      if (kind === "min") await window.minimize();
      else if (kind === "max") {
        await window.toggleMaximize();
        setMaximized((value) => !value);
      } else await window.close();
    } catch {
      /* browser preview has no native window */
    }
  }

  return (
    <div className="mf-win-controls">
      <button title="Minimize" onClick={() => void action("min")}><span>&#8722;</span></button>
      <button title={maximized ? "Restore" : "Maximize"} onClick={() => void action("max")}>
        <span className={maximized ? "mf-restore" : "mf-maximize"}>{maximized ? "❐" : "□"}</span>
      </button>
      <button className="mf-win-close" title="Close" onClick={() => void action("close")}><span>&#10005;</span></button>
    </div>
  );
}


/* -------------------------------------------------------------------------- */
/* Icons                                                                      */
/* -------------------------------------------------------------------------- */

export type IconName =
  | "play"
  | "pause"
  | "plus"
  | "check"
  | "info"
  | "search"
  | "left"
  | "right"
  | "volume"
  | "mute"
  | "fullscreen"
  | "exitfullscreen"
  | "pip"
  | "forward"
  | "rewind"
  | "settings"
  | "close"
  | "back"
  | "next"
  | "prev"
  | "subs"
  | "audio"
  | "folder"
  | "spark"
  | "list"
  | "keys"
  | "fix"
  | "share"
  | "episodes"
  | "home"
  | "tv"
  | "film"
  | "clock"
  | "heart"
  | "star"
  | "user"
  | "lock"
  | "unlock"
  | "rotate"
  | "more"
  | "wand"
  | "trash";

const PATHS: Record<IconName, string> = {
  play: "M8 5v14l11-7z",
  pause: "M6 5h4v14H6zm8 0h4v14h-4z",
  plus: "M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z",
  check: "M9 16.2 4.8 12l-1.4 1.4L9 19 21 7l-1.4-1.4z",
  info: "M11 7h2v2h-2zm0 4h2v6h-2zm1-9a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 18a8 8 0 1 1 0-16 8 8 0 0 1 0 16z",
  search: "M15.5 14h-.8l-.3-.3a6.5 6.5 0 1 0-.7.7l.3.3v.8l5 5 1.5-1.5zm-6 0a4.5 4.5 0 1 1 0-9 4.5 4.5 0 0 1 0 9z",
  left: "M15.4 7.4 14 6l-6 6 6 6 1.4-1.4L10.8 12z",
  right: "M8.6 7.4 10 6l6 6-6 6-1.4-1.4L13.2 12z",
  volume: "M3 9v6h4l5 5V4L7 9zm13.5 3a4.5 4.5 0 0 0-2.5-4v8a4.5 4.5 0 0 0 2.5-4zM14 3.2v2.1a7 7 0 0 1 0 13.4v2.1a9 9 0 0 0 0-17.6z",
  mute: "M3 9v6h4l5 5V4L7 9zm13.6 3 2.1-2.1-1.4-1.4-2.1 2.1L13 8.5 11.6 10l2.1 2-2.1 2.1 1.4 1.4 2.1-2.1 2.1 2.1 1.4-1.4z",
  fullscreen: "M7 14H5v5h5v-2H7zm-2-4h2V7h3V5H5zm12 7h-3v2h5v-5h-2zM14 5v2h3v3h2V5z",
  exitfullscreen: "M5 16h3v3h2v-5H5zm3-8H5v2h5V5H8zm6 11h2v-3h3v-2h-5zm2-11V5h-2v5h5V8z",
  pip: "M19 11h-8v6h8zm4-7H1v16h22zm-2 14H3V6h18z",
  forward: "M4 6v12l7-6zM12 6v12l7-6z",
  rewind: "M20 6v12l-7-6zM12 6v12l-7-6z",
  settings:
    "M19.4 13a7.8 7.8 0 0 0 0-2l2-1.6-2-3.4-2.4 1a8 8 0 0 0-1.7-1L15 3H9l-.3 2a8 8 0 0 0-1.7 1l-2.4-1-2 3.4L4.6 11a7.8 7.8 0 0 0 0 2l-2 1.6 2 3.4 2.4-1a8 8 0 0 0 1.7 1l.3 2h6l.3-2a8 8 0 0 0 1.7-1l2.4 1 2-3.4zM12 15.5a3.5 3.5 0 1 1 0-7 3.5 3.5 0 0 1 0 7z",
  close: "M18.3 5.7 12 12l6.3 6.3-1.4 1.4L10.6 13.4 4.3 19.7 2.9 18.3 9.2 12 2.9 5.7l1.4-1.4 6.3 6.3 6.3-6.3z",
  back: "M20 11H7.8l5.6-5.6L12 4l-8 8 8 8 1.4-1.4L7.8 13H20z",
  next: "M6 18l8.5-6L6 6v12zm2.5-6L9 15l4-3-4-3zM16 6v12h2V6z",
  prev: "M18 6l-8.5 6L18 18V6zm-2.5 6L15 9l-4 3 4 3zM6 6v12H4V6z",
  subs: "M20 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2zm0 14H4V6h16zM6 10h8v2H6zm0 4h12v2H6z",
  audio: "M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zm7 9a7 7 0 0 1-14 0H3a9 9 0 0 0 8 8.9V23h2v-2.1A9 9 0 0 0 21 12z",
  folder: "M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8z",
  spark: "m12 2 1.9 6.1L20 10l-6.1 1.9L12 18l-1.9-6.1L4 10l6.1-1.9zm7 14 .8 2.2L22 19l-2.2.8L19 22l-.8-2.2L16 19l2.2-.8z",
  list: "M3 5h18v2H3zm0 6h18v2H3zm0 6h12v2H3zm14-2 5 3-5 3z",
  keys: "M7 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8zm0 6a2 2 0 1 1 0-4 2 2 0 0 1 0 4zm4-2h10v2H11zm0 4h10v2H11zm0-8h10v2H11z",
  fix: "M19.4 13a7.8 7.8 0 0 0 0-2l2-1.6-2-3.4-2.4 1a8 8 0 0 0-1.7-1L15 3H9l-.3 2a8 8 0 0 0-1.7 1l-2.4-1-2 3.4L4.6 11a7.8 7.8 0 0 0 0 2l-2 1.6 2 3.4 2.4-1a8 8 0 0 0 1.7 1l.3 2h6l.3-2a8 8 0 0 0 1.7-1l2.4 1 2-3.4zM12 15.5a3.5 3.5 0 1 1 0-7 3.5 3.5 0 0 1 0 7z",
  share:
    "M18 16.08c-.76 0-1.44.3-1.96.77L8.91 12.7c.05-.23.09-.46.09-.7s-.04-.47-.09-.7l7.05-4.11c.54.5 1.25.81 2.04.81 1.66 0 3-1.34 3-3s-1.34-3-3-3-3 1.34-3 3c0 .24.04.47.09.7L8.04 9.81C7.5 9.31 6.79 9 6 9c-1.66 0-3 1.34-3 3s1.34 3 3 3c.79 0 1.5-.31 2.04-.81l7.12 4.16c-.05.21-.08.43-.08.65 0 1.61 1.31 2.92 2.92 2.92s2.92-1.31 2.92-2.92-1.31-2.92-2.92-2.92z",
  episodes: "M3 5h18v2H3zm0 5h18v2H3zm0 5h18v2H3zm0 5h12v2H3z",
  home: "M12 3 2 12h3v9h6v-6h2v6h6v-9h3z",
  tv: "M21 3H3a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h18a2 2 0 0 0 2-2V5a2 2 0 0 0-2-2zm0 14H3V5h18zM7 21h10v-2H7z",
  film: "M18 4v16h2V4zM4 4v16h2V4zm3 0v16h10V4zm2 2h6v3H9zm0 5h6v3H9zm0 5h6v2H9z",
  clock: "M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20zm0 18a8 8 0 1 1 0-16 8 8 0 0 1 0 16zm1-13h-2v6l5 3 1-1.7-4-2.3z",
  heart: "M12 21 4.3 13.3a4.6 4.6 0 0 1 6.5-6.5l1.2 1.2 1.2-1.2a4.6 4.6 0 0 1 6.5 6.5z",
  star: "m12 2 3 6.6 7 .9-5.2 4.9 1.3 7L12 18l-6.1 3.4 1.3-7L2 9.5l7-.9z",
  user: "M12 12a5 5 0 1 0 0-10 5 5 0 0 0 0 10zm0 2c-4.4 0-8 2.4-8 5.5V21h16v-1.5c0-3.1-3.6-5.5-8-5.5z",
  lock: "M18 8h-1V6c0-2.76-2.24-5-5-5S7 3.24 7 6v2H6c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V10c0-1.1-.9-2-2-2zm-6 9c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2zm3.1-9H8.9V6c0-1.71 1.39-3.1 3.1-3.1 1.71 0 3.1 1.39 3.1 3.1v2z",
  unlock: "M18 8h-1V6c0-2.76-2.24-5-5-5-2.28 0-4.27 1.54-4.84 3.75-.16.62.22 1.25.87 1.25.42 0 .8-.27.92-.67C9.38 4.11 10.6 3 12 3c1.66 0 3 1.34 3 3v2H6c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2V10c0-1.1-.9-2-2-2zm-6 9c-1.1 0-2-.9-2-2s.9-2 2-2 2 .9 2 2-.9 2-2 2z",
  rotate: "M16.48 2.52c3.27 1.55 5.61 4.72 5.97 8.48h1.5C23.44 4.84 18.29 0 12 0l-.66.03 3.81 3.81 1.33-1.32zM10.23 1.75c-.59-.59-1.54-.59-2.12 0L1.75 8.11c-.59.59-.59 1.54 0 2.12l12.02 12.02c.59.59 1.54.59 2.12 0l6.36-6.36c.59-.59.59-1.54 0-2.12L10.23 1.75zm4.6 19.44L2.81 9.17l6.36-6.36 12.02 12.02-6.36 6.36zM7.52 21.48C4.25 19.94 1.91 16.76 1.55 13H.05C.56 19.16 5.71 24 12 24l.66-.03-3.81-3.81-1.33 1.32z",
  more: "M6 10c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm12 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm-6 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2z",
  wand: "M19 9l1.25-2.75L23 5l-2.75-1.25L19 1l-1.25 2.75L15 5l2.75 1.25L19 9zm-7.5.5L9 4 6.5 9.5 1 12l5.5 2.5L9 20l2.5-5.5L17 12l-5.5-2.5zM19 15l-1.25 2.75L15 19l2.75 1.25L19 23l1.25-2.75L23 19l-2.75-1.25L19 15z",
  trash: "M6 19c0 1.1.9 2 2 2h8c1.1 0 2-.9 2-2V7H6v12zM19 4h-3.5l-1-1h-5l-1 1H5v2h14V4z",
};

export function Icon({
  name,
  size = 18,
  className = "",
}: {
  name: IconName;
  size?: number;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 24 24"
      width={size}
      height={size}
      className={className}
      fill="currentColor"
      aria-hidden="true"
    >
      <path d={PATHS[name]} />
    </svg>
  );
}

/* -------------------------------------------------------------------------- */
/* Hover preview                                                              */
/* -------------------------------------------------------------------------- */

export type PreviewAction = {
  label: string;
  onClick: () => void;
  primary?: boolean;
  icon?: IconName;
};

export type PreviewData = {
  title: string;
  image: string | null;
  meta: string;
  overview?: string | null;
  badges?: string[];
  progress?: number;
  note?: string;
  episodes?: { label: string; title: string }[];
  actions: PreviewAction[];
};

export function HoverPreview({
  data,
  anchor,
  onClose,
  onKeep,
}: {
  data: PreviewData;
  anchor: DOMRect;
  onClose: () => void;
  onKeep: () => void;
}) {
  const width = 360;
  let left = anchor.left + anchor.width / 2 - width / 2;
  left = Math.max(14, Math.min(left, window.innerWidth - width - 14));
  const height = 430;
  let top = anchor.top - height / 2;
  if (top < 72) top = anchor.bottom + 10;
  if (top + height > window.innerHeight - 12) top = window.innerHeight - height - 12;

  return createPortal(
    <div
      className="mf-hover-card"
      style={{ left, top, width }}
      onMouseEnter={onKeep}
      onMouseLeave={onClose}
    >
      <div className="relative aspect-video overflow-hidden bg-[#11162a]">
        {data.image ? (
          <img
            src={artwork(data.image) ?? undefined}
            alt=""
            className="h-full w-full object-cover object-center opacity-90"
            referrerPolicy="no-referrer"
          />
        ) : (
          <div className="flex h-full items-center justify-center bg-gradient-to-br from-[#1b2340] to-[#0a0d17] text-4xl font-bold text-white/15">
            {data.title.slice(0, 1).toUpperCase()}
          </div>
        )}
        <div className="absolute inset-0 bg-gradient-to-t from-[#0b0e18] via-[#0b0e18]/10 to-transparent" />
        <div className="absolute bottom-3 left-3 right-3">
          <div className="text-base font-semibold leading-tight text-white drop-shadow">
            {data.title}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-2 text-[11px] text-white/70">
            <span>{data.meta}</span>
            {data.badges?.slice(0, 3).map((b) => (
              <span key={b} className="rounded border border-white/25 px-1.5 py-0.5 text-[9px] uppercase">
                {b}
              </span>
            ))}
          </div>
        </div>
      </div>
      <div className="p-4">
        <div className="flex flex-wrap gap-2">
          {data.actions.map((a) => (
            <button
              key={a.label}
              onClick={a.onClick}
              title={a.label}
              className={
                a.primary
                  ? "mf-btn-primary flex items-center gap-1.5 px-3 py-1.5 text-[11px]"
                  : "mf-btn-icon flex items-center gap-1.5 px-2.5 py-1.5 text-[11px]"
              }
            >
              {a.icon && <Icon name={a.icon} size={14} />}
              {a.label}
            </button>
          ))}
        </div>
        {typeof data.progress === "number" && data.progress > 0 && data.progress < 100 && (
          <div className="mt-3 h-1 w-full overflow-hidden rounded-full bg-white/10">
            <div className="h-full bg-[var(--mf-accent)]" style={{ width: `${data.progress}%` }} />
          </div>
        )}
        {data.note && <p className="mt-2 text-[11px] text-[var(--mf-text-3)]">{data.note}</p>}
        {data.overview && (
          <p className="mf-clamp-3 mt-2 text-[11px] leading-relaxed text-[var(--mf-text-2)]">
            {data.overview}
          </p>
        )}
        {data.episodes && data.episodes.length > 0 && (
          <div className="mt-3 border-t border-[var(--mf-line)] pt-2">
            <div className="mb-1 text-[10px] uppercase tracking-widest text-[var(--mf-text-4)]">
              Episodes
            </div>
            {data.episodes.slice(0, 3).map((e) => (
              <div key={e.label} className="flex gap-2 py-0.5 text-[11px]">
                <span className="w-12 shrink-0 font-mono text-[var(--mf-accent)]">{e.label}</span>
                <span className="truncate text-[var(--mf-text-2)]">{e.title}</span>
              </div>
            ))}
          </div>
        )}
      </div>
    </div>,
    document.body
  );
}

/* -------------------------------------------------------------------------- */
/* Cards and rows                                                             */
/* -------------------------------------------------------------------------- */

export type MediaCardData = {
  key: string;
  title: string;
  image: string | null;
  meta?: string;
  badges?: string[];
  progress?: number;
  rank?: number;
  landscape?: boolean;
  onClick: () => void;
  preview?: PreviewData;
};

function CardSurface({
  item,
  onEnter,
  onLeave,
}: {
  item: MediaCardData;
  onEnter: (rect: DOMRect) => void;
  onLeave: () => void;
}) {
  return (
    <button
      onClick={item.onClick}
      onMouseEnter={(e) => onEnter(e.currentTarget.getBoundingClientRect())}
      onMouseLeave={onLeave}
      onFocus={(e) => onEnter(e.currentTarget.getBoundingClientRect())}
      onBlur={onLeave}
      title={item.title}
      className={`mf-card ${item.landscape ? "mf-card-landscape" : "mf-card-poster"}`}
    >
      <div className="mf-card-image">
        {item.image ? (
          <img src={artwork(item.image) ?? undefined} alt="" loading="lazy" referrerPolicy="no-referrer" />
        ) : (
          <div className="mf-card-fallback">{item.title.slice(0, 1).toUpperCase()}</div>
        )}
      </div>
      <div className="mf-card-shade" />
      {item.rank != null && <span className="mf-rank">{item.rank}</span>}
      {item.badges && item.badges.length > 0 && (
        <span className="mf-card-badges">
          {item.badges.slice(0, 2).map((b) => (
            <em key={b}>{b}</em>
          ))}
        </span>
      )}
      <span className="mf-card-play">
        <Icon name="play" size={18} />
      </span>
      <div className="mf-card-caption">
        <span className="truncate">{item.title}</span>
        {item.meta && <small className="truncate">{item.meta}</small>}
      </div>
      {typeof item.progress === "number" && item.progress > 0 && (
        <span className="mf-card-progress">
          <i style={{ width: `${Math.min(100, item.progress)}%` }} />
        </span>
      )}
    </button>
  );
}

export function MediaRow({
  title,
  items,
  variant = "poster",
  onSeeAll,
  subtitle,
}: {
  title: string;
  items: MediaCardData[];
  variant?: "poster" | "landscape" | "ranked";
  onSeeAll?: () => void;
  subtitle?: string;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [anchor, setAnchor] = useState<{ rect: DOMRect; preview: PreviewData } | null>(null);
  const timer = useRef<number | null>(null);
  const closeTimer = useRef<number | null>(null);
  if (items.length === 0) return null;

  const clearTimers = () => {
    if (timer.current) window.clearTimeout(timer.current);
    if (closeTimer.current) window.clearTimeout(closeTimer.current);
    timer.current = null;
    closeTimer.current = null;
  };
  const schedule = (rect: DOMRect, preview?: PreviewData) => {
    clearTimers();
    setAnchor(null);
    if (!preview) return;
    timer.current = window.setTimeout(() => setAnchor({ rect, preview }), 300);
  };
  const cancel = () => {
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = null;
    // Give the pointer time to travel from the card onto the preview.
    closeTimer.current = window.setTimeout(() => setAnchor(null), 220);
  };
  const scroll = (direction: number) => {
    scroller.current?.scrollBy({ left: direction * (scroller.current.clientWidth * 0.82), behavior: "smooth" });
  };

  return (
    <section className="mf-row">
      <div className="mf-row-head">
        <div className="flex items-baseline gap-3">
          <h2>{title}</h2>
          {subtitle && <span>{subtitle}</span>}
        </div>
        <div className="flex items-center gap-1">
          {onSeeAll && (
            <button onClick={onSeeAll} className="mf-link">
              See all <Icon name="right" size={13} />
            </button>
          )}
          <button className="mf-round" title={`Scroll ${title} left`} onClick={() => scroll(-1)}>
            <Icon name="left" size={18} />
          </button>
          <button className="mf-round" title={`Scroll ${title} right`} onClick={() => scroll(1)}>
            <Icon name="right" size={18} />
          </button>
        </div>
      </div>
      <div className="mf-row-track" ref={scroller}>
        {items.map((item) => (
          <CardSurface
            key={item.key}
            item={{
              ...item,
              landscape: variant === "landscape" || variant === "ranked",
              rank: variant === "ranked" ? item.rank : undefined,
            }}
            onEnter={(rect) => schedule(rect, item.preview)}
            onLeave={cancel}
          />
        ))}
      </div>
      {anchor && (
        <HoverPreview
          data={anchor.preview}
          anchor={anchor.rect}
          onClose={() => setAnchor(null)}
          onKeep={() => {
            if (closeTimer.current) window.clearTimeout(closeTimer.current);
            closeTimer.current = null;
          }}
        />
      )}
    </section>
  );
}

/* -------------------------------------------------------------------------- */
/* Hero                                                                       */
/* -------------------------------------------------------------------------- */

export type HeroSlide = {
  key: string;
  title: string;
  image: string | null;
  eyebrow?: string;
  badges?: string[];
  meta: string[];
  overview?: string | null;
  primaryLabel: string;
  onPrimary: () => void;
  onInfo: () => void;
};

export function Hero({ slides, interval = 9000 }: { slides: HeroSlide[]; interval?: number }) {
  const [index, setIndex] = useState(0);
  const [paused, setPaused] = useState(false);
  const dragStart = useRef<number | null>(null);
  const count = slides.length;
  useEffect(() => {
    if (paused || count < 2) return;
    const id = window.setInterval(() => setIndex((i) => (i + 1) % count), interval);
    return () => window.clearInterval(id);
  }, [paused, count, interval]);
  if (count === 0) return null;
  const slide = slides[index % count];

  return (
    <section
      className="mf-hero"
      onMouseEnter={() => setPaused(true)}
      onMouseLeave={() => setPaused(false)}
      onPointerDown={(e) => { dragStart.current = e.clientX; }}
      onPointerUp={(e) => {
        if (dragStart.current == null) return;
        const dx = e.clientX - dragStart.current;
        dragStart.current = null;
        if (Math.abs(dx) < 40 || count < 2) return;
        setIndex((i) => (i + (dx < 0 ? 1 : -1) + count) % count);
      }}
      onPointerCancel={() => { dragStart.current = null; }}
    >
      {slide.image ? (
        <img src={artwork(slide.image) ?? undefined} alt="" className="mf-hero-image" referrerPolicy="no-referrer" />
      ) : (
        <div className="mf-hero-image mf-hero-empty" />
      )}
      <div className="mf-hero-vignette" />
      <div className="mf-hero-content">
        <div className="mf-eyebrow">
          <Icon name="spark" size={13} /> {slide.eyebrow ?? "Featured in your library"}
        </div>
        <h1>{slide.title}</h1>
        {slide.badges && slide.badges.length > 0 && (
          <div className="mf-hero-badges">
            {slide.badges.slice(0, 4).map((b) => <span key={b}>{b}</span>)}
          </div>
        )}
        <div className="mf-hero-meta">
          {slide.meta.filter(Boolean).map((m) => (
            <span key={m}>{m}</span>
          ))}
        </div>
        {slide.overview && <p className="mf-clamp-3">{slide.overview}</p>}
        <div className="mt-5 flex flex-wrap gap-3">
          <button className="mf-btn-primary" onClick={slide.onPrimary}>
            <Icon name="play" size={18} /> {slide.primaryLabel}
          </button>
          <button className="mf-btn-glass" onClick={slide.onInfo}>
            <Icon name="info" size={17} /> Details
          </button>
        </div>
      </div>
      {count > 1 && (
        <div className="mf-hero-dots">
          {slides.map((s, i) => (
            <button
              key={s.key}
              className={i === index ? "on" : ""}
              title={`Show ${s.title}`}
              onClick={() => setIndex(i)}
            />
          ))}
        </div>
      )}
    </section>
  );
}

/* -------------------------------------------------------------------------- */
/* Alphabet jump bar                                                          */
/* -------------------------------------------------------------------------- */

export function AlphabetIndex({
  letters,
  onPick,
}: {
  letters: string[];
  onPick: (letter: string) => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  if (letters.length === 0) return null;

  const pickAt = (clientY: number) => {
    const el = ref.current;
    if (!el) return;
    const rect = el.getBoundingClientRect();
    const index = Math.floor(((clientY - rect.top) / rect.height) * letters.length);
    const letter = letters[Math.max(0, Math.min(letters.length - 1, index))];
    if (letter) onPick(letter);
  };

  return (
    <div
      ref={ref}
      className="mf-az-index"
      title="Drag to jump through titles"
      onPointerDown={(e) => {
        e.currentTarget.setPointerCapture(e.pointerId);
        pickAt(e.clientY);
      }}
      onPointerMove={(e) => {
        if (e.buttons !== 0) pickAt(e.clientY);
      }}
      onPointerUp={(e) => e.currentTarget.releasePointerCapture(e.pointerId)}
      onPointerCancel={(e) => e.currentTarget.releasePointerCapture(e.pointerId)}
    >
      {letters.map((letter) => (
        <button key={letter} onClick={() => onPick(letter)} tabIndex={-1}>
          {letter}
        </button>
      ))}
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* App chrome: fixed rail + top bar                                           */
/* -------------------------------------------------------------------------- */

export type SearchItem = {
  key: string;
  title: string;
  subtitle: string;
  image: string | null;
  onSelect: () => void;
};

export type NavItem = { id: string; label: string; icon: IconName };

export function AppChrome({
  items,
  active,
  onNavigate,
  searchItems,
  profiles,
  activeProfile,
  onProfile,
  onNewProfile,
  onAddFolder,
  onOpenPlayerHelp,
  searchQuery,
  searchOpen,
  onSearchQuery,
  onSearchOpen,
  children,
}: {
  items: NavItem[];
  active: string;
  onNavigate: (id: string) => void;
  searchItems: SearchItem[];
  profiles: { id: number; name: string }[];
  activeProfile: number | null;
  onProfile: (id: number) => void;
  onNewProfile: () => void;
  onAddFolder: () => void;
  onOpenPlayerHelp: () => void;
  /** Optional controlled search state, owned by the shell so Back can reopen a search. */
  searchQuery?: string;
  searchOpen?: boolean;
  onSearchQuery?: (value: string) => void;
  onSearchOpen?: (open: boolean) => void;
  children: ReactNode;
}) {
  const [queryState, setQueryState] = useState("");
  const [openState, setOpenState] = useState(false);
  const query = searchQuery ?? queryState;
  const open = searchOpen ?? openState;
  const setQuery = onSearchQuery ?? setQueryState;
  const setOpen = onSearchOpen ?? setOpenState;
  const results = query.trim()
    ? searchItems
        .filter((i) => `${i.title} ${i.subtitle}`.toLowerCase().includes(query.trim().toLowerCase()))
        .slice(0, 8)
    : [];
  const profile = profiles.find((p) => p.id === activeProfile);
  const initial = (profile?.name ?? "M").slice(0, 1).toUpperCase();
  const [collapsed, setCollapsed] = useState(() => {
    try {
      return window.localStorage.getItem("mf-rail-collapsed") === "1";
    } catch {
      return false;
    }
  });
  const toggleRail = () => {
    setCollapsed((value) => {
      try {
        window.localStorage.setItem("mf-rail-collapsed", value ? "0" : "1");
      } catch {
        /* storage is optional */
      }
      return !value;
    });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
      if (e.key === "/" && (e.target as HTMLElement)?.tagName !== "INPUT") {
        e.preventDefault();
        document.getElementById("mf-search")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="mf-app">
      <aside className={`mf-rail ${collapsed ? "collapsed" : ""}`}>
        <div className="mf-rail-top">
          <button className="mf-rail-brand" onClick={() => onNavigate("home")} title="MoonFros home">
            <span className="mf-brand-mark">M</span>
            {!collapsed && <span className="mf-brand-name">MOONFROS</span>}
          </button>
          <button className="mf-round" onClick={toggleRail} title={collapsed ? "Expand sidebar" : "Collapse sidebar"}>
            <Icon name={collapsed ? "right" : "left"} size={16} />
          </button>
        </div>

        <nav className="mf-rail-nav">
          {items.map((item) => (
            <button
              key={item.id}
              className={`mf-rail-item ${active === item.id ? "on" : ""}`}
              onClick={() => onNavigate(item.id)}
              title={item.label}
            >
              <Icon name={item.icon} size={19} />
              {!collapsed && <span>{item.label}</span>}
            </button>
          ))}
        </nav>

        <div className="mf-rail-foot">
          <button className="mf-rail-item" onClick={onAddFolder} title="Add a folder">
            <Icon name="folder" size={19} />
            {!collapsed && <span>Add folder</span>}
          </button>
          <div className="mf-rail-profile">
            <span className="mf-avatar">{initial}</span>
            {!collapsed && (
              <>
                <select
                  value={activeProfile ?? ""}
                  onChange={(e) => onProfile(Number(e.target.value))}
                  title="Active profile"
                >
                  {profiles.map((p) => <option key={p.id} value={p.id}>{p.name}</option>)}
                </select>
                <button className="mf-mini-add" title="New profile" onClick={onNewProfile}>
                  <Icon name="plus" size={13} />
                </button>
              </>
            )}
          </div>
          {!collapsed && <div className="mf-rail-sign">MOONFROS <span>PLAYER</span></div>}
          {!collapsed && <div className="mf-rail-maker">Tentuitive Studios</div>}
        </div>
      </aside>

      <div className="mf-workspace">
        <header className="mf-topbar">
          <div className="mf-drag" data-tauri-drag-region="true">
            <span>MoonFros Player</span>
          </div>
          <div className="mf-search mf-search-wide">
            <Icon name="search" size={17} />
            <input
              id="mf-search"
              value={query}
              onChange={(e) => { setQuery(e.target.value); setOpen(true); }}
              onFocus={() => setOpen(true)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && results[0]) {
                  results[0].onSelect();
                  setOpen(false);
                  setQuery("");
                }
              }}
              placeholder="Search titles, episodes, paths"
              title="Search the library ( / )"
            />
            {open && query.trim() && (
              <div className="mf-search-results">
                {results.length === 0 ? (
                  <div className="px-3 py-3 text-xs text-[var(--mf-text-3)]">No matches in the library.</div>
                ) : (
                  results.map((r) => (
                    <button
                      key={r.key}
                      onClick={() => { r.onSelect(); setOpen(false); setQuery(""); }}
                    >
                      <span className="h-10 w-7 shrink-0 overflow-hidden rounded bg-white/10">
                        {r.image && <img src={artwork(r.image) ?? undefined} alt="" className="h-full w-full object-cover" referrerPolicy="no-referrer" />}
                      </span>
                      <span className="min-w-0 flex-1 text-left">
                        <span className="block truncate text-xs text-[var(--mf-text)]">{r.title}</span>
                        <span className="block truncate text-[10px] text-[var(--mf-text-3)]">{r.subtitle}</span>
                      </span>
                    </button>
                  ))
                )}
              </div>
            )}
          </div>
          <div className="mf-topbar-actions">
            <button className="mf-round" title="Keyboard shortcuts" onClick={onOpenPlayerHelp}>
              <Icon name="keys" size={17} />
            </button>
            <button className="mf-avatar" title={profile?.name ?? "Profile"} onClick={() => void onProfile(activeProfile ?? 0)}>
              {initial}
            </button>
            <WindowControls />
          </div>
        </header>
        <main className="mf-main">{children}</main>
      </div>
    </div>
  );
}
