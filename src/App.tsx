import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { brand } from "./brand";

type ParsedInfo = {
  file_name: string;
  title: string;
  kind: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  episode_end: number | null;
  absolute_episode: number | null;
  release_group: string | null;
  resolution: string | null;
  video_codec: string | null;
  audio_codec: string | null;
  source: string | null;
  hdr: string | null;
  edition: string | null;
  is_anime: boolean;
  is_ova: boolean;
  is_extra: boolean;
  flags: string[];
  confidence: number;
};

type PlayerStatus = {
  open: boolean;
  path: string;
  title: string;
  kind: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  paused: boolean;
  ended: boolean;
  position: number;
  duration: number;
  volume: number;
  width: number;
  height: number;
  video_codec: string;
  audio_codec: string;
  hwdec: string;
  dropped: number;
  tags: string[];
};

type DbStatus = {
  path: string;
  schema_version: number;
  applied_now: boolean;
  tables: string[];
  size_bytes: number;
  log_dir: string;
};

function bytes(size: number): string {
  if (size < 1024) return `${size} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(1)} KB`;
  return `${(size / (1024 * 1024)).toFixed(1)} MB`;
}

function pad(n: number): string {
  return n.toString().padStart(2, "0");
}

function clock(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const s = Math.floor(sec % 60);
  const m = Math.floor(sec / 60) % 60;
  const h = Math.floor(sec / 3600);
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function tagsOf(info: ParsedInfo): string[] {
  const out: string[] = [];
  const push = (v: string | null) => {
    if (v) out.push(v);
  };
  push(info.resolution);
  push(info.source);
  push(info.video_codec);
  push(info.audio_codec);
  push(info.hdr);
  push(info.edition);
  for (const f of info.flags) out.push(f);
  push(info.release_group);
  if (info.is_anime) out.push("anime");
  if (info.is_ova) out.push("OVA");
  if (info.is_extra) out.push("extra");
  return [...new Set(out)];
}

function Badge({ children }: { children: string }) {
  return (
    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5 text-[10px] uppercase tracking-wide text-white/55">
      {children}
    </span>
  );
}

function Home({
  onPlay,
  db,
  dbError,
}: {
  onPlay: (path: string) => void;
  db: DbStatus | null;
  dbError: string | null;
}) {
  const [path, setPath] = useState("");
  const [info, setInfo] = useState<ParsedInfo | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [sample, setSample] = useState<string | null>(null);

  useEffect(() => {
    invoke<string | null>("demo_media_path")
      .then(setSample)
      .catch(() => setSample(null));
  }, []);

  const inspectPath = useCallback((next: string) => {
    setPath(next);
    setError(null);
    if (!next.trim()) {
      setInfo(null);
      return;
    }
    invoke<ParsedInfo>("parse_media", { path: next })
      .then(setInfo)
      .catch((e) => {
        setInfo(null);
        setError(String(e));
      });
  }, []);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        const payload = event.payload;
        if (payload.type === "drop" && payload.paths.length > 0) {
          inspectPath(payload.paths[0]);
        }
      })
      .then((un) => {
        unlisten = un;
      })
      .catch(() => {});
    return () => {
      if (unlisten) unlisten();
    };
  }, [inspectPath]);

  const canPlay = path.trim().length > 0;

  return (
    <div className="flex h-full flex-col bg-[#07080f]">
      <header className="flex items-baseline gap-3 border-b border-white/10 px-6 py-4">
        <h1 className="text-lg font-semibold tracking-tight text-[#dfeaff]">
          {brand.name}
        </h1>
        <span className="text-xs text-white/40">{brand.maker}</span>
        <span className="ml-auto text-xs italic text-white/30">{brand.slogan}</span>
      </header>

      <main className="flex-1 overflow-auto px-6 py-5">
        <div className="mx-auto max-w-3xl space-y-4">
          <section className="rounded-xl border border-white/10 bg-[#0e1120] p-5">
            <h2 className="text-sm font-semibold text-white/80">Open a video</h2>
            <p className="mt-1 text-xs leading-relaxed text-white/45">
              Drop a video file on this window, or type a full path. The Phase 1
              parser reads the file name first, then libmpv plays it.
            </p>

            <div className="mt-3 flex gap-2">
              <input
                value={path}
                onChange={(e) => setPath(e.target.value)}
                placeholder="Type a full path to a video file"
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 py-2 font-mono text-xs text-white/70 outline-none focus:border-[#7aa2ff]"
              />
              <button
                onClick={() => inspectPath(path)}
                className="rounded-lg border border-white/15 px-3 py-2 text-xs text-white/70 transition hover:bg-white/5"
              >
                Inspect
              </button>
              <button
                onClick={() => canPlay && onPlay(path.trim())}
                disabled={!canPlay}
                className="rounded-lg bg-[#7aa2ff] px-3 py-2 text-xs font-medium text-[#07080f] transition hover:bg-[#a9c4ff] disabled:cursor-not-allowed disabled:opacity-40"
              >
                Play
              </button>
            </div>

            {sample && (
              <button
                onClick={() => onPlay(sample)}
                className="mt-3 rounded-lg border border-white/15 px-3 py-2 text-xs text-white/70 transition hover:bg-white/5"
              >
                Play sample clip
              </button>
            )}
            {error && <p className="mt-2 text-xs text-red-400">{error}</p>}
          </section>

          {info && (
            <section className="rounded-xl border border-white/10 bg-[#0e1120] p-5">
              <h2 className="text-sm font-semibold text-white/80">
                Parser result
              </h2>
              <div className="mt-2 text-base text-white/85">
                {info.title || info.file_name}
              </div>
              <div className="mt-1 font-mono text-[11px] text-white/45">
                kind={info.kind}
                {info.year ? ` · year=${info.year}` : ""}
                {info.season != null ? ` · S${pad(info.season)}` : ""}
                {info.episode != null ? `E${pad(info.episode)}` : ""}
                {info.absolute_episode != null
                  ? ` · absolute=${info.absolute_episode}`
                  : ""}
                {` · confidence=${Math.round(info.confidence * 100)}%`}
              </div>
              <div className="mt-2 flex flex-wrap gap-1">
                {tagsOf(info).map((t) => (
                  <Badge key={t}>{t}</Badge>
                ))}
              </div>
            </section>
          )}

          <section className="rounded-xl border border-white/10 bg-[#0e1120] p-5">
            <h2 className="text-sm font-semibold text-white/80">
              Storage and logs
            </h2>
            {dbError && (
              <p className="mt-2 text-xs text-red-400">database: {dbError}</p>
            )}
            {db ? (
              <dl className="mt-3 space-y-1 font-mono text-[11px] text-white/50">
                <div>
                  <span className="text-white/30">database </span>
                  {db.path} ({bytes(db.size_bytes)})
                </div>
                <div>
                  <span className="text-white/30">schema </span>v
                  {db.schema_version} · {db.tables.length} tables · writable
                </div>
                <div>
                  <span className="text-white/30">logs </span>
                  {db.log_dir}
                </div>
              </dl>
            ) : (
              !dbError && <p className="mt-2 text-xs text-white/30">checking…</p>
            )}
          </section>

          <p className="text-[11px] text-white/25">
            Phase 2 of 7 — libmpv playback screen and controls. Library scanning
            comes later.
          </p>
        </div>
      </main>
    </div>
  );
}

function Player({ path, onClose }: { path: string; onClose: () => void }) {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState<PlayerStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dragPos, setDragPos] = useState<number | null>(null);
  const openRef = useRef(false);
  const seeking = useRef(false);

  useEffect(() => {
    let cancelled = false;
    const el = surfaceRef.current;
    if (!el) return;

    const measure = () => {
      const r = el.getBoundingClientRect();
      return { x: r.left, y: r.top, w: r.width, h: r.height };
    };

    const raf = requestAnimationFrame(() => {
      const r = measure();
      invoke<PlayerStatus>("player_open", {
        path,
        x: r.x,
        y: r.y,
        w: r.w,
        h: r.h,
      })
        .then((s) => {
          if (!cancelled) {
            setStatus(s);
            openRef.current = true;
          }
        })
        .catch((e) => {
          if (!cancelled) setError(String(e));
        });
    });

    const observer = new ResizeObserver(() => {
      if (!openRef.current) return;
      const r = measure();
      invoke("player_set_rect", { x: r.x, y: r.y, w: r.w, h: r.h }).catch(
        () => {}
      );
    });
    observer.observe(el);

    const timer = window.setInterval(() => {
      if (seeking.current) return;
      invoke<PlayerStatus>("player_status")
        .then((s) => {
          if (!cancelled) setStatus(s);
        })
        .catch(() => {});
    }, 300);

    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
      window.clearInterval(timer);
      observer.disconnect();
      openRef.current = false;
      invoke("player_close").catch(() => {});
    };
  }, [path]);

  const duration = status?.duration ?? 0;
  const position = dragPos ?? status?.position ?? 0;
  const tags = status ? [...new Set(status.tags)] : [];

  async function togglePause() {
    try {
      setStatus(await invoke<PlayerStatus>("player_toggle_pause"));
    } catch (e) {
      setError(String(e));
    }
  }

  function commitSeek(value: number) {
    seeking.current = false;
    setDragPos(null);
    invoke<PlayerStatus>("player_seek", { position: value })
      .then(setStatus)
      .catch((e) => setError(String(e)));
  }

  function changeVolume(value: number) {
    invoke<PlayerStatus>("player_set_volume", { volume: value })
      .then(setStatus)
      .catch(() => {});
  }

  return (
    <div className="flex h-full flex-col bg-black">
      {/* libmpv paints into a native child window placed over this rectangle. */}
      <div ref={surfaceRef} className="relative min-h-0 flex-1 bg-black" />

      <div className="border-t border-white/10 bg-[#0b0e18] px-4 py-3">
        <div className="flex items-center gap-2">
          <div className="truncate text-sm font-medium text-white/85">
            {status?.title || "Loading…"}
          </div>
          <div className="ml-2 flex flex-wrap gap-1">
            {tags.map((t) => (
              <Badge key={t}>{t}</Badge>
            ))}
          </div>
          <div className="ml-auto flex items-center gap-3 font-mono text-[11px] text-white/40">
            {status && status.width > 0 && (
              <span>
                {status.width}×{status.height}
              </span>
            )}
            {status?.hwdec && <span>hwdec {status.hwdec}</span>}
            {status && status.dropped > 0 && (
              <span className="text-amber-400">dropped {status.dropped}</span>
            )}
          </div>
        </div>

        {error && (
          <p className="mt-2 rounded-md border border-red-500/30 bg-red-950/30 px-2 py-1 text-xs text-red-300">
            {error}
          </p>
        )}

        <div className="mt-2 flex items-center gap-3">
          <button
            onClick={togglePause}
            className="w-16 rounded-lg bg-[#7aa2ff] px-3 py-1.5 text-xs font-medium text-[#07080f] transition hover:bg-[#a9c4ff]"
          >
            {status?.paused ? "Play" : "Pause"}
          </button>
          <span className="w-14 text-right font-mono text-[11px] text-white/50">
            {clock(position)}
          </span>
          <input
            type="range"
            min={0}
            max={Math.max(duration, 1)}
            step={0.1}
            value={Math.min(position, Math.max(duration, 1))}
            onPointerDown={() => {
              seeking.current = true;
              setDragPos(status?.position ?? 0);
            }}
            onChange={(e) => setDragPos(Number(e.target.value))}
            onPointerUp={(e) =>
              commitSeek(Number((e.target as HTMLInputElement).value))
            }
            className="h-1 flex-1 cursor-pointer appearance-none rounded bg-white/15 accent-[#7aa2ff]"
          />
          <span className="w-14 font-mono text-[11px] text-white/50">
            {clock(duration)}
          </span>
          <span className="text-[11px] text-white/40">vol</span>
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={Math.round(status?.volume ?? 0)}
            onChange={(e) => changeVolume(Number(e.target.value))}
            className="w-24 accent-[#7aa2ff]"
          />
          <button
            onClick={onClose}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}

export default function App() {
  const [file, setFile] = useState<string | null>(null);
  const [db, setDb] = useState<DbStatus | null>(null);
  const [dbError, setDbError] = useState<string | null>(null);

  useEffect(() => {
    invoke<DbStatus>("db_status")
      .then(setDb)
      .catch((e) => setDbError(String(e)));
  }, []);

  return file ? (
    <Player path={file} onClose={() => setFile(null)} />
  ) : (
    <Home onPlay={setFile} db={db} dbError={dbError} />
  );
}
