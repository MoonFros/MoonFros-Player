import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { brand } from "./brand";

type ScanReport = {
  folder: string;
  files_seen: number;
  added: number;
  updated: number;
  missing: number;
  errors: string[];
  duration_ms: number;
};

type FolderInfo = {
  id: number;
  path: string;
  files: number;
};

type Profile = {
  id: number;
  name: string;
  is_kids: boolean;
  active: boolean;
};

type LibEntry = {
  id: number;
  path: string;
  relative_path: string;
  title: string;
  kind: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  absolute: number | null;
  size_bytes: number;
  folder: string;
  tags: string[];
  added_at: string;
  meta_title: string | null;
  meta_year: number | null;
  meta_overview: string | null;
  meta_poster: string | null;
  meta_provider: string | null;
  position_ms: number;
  duration_ms: number;
  watched: boolean;
};

type SortKey = "title" | "year" | "added";

type LibraryOverview = {
  folders: FolderInfo[];
  entries: LibEntry[];
  files: number;
  movies: number;
  episodes: number;
  extras: number;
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

type MetadataStatus = {
  tmdb_key_set: boolean;
};

type MetadataResult = {
  provider: string;
  provider_id: string;
  title: string;
  year: number | null;
  overview: string;
  poster_url: string | null;
  score: number;
  query: string;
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

function Badge({ children }: { children: string }) {
  return (
    <span className="rounded-md border border-white/10 bg-white/5 px-2 py-0.5 text-[10px] uppercase tracking-wide text-white/55">
      {children}
    </span>
  );
}

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <span className="rounded-lg border border-white/10 bg-[#0e1120] px-3 py-1.5 text-[11px] text-white/45">
      <span className="text-white/80">{value}</span> {label}
    </span>
  );
}

function meta(entry: LibEntry): string {
  if (entry.kind === "episode") {
    if (entry.season != null && entry.episode != null) {
      return `S${pad(entry.season)}E${pad(entry.episode)}`;
    }
    if (entry.absolute != null) return `Episode ${entry.absolute}`;
  }
  if (entry.year != null) return String(entry.year);
  return entry.kind;
}

function resumeAt(entry: LibEntry): number {
  if (entry.watched || entry.duration_ms <= 0) return 0;
  if (entry.position_ms < 1000 || entry.position_ms > entry.duration_ms - 1000)
    return 0;
  return entry.position_ms / 1000;
}

function EntryCard({
  entry,
  onPlay,
  onInfo,
}: {
  entry: LibEntry;
  onPlay: (path: string, startSeconds: number) => void;
  onInfo: (path: string) => void;
}) {
  const resume = resumeAt(entry);
  const percent = entry.duration_ms > 0
    ? Math.min(100, (entry.position_ms / entry.duration_ms) * 100)
    : 0;
  return (
    <div
      className="group overflow-hidden rounded-xl border border-white/10 bg-[#0e1120] transition hover:border-[#7aa2ff]/60"
      title={entry.path}
    >
      <button
        onClick={() => onPlay(entry.path, resume)}
        className="block w-full text-left"
      >
        <div className="relative flex aspect-video items-center justify-center overflow-hidden bg-gradient-to-br from-[#1b2340] to-[#0a0d17]">
          {entry.meta_poster && (
            <img
              src={entry.meta_poster}
              alt=""
              className="absolute inset-0 h-full w-full object-cover opacity-70"
              referrerPolicy="no-referrer"
            />
          )}
          <span className="relative text-[10px] uppercase tracking-widest text-white/80 drop-shadow transition group-hover:text-white">
            {resume > 0
              ? `▶ Resume ${clock(resume)}`
              : entry.watched
                ? "▶ Watched"
                : "▶ Play"}
          </span>
          {percent > 0 && !entry.watched && (
            <div
              className="absolute bottom-0 left-0 h-1 bg-[#7aa2ff]"
              style={{ width: `${percent}%` }}
            />
          )}
        </div>
        <div className="px-3 pt-3">
          <div className="truncate text-sm text-white/85">
            {entry.meta_title ?? entry.title ?? entry.relative_path}
          </div>
          <div className="mt-0.5 flex items-center gap-2 font-mono text-[10px] text-white/40">
            <span>{entry.meta_year ?? meta(entry)}</span>
            <span>{bytes(entry.size_bytes)}</span>
            {entry.meta_provider && <span>· {entry.meta_provider}</span>}
          </div>
          {entry.tags.length > 0 && (
            <div className="mt-2 flex flex-wrap gap-1">
              {entry.tags.slice(0, 4).map((t) => (
                <Badge key={t}>{t}</Badge>
              ))}
            </div>
          )}
        </div>
      </button>
      <div className="flex justify-end px-3 pb-2 pt-1">
        <button
          onClick={() => onInfo(entry.path)}
          className="rounded-md border border-white/15 px-2 py-1 text-[10px] text-white/55 transition hover:bg-white/5"
        >
          Info
        </button>
      </div>
    </div>
  );
}

function EntrySection({
  title,
  entries,
  onPlay,
  onInfo,
}: {
  title: string;
  entries: LibEntry[];
  onPlay: (path: string, startSeconds: number) => void;
  onInfo: (path: string) => void;
}) {
  if (entries.length === 0) return null;
  return (
    <section>
      <h2 className="text-sm font-semibold text-white/80">
        {title} <span className="ml-1 text-white/30">{entries.length}</span>
      </h2>
      <div className="mt-2 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
        {entries.map((entry) => (
          <EntryCard
            key={entry.id}
            entry={entry}
            onPlay={onPlay}
            onInfo={onInfo}
          />
        ))}
      </div>
    </section>
  );
}

function Library({
  db,
  dbError,
}: {
  db: DbStatus | null;
  dbError: string | null;
}) {
  const [play, setPlay] = useState<{ path: string; start: number } | null>(null);
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [activeProfileId, setActiveProfileId] = useState<number | null>(null);
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ScanReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [sample, setSample] = useState<string | null>(null);
  const [tmdbSet, setTmdbSet] = useState(false);
  const [showKey, setShowKey] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [metaPath, setMetaPath] = useState<string | null>(null);
  const [meta, setMeta] = useState<MetadataResult | null>(null);
  const [metaError, setMetaError] = useState<string | null>(null);
  const [metaBusy, setMetaBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<SortKey>("title");

  const reload = useCallback(async () => {
    try {
      setView(await invoke<LibraryOverview>("library_overview"));
    } catch (e) {
      setError(String(e));
    }
  }, []);

  const onPlay = useCallback((path: string, start: number) => {
    setPlay({ path, start });
  }, []);

  const loadProfiles = useCallback(async () => {
    try {
      const list = await invoke<Profile[]>("profiles_list");
      setProfiles(list);
      const active = list.find((p) => p.active);
      if (active) setActiveProfileId(active.id);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  async function switchProfile(id: number) {
    try {
      await invoke("profile_set_active", { id });
      setActiveProfileId(id);
      await loadProfiles();
      await reload();
    } catch (e) {
      setError(String(e));
    }
  }

  async function newProfile() {
    const name = `Profile ${profiles.length + 1}`;
    try {
      await invoke<Profile>("profile_create", { name });
      await loadProfiles();
      await reload();
    } catch (e) {
      setError(String(e));
    }
  }

  useEffect(() => {
    void reload();
    void loadProfiles();
    invoke<string | null>("demo_media_path")
      .then(setSample)
      .catch(() => setSample(null));
    invoke<MetadataStatus>("metadata_status")
      .then((s) => {
        setTmdbSet(s.tmdb_key_set);
        setShowKey(!s.tmdb_key_set);
      })
      .catch(() => {});
  }, [reload]);

  async function saveKey() {
    setKeyBusy(true);
    try {
      await invoke("set_tmdb_key", { key: keyInput });
      setTmdbSet(true);
      setShowKey(false);
      setKeyInput("");
      setError(null);
    } catch (e) {
      setError(String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  async function openInfo(path: string) {
    setMetaPath(path);
    setMeta(null);
    setMetaError(null);
    setMetaBusy(true);
    try {
      setMeta(await invoke<MetadataResult>("metadata_fetch", { path }));
      await reload();
    } catch (e) {
      setMetaError(String(e));
    } finally {
      setMetaBusy(false);
    }
  }

  const scan = useCallback(
    async (path: string) => {
      if (!path.trim()) {
        setError("Type a folder path first.");
        return;
      }
      setBusy(true);
      setError(null);
      setReport(null);
      try {
        const result = await invoke<ScanReport>("library_scan", { path });
        setReport(result);
        await reload();
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(false);
      }
    },
    [reload]
  );

  async function addFolder() {
    try {
      const dir = await openDialog({ directory: true, multiple: false });
      if (typeof dir === "string" && dir) {
        setPathInput(dir);
        await scan(dir);
      }
    } catch (e) {
      setError(
        "Folder picker is not available. Type a path and press Scan folder. " +
          String(e)
      );
    }
  }

  async function rescanAll() {
    if (!view) return;
    for (const folder of view.folders) {
      await scan(folder.path);
    }
  }

  const entries = view?.entries ?? [];
  const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matches = (e: LibEntry) => {
    if (tokens.length === 0) return true;
    const hay = `${e.title} ${e.relative_path} ${e.tags.join(" ")} ${e.year ?? ""}`.toLowerCase();
    return tokens.every((t) => hay.includes(t));
  };
  const sorted = entries.filter(matches).sort((a, b) => {
    if (sort === "year") {
      const ay = a.year ?? 0;
      const by = b.year ?? 0;
      if (ay !== by) return by - ay;
    } else if (sort === "added") {
      if (a.added_at !== b.added_at) return b.added_at.localeCompare(a.added_at);
    }
    return a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
  });
  const continueWatching = sorted.filter((e) => resumeAt(e) > 0);
  const continuing = new Set(continueWatching.map((e) => e.id));
  const movies = sorted.filter(
    (e) => e.kind === "movie" && !continuing.has(e.id)
  );
  const episodes = sorted.filter(
    (e) => e.kind === "episode" && !continuing.has(e.id)
  );
  const others = sorted.filter(
    (e) => e.kind !== "movie" && e.kind !== "episode" && !continuing.has(e.id)
  );

  if (play) {
    return (
      <Player
        path={play.path}
        start={play.start}
        onClose={() => {
          setPlay(null);
          void reload();
        }}
      />
    );
  }

  return (
    <div className="flex h-full flex-col bg-[#07080f]">
      <header className="flex items-center gap-3 border-b border-white/10 px-6 py-4">
        <h1 className="text-lg font-semibold tracking-tight text-[#dfeaff]">
          {brand.name}
        </h1>
        <span className="text-xs text-white/40">{brand.maker}</span>
        <div className="ml-auto flex items-center gap-2">
          <select
            value={activeProfileId ?? ""}
            onChange={(e) => void switchProfile(Number(e.target.value))}
            title="Profile"
            className="rounded-lg border border-white/15 bg-[#0e1120] px-2 py-1.5 text-xs text-white/70 outline-none"
          >
            {profiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
          <button
            onClick={newProfile}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5"
          >
            New profile
          </button>
          <button
            onClick={() => setShowKey(true)}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5"
          >
            TMDB key{tmdbSet ? " ✓" : ""}
          </button>
          <button
            onClick={addFolder}
            className="rounded-lg bg-[#7aa2ff] px-3 py-1.5 text-xs font-medium text-[#07080f] transition hover:bg-[#a9c4ff]"
          >
            Add folder…
          </button>
          <button
            onClick={rescanAll}
            disabled={busy || !view || view.folders.length === 0}
            className="rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5 disabled:cursor-not-allowed disabled:opacity-40"
          >
            Rescan all
          </button>
          {sample && (
            <button
              onClick={() => onPlay(sample, 0)}
              className="rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5"
            >
              Play sample clip
            </button>
          )}
        </div>
      </header>

      <main className="flex-1 overflow-auto px-6 py-5">
        <div className="mx-auto max-w-6xl space-y-5">
          {showKey && (
            <section className="rounded-xl border border-[#7aa2ff]/30 bg-[#101833] p-4">
              <h2 className="text-sm font-semibold text-white/80">
                TMDB API key (optional)
              </h2>
              <p className="mt-1 text-xs leading-relaxed text-white/45">
                Anime uses AniList and needs no key. Movies use TMDB. The key is
                saved in your local database, never in the project files.
              </p>
              <div className="mt-2 flex gap-2">
                <input
                  type="password"
                  value={keyInput}
                  onChange={(e) => setKeyInput(e.target.value)}
                  placeholder="Paste your TMDB v3 API key"
                  className="min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 py-2 font-mono text-xs text-white/70 outline-none focus:border-[#7aa2ff]"
                />
                <button
                  onClick={saveKey}
                  disabled={keyBusy || !keyInput.trim()}
                  className="rounded-lg bg-[#7aa2ff] px-3 py-2 text-xs font-medium text-[#07080f] transition hover:bg-[#a9c4ff] disabled:cursor-not-allowed disabled:opacity-40"
                >
                  {keyBusy ? "Saving…" : "Save key"}
                </button>
                <button
                  onClick={() => setShowKey(false)}
                  className="rounded-lg border border-white/15 px-3 py-2 text-xs text-white/70 transition hover:bg-white/5"
                >
                  Skip
                </button>
              </div>
            </section>
          )}

          <section className="rounded-xl border border-white/10 bg-[#0e1120] p-4">
            <div className="flex flex-wrap gap-2">
              <input
                value={pathInput}
                onChange={(e) => setPathInput(e.target.value)}
                placeholder="Folder path (or a single video file path)"
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 py-2 font-mono text-xs text-white/70 outline-none focus:border-[#7aa2ff]"
              />
              <button
                onClick={() => scan(pathInput)}
                disabled={busy}
                className="rounded-lg border border-white/15 px-3 py-2 text-xs text-white/70 transition hover:bg-white/5 disabled:cursor-not-allowed disabled:opacity-40"
              >
                {busy ? "Scanning…" : "Scan folder"}
              </button>
              <button
                onClick={() => pathInput.trim() && onPlay(pathInput.trim(), 0)}
                disabled={!pathInput.trim()}
                className="rounded-lg border border-white/15 px-3 py-2 text-xs text-white/70 transition hover:bg-white/5 disabled:cursor-not-allowed disabled:opacity-40"
              >
                Play file
              </button>
            </div>
            {error && <p className="mt-2 text-xs text-red-400">{error}</p>}
            {report && (
              <p className="mt-2 break-all font-mono text-[11px] text-white/45">
                scanned {report.folder}: {report.files_seen} files ·{" "}
                {report.added} added · {report.updated} updated ·{" "}
                {report.missing} missing · {report.errors.length} errors ·{" "}
                {report.duration_ms} ms
              </p>
            )}
          </section>

          <div className="flex flex-wrap gap-2">
            <Stat label="folders" value={view?.folders.length ?? 0} />
            <Stat label="files" value={view?.files ?? 0} />
            <Stat label="movies" value={view?.movies ?? 0} />
            <Stat label="episodes" value={view?.episodes ?? 0} />
            <Stat label="extras" value={view?.extras ?? 0} />
          </div>

          {entries.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search title, path or tag"
                className="min-w-0 flex-1 rounded-lg border border-white/10 bg-black/30 px-3 py-2 text-xs text-white/70 outline-none focus:border-[#7aa2ff]"
              />
              <label className="text-[11px] text-white/40" htmlFor="sort">
                Sort
              </label>
              <select
                id="sort"
                value={sort}
                onChange={(e) => setSort(e.target.value as SortKey)}
                className="rounded-lg border border-white/10 bg-[#0e1120] px-2 py-2 text-xs text-white/70 outline-none focus:border-[#7aa2ff]"
              >
                <option value="title">Title</option>
                <option value="year">Year (newest)</option>
                <option value="added">Recently added</option>
              </select>
              <span className="text-[11px] text-white/35">
                {sorted.length} shown
              </span>
            </div>
          )}

          {view && view.folders.length > 0 && (
            <section>
              <h2 className="text-sm font-semibold text-white/80">Folders</h2>
              <ul className="mt-2 space-y-1">
                {view.folders.map((folder) => (
                  <li
                    key={folder.id}
                    className="flex items-center gap-3 rounded-lg border border-white/10 bg-[#0e1120] px-3 py-2"
                  >
                    <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-white/55">
                      {folder.path}
                    </span>
                    <span className="text-[11px] text-white/35">
                      {folder.files} files
                    </span>
                    <button
                      onClick={() => scan(folder.path)}
                      disabled={busy}
                      className="rounded-md border border-white/15 px-2 py-1 text-[11px] text-white/60 transition hover:bg-white/5 disabled:opacity-40"
                    >
                      Rescan
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          )}

          {entries.length === 0 ? (
            <section className="rounded-xl border border-dashed border-white/15 bg-[#0b0e18] p-8 text-center">
              <p className="text-sm text-white/60">No files in the library yet.</p>
              <p className="mt-1 text-xs text-white/35">
                Press “Add folder…” and pick a folder of video files.
              </p>
            </section>
          ) : (
            <>
              {sorted.length === 0 && (
                <p className="text-sm text-white/50">
                  No matches for “{query}”.
                </p>
              )}
              <EntrySection
                title="Continue watching"
                entries={continueWatching}
                onPlay={onPlay}
                onInfo={openInfo}
              />
              <EntrySection
                title="Movies"
                entries={movies}
                onPlay={onPlay}
                onInfo={openInfo}
              />
              <EntrySection
                title="Episodes"
                entries={episodes}
                onPlay={onPlay}
                onInfo={openInfo}
              />
              <EntrySection
                title="Other"
                entries={others}
                onPlay={onPlay}
                onInfo={openInfo}
              />
            </>
          )}

          <p className="break-all text-[11px] text-white/25">
            P1 — profiles. Progress and history are saved for the profile in the
            top bar.{" "}
            {dbError
              ? `database error: ${dbError}`
              : db
                ? `db: ${db.path} · schema v${db.schema_version}`
                : ""}
          </p>
        </div>
      </main>

      {metaPath && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6"
          onClick={() => setMetaPath(null)}
        >
          <div
            className="max-h-full w-full max-w-2xl overflow-auto rounded-xl border border-white/15 bg-[#0e1120] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-2">
              <h2 className="text-base font-semibold text-white/85">
                {meta?.title ?? "Metadata"}
              </h2>
              <button
                onClick={() => setMetaPath(null)}
                className="ml-auto rounded-lg border border-white/15 px-3 py-1.5 text-xs text-white/70 transition hover:bg-white/5"
              >
                Close
              </button>
            </div>
            {metaBusy && (
              <p className="mt-3 text-xs text-white/40">Fetching metadata…</p>
            )}
            {metaError && (
              <p className="mt-3 text-xs text-red-400">{metaError}</p>
            )}
            {meta && (
              <div className="mt-3 flex gap-4">
                {meta.poster_url && (
                  <img
                    src={meta.poster_url}
                    alt=""
                    className="h-56 w-40 shrink-0 rounded-lg object-cover"
                    referrerPolicy="no-referrer"
                  />
                )}
                <div className="min-w-0 flex-1">
                  <div className="font-mono text-[11px] text-white/40">
                    {meta.provider} · {meta.year ?? "?"} · score{" "}
                    {(meta.score * 100).toFixed(0)}%
                  </div>
                  <p className="mt-2 whitespace-pre-line text-xs leading-relaxed text-white/55">
                    {meta.overview || "No overview."}
                  </p>
                  <p className="mt-3 truncate font-mono text-[10px] text-white/25">
                    {metaPath}
                  </p>
                </div>
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function Player({
  path,
  start,
  onClose,
}: {
  path: string;
  start: number;
  onClose: () => void;
}) {
  const surfaceRef = useRef<HTMLDivElement>(null);
  const [status, setStatus] = useState<PlayerStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [dragPos, setDragPos] = useState<number | null>(null);
  const openRef = useRef(false);
  const seeking = useRef(false);
  const lastStatus = useRef<PlayerStatus | null>(null);
  const lastSave = useRef(0);
  const resumed = useRef(false);
  const endedSaved = useRef(false);
  const session = useRef<number | null>(null);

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
            lastStatus.current = s;
            openRef.current = true;
            invoke<number | null>("history_start", { path })
              .then((id) => {
                if (!cancelled) session.current = id;
              })
              .catch(() => {});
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
          if (cancelled) return;
          setStatus(s);
          lastStatus.current = s;
          // Resume once, after mpv knows the duration.
          if (!resumed.current && start > 1 && s.duration > 1) {
            resumed.current = true;
            const target = start < s.duration - 0.5 ? start : 0;
            if (target > 0) {
              invoke("player_seek", { position: target }).catch(() => {});
            }
          }
          const now = Date.now();
          const ended = s.ended && !endedSaved.current;
          if (s.duration > 1 && (now - lastSave.current > 5000 || ended)) {
            lastSave.current = now;
            if (ended) endedSaved.current = true;
            const position = s.ended ? s.duration : s.position;
            invoke("progress_save", {
              path,
              position: Math.round(position * 1000),
              duration: Math.round(s.duration * 1000),
            }).catch(() => {});
          }
        })
        .catch(() => {});
    }, 300);

    return () => {
      cancelled = true;
      cancelAnimationFrame(raf);
      window.clearInterval(timer);
      observer.disconnect();
      openRef.current = false;
      const last = lastStatus.current;
      if (last && last.duration > 1) {
        invoke("progress_save", {
          path,
          position: Math.round((last.ended ? last.duration : last.position) * 1000),
          duration: Math.round(last.duration * 1000),
        }).catch(() => {});
      }
      if (session.current != null) {
        invoke("history_end", {
          sessionId: session.current,
          position: Math.round(((last?.ended ? last.duration : last?.position) || 0) * 1000),
        }).catch(() => {});
      }
      invoke("player_close").catch(() => {});
    };
  }, [path, start]);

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

  /// Save progress before leaving, so the library reload sees it.
  async function closePlayer() {
    const last = lastStatus.current;
    if (last && last.duration > 1) {
      const seconds = last.ended ? last.duration : last.position;
      await invoke("progress_save", {
        path,
        position: Math.round(seconds * 1000),
        duration: Math.round(last.duration * 1000),
      }).catch(() => {});
      if (session.current != null) {
        await invoke("history_end", {
          sessionId: session.current,
          position: Math.round(seconds * 1000),
        }).catch(() => {});
        session.current = null;
      }
    }
    onClose();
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
            onClick={() => void closePlayer()}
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
  const [db, setDb] = useState<DbStatus | null>(null);
  const [dbError, setDbError] = useState<string | null>(null);

  useEffect(() => {
    invoke<DbStatus>("db_status")
      .then(setDb)
      .catch((e) => setDbError(String(e)));
  }, []);

  return <Library db={db} dbError={dbError} />;
}
