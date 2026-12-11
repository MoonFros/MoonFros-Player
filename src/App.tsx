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

type CleanupReport = { files: number; items: number };

type LibraryTab = "all" | "movies" | "series" | "anime" | "review";

type FolderInfo = {
  id: number;
  path: string;
  files: number;
  missing: number;
  online: boolean;
};

type OnboardingStatus = { complete: boolean };

type BackupInfo = {
  path: string;
  bytes: number;
  schema_version: number;
  profiles: number;
  files: number;
  created_at: string;
};

type Profile = {
  id: number;
  name: string;
  is_kids: boolean;
  active: boolean;
};

type Page = "home" | "library" | "history" | "list" | "recap" | "settings";

type Theme = "dark" | "light" | "system";

type Appearance = { theme: Theme; accent: string };

type HistoryEntry = {
  id: number;
  title: string;
  path: string;
  started_at: string;
  ended_at: string | null;
  seconds: number;
  end_position_ms: number;
  media_item_id: number;
  days_ago: number;
};

type RecapBucket = {
  label: string;
  seconds: number;
  sessions: number;
};

type Recap = {
  total_seconds: number;
  total_sessions: number;
  titles: number;
  months: RecapBucket[];
  years: RecapBucket[];
};

type ListEntry = {
  media_item_id: number;
  path: string;
  title: string;
  kind: string;
  poster: string | null;
  rating: number | null;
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
  watched_at: string | null;
  rating: number | null;
  in_list: boolean;
  quality: string[];
  width: number;
  height: number;
};

type SortKey = "title" | "year" | "added" | "runtime" | "last";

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
  quality: string[];
  chapters: Chapter[];
  intro: TimeRange | null;
  credits: TimeRange | null;
  audio: Track[];
  subtitle: Track[];
};

type Chapter = { index: number; title: string; start: number };
type TimeRange = { start: number; end: number };
type Track = { id: number; lang: string; title: string; selected: boolean };
type NextEpisode = { path: string; title: string; season: number; episode: number };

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
    <span className="rounded-md border border-[var(--mf-line)] bg-[var(--mf-hover)] px-2 py-0.5 text-[10px] uppercase tracking-wide text-[var(--mf-text-3)]">
      {children}
    </span>
  );
}

function Stat({ label, value }: { label: string; value: number | string }) {
  return (
    <span className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-1.5 text-[11px] text-[var(--mf-text-3)]">
      <span className="text-[var(--mf-text)]">{value}</span> {label}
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
      className="group overflow-hidden rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] transition hover:border-[var(--mf-accent)]/60"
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
          <span className="relative text-[10px] uppercase tracking-widest text-[var(--mf-text)] drop-shadow transition group-hover:text-white">
            {resume > 0
              ? `▶ Resume ${clock(resume)}`
              : entry.watched
                ? "▶ Watched"
                : "▶ Play"}
          </span>
          {entry.quality.length > 0 && (
            <div className="absolute left-1.5 top-1.5 flex flex-wrap gap-1">
              {entry.quality.map((q) => (
                <span
                  key={q}
                  className="rounded bg-black/70 px-1.5 py-0.5 text-[9px] font-medium uppercase tracking-wide text-white/90"
                >
                  {q}
                </span>
              ))}
            </div>
          )}
          {percent > 0 && !entry.watched && (
            <div
              className="absolute bottom-0 left-0 h-1 bg-[var(--mf-accent)]"
              style={{ width: `${percent}%` }}
            />
          )}
        </div>
        <div className="px-3 pt-3">
          <div className="truncate text-sm text-[var(--mf-text)]">
            {entry.meta_title ?? entry.title ?? entry.relative_path}
          </div>
          <div className="mt-0.5 flex items-center gap-2 font-mono text-[10px] text-[var(--mf-text-3)]">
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
          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[10px] text-[var(--mf-text-3)] transition hover:bg-[var(--mf-hover)]"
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
      <h2 className="text-sm font-semibold text-[var(--mf-text)]">
        {title} <span className="ml-1 text-[var(--mf-text-4)]">{entries.length}</span>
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
  profileId,
  onPlay,
  playVersion,
  infoPath,
  onInfoHandled,
  onGo,
}: {
  db: DbStatus | null;
  dbError: string | null;
  profileId: number | null;
  onPlay: (path: string, startSeconds: number) => void;
  playVersion: number;
  infoPath: string | null;
  onInfoHandled: () => void;
  onGo: (page: Page) => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<ScanReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [pathInput, setPathInput] = useState("");
  const [sample, setSample] = useState<string | null>(null);
  const [metaPath, setMetaPath] = useState<string | null>(null);
  const [meta, setMeta] = useState<MetadataResult | null>(null);
  const [metaError, setMetaError] = useState<string | null>(null);
  const [metaBusy, setMetaBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<SortKey>("title");
  const [tab, setTab] = useState<LibraryTab>("all");
  const [watchFilter, setWatchFilter] = useState<"all" | "watched" | "unwatched">("all");
  const [resFilter, setResFilter] = useState("all");
  const [yearFilter, setYearFilter] = useState("all");
  const [pendingRemove, setPendingRemove] = useState<string | null>(null);
  const [cleanup, setCleanup] = useState<CleanupReport | null>(null);

  const reload = useCallback(async () => {
    try {
      setView(await invoke<LibraryOverview>("library_overview"));
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
    invoke<string | null>("demo_media_path")
      .then(setSample)
      .catch(() => setSample(null));
  }, [reload, profileId, playVersion]);

  useEffect(() => {
    if (!infoPath) return;
    void openInfo(infoPath);
    onInfoHandled();
    // openInfo is stable enough for this one-shot request.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [infoPath]);

  async function toggleInfoList() {
    if (!metaPath) return;
    try {
      await invoke("my_list_toggle", { path: metaPath });
      await reload();
    } catch (e) {
      setError(String(e));
    }
  }

  async function rateInfo(value: number) {
    if (!metaPath) return;
    const current = entries.find((e) => e.path === metaPath)?.rating ?? null;
    try {
      await invoke("rating_set", { path: metaPath, value: current === value ? 0 : value });
      await reload();
    } catch (e) {
      setError(String(e));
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

  async function removeFolder(path: string) {
    try {
      await invoke("library_folder_remove", { path });
      setPendingRemove(null);
      await reload();
    } catch (e) {
      setError(String(e));
    }
  }

  async function runCleanup() {
    try {
      setCleanup(await invoke<CleanupReport>("library_cleanup_missing"));
      await reload();
    } catch (e) {
      setError(String(e));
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
  const resolutionOf = (e: LibEntry): string => {
    const tag = e.tags
      .map((t) => t.toLowerCase())
      .find((t) => ["2160p", "4k", "1080p", "720p", "480p"].includes(t));
    if (!tag) return "other";
    return tag === "4k" ? "2160p" : tag;
  };
  const isAnime = (e: LibEntry) => e.tags.some((t) => t.toLowerCase() === "anime");
  const inTab = (e: LibEntry) =>
    tab === "movies" ? e.kind === "movie"
      : tab === "series" ? e.kind === "episode"
        : tab === "anime" ? isAnime(e)
          : tab === "review" ? !e.meta_title
            : true;
  const searched = entries.filter(matches);
  const tabCount = (t: LibraryTab) =>
    searched.filter((e) =>
      t === "movies" ? e.kind === "movie"
        : t === "series" ? e.kind === "episode"
          : t === "anime" ? isAnime(e)
            : t === "review" ? !e.meta_title
              : true
    ).length;
  const years = [
    ...new Set(entries.map((e) => e.year).filter((y): y is number => y != null)),
  ].sort((a, b) => b - a);
  const sorted = searched
    .filter((e) => inTab(e))
    .filter((e) =>
      watchFilter === "all" ? true : watchFilter === "watched" ? e.watched : !e.watched
    )
    .filter((e) => resFilter === "all" || resolutionOf(e) === resFilter)
    .filter((e) => yearFilter === "all" || String(e.year ?? "") === yearFilter)
    .sort((a, b) => {
      if (sort === "year") {
        const ay = a.year ?? 0;
        const by = b.year ?? 0;
        if (ay !== by) return by - ay;
      } else if (sort === "added") {
        if (a.added_at !== b.added_at) return b.added_at.localeCompare(a.added_at);
      } else if (sort === "runtime") {
        if (a.duration_ms !== b.duration_ms) return b.duration_ms - a.duration_ms;
      } else if (sort === "last") {
        const ax = a.watched_at ?? "";
        const bx = b.watched_at ?? "";
        if (ax !== bx) return bx.localeCompare(ax);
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

  return (
    <div className="mx-auto max-w-6xl space-y-5">
          <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={addFolder}
            className="rounded-lg bg-[var(--mf-accent)] px-3 py-1.5 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
          >
            Add folder…
          </button>
          <button
            onClick={rescanAll}
            disabled={busy || !view || view.folders.length === 0}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            Rescan all
          </button>
          {sample && (
            <button
              onClick={() => onPlay(sample, 0)}
              className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
            >
              Play sample clip
            </button>
          )}
        </div>

          <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
            <div className="flex flex-wrap gap-2">
              <input
                value={pathInput}
                onChange={(e) => setPathInput(e.target.value)}
                placeholder="Folder path (or a single video file path)"
                className="min-w-0 flex-1 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 font-mono text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
              />
              <button
                onClick={() => scan(pathInput)}
                disabled={busy}
                className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
              >
                {busy ? "Scanning…" : "Scan folder"}
              </button>
              <button
                onClick={() => pathInput.trim() && onPlay(pathInput.trim(), 0)}
                disabled={!pathInput.trim()}
                className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
              >
                Play file
              </button>
            </div>
            {error && <p className="mt-2 text-xs text-red-400">{error}</p>}
            {report && (
              <p className="mt-2 break-all font-mono text-[11px] text-[var(--mf-text-3)]">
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
              {(Object.keys(TAB_LABELS) as LibraryTab[]).map((t) => (
                <button
                  key={t}
                  onClick={() => setTab(t)}
                  title={`Tab ${TAB_LABELS[t]}`}
                  className={`rounded-lg border px-3 py-1.5 text-xs transition ${
                    tab === t
                      ? "border-[var(--mf-accent)] text-[var(--mf-accent)]"
                      : "border-[var(--mf-line-2)] text-[var(--mf-text-2)] hover:bg-[var(--mf-hover)]"
                  }`}
                >
                  {TAB_LABELS[t]}{" "}
                  <span className="text-[var(--mf-text-4)]">{tabCount(t)}</span>
                </button>
              ))}
            </div>
          )}

          {entries.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <select
                title="Watched filter"
                value={watchFilter}
                onChange={(e) => setWatchFilter(e.target.value as "all" | "watched" | "unwatched")}
                className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
              >
                <option value="all">Watched: all</option>
                <option value="unwatched">Unwatched</option>
                <option value="watched">Watched</option>
              </select>
              <select
                title="Resolution filter"
                value={resFilter}
                onChange={(e) => setResFilter(e.target.value)}
                className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
              >
                <option value="all">Any resolution</option>
                <option value="2160p">4K</option>
                <option value="1080p">1080p</option>
                <option value="720p">720p</option>
                <option value="480p">480p</option>
                <option value="other">Unknown</option>
              </select>
              <select
                title="Year filter"
                value={yearFilter}
                onChange={(e) => setYearFilter(e.target.value)}
                className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
              >
                <option value="all">Any year</option>
                {years.map((y) => (
                  <option key={y} value={String(y)}>
                    {y}
                  </option>
                ))}
              </select>
            </div>
          )}

          {entries.length > 0 && (
            <div className="flex flex-wrap items-center gap-2">
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Search title, path or tag"
                className="min-w-0 flex-1 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
              />
              <label className="text-[11px] text-[var(--mf-text-3)]" htmlFor="sort">
                Sort
              </label>
              <select
                id="sort"
                value={sort}
                onChange={(e) => setSort(e.target.value as SortKey)}
                className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
              >
                <option value="title">Title</option>
                <option value="year">Year (newest)</option>
                <option value="added">Recently added</option>
                <option value="last">Last watched</option>
                <option value="runtime">Runtime</option>
              </select>
              <span className="text-[11px] text-[var(--mf-text-4)]">
                {sorted.length} shown
              </span>
            </div>
          )}

          {view && view.folders.length > 0 && (
            <section>
              <div className="flex items-center gap-2">
                <h2 className="text-sm font-semibold text-[var(--mf-text)]">Manage folders</h2>
                <button
                  onClick={runCleanup}
                  title="Clean up missing"
                  className="ml-auto rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                >
                  Clean up missing
                </button>
              </div>
              {cleanup && (
                <p className="mt-2 text-[11px] text-[var(--mf-text-3)]">
                  Removed {cleanup.files} missing files and {cleanup.items} empty items.
                </p>
              )}
              <ul className="mt-2 space-y-1">
                {view.folders.map((folder) => (
                  <li
                    key={folder.id}
                    className="flex flex-wrap items-center gap-3 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
                  >
                    <span
                      title={folder.online ? "Online" : "Offline"}
                      className={`h-2 w-2 shrink-0 rounded-full ${
                        folder.online ? "bg-emerald-400" : "bg-red-400"
                      }`}
                    />
                    <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--mf-text-3)]">
                      {folder.path}
                    </span>
                    <span className="text-[11px] text-[var(--mf-text-4)]">
                      {folder.online ? "Online" : "Offline"} · {folder.files} files
                      {folder.missing > 0 ? ` · ${folder.missing} missing` : ""}
                    </span>
                    <button
                      onClick={() => scan(folder.path)}
                      disabled={busy}
                      className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                    >
                      Rescan
                    </button>
                    {pendingRemove === folder.path ? (
                      <>
                        <button
                          onClick={() => void removeFolder(folder.path)}
                          className="rounded-md border border-red-400/60 px-2 py-1 text-[11px] text-red-400"
                        >
                          Confirm remove
                        </button>
                        <button
                          onClick={() => setPendingRemove(null)}
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)]"
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        onClick={() => setPendingRemove(folder.path)}
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                      >
                        Remove
                      </button>
                    )}
                  </li>
                ))}
              </ul>
            </section>
          )}

          {entries.length === 0 ? (
            <EmptyState
              title="No files in the library yet."
              note="Add a folder of video files in Settings, then come back and scan it."
              action="Open Settings"
              onAction={() => onGo("settings")}
            />
          ) : (
            <>
              {sorted.length === 0 && (
                <p className="text-sm text-[var(--mf-text-3)]">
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

          <p className="break-all text-[11px] text-[var(--mf-text-4)]">
            P9 — Backup and restore in one file.{" "}
            {dbError
              ? `database error: ${dbError}`
              : db
                ? `db: ${db.path} · schema v${db.schema_version}`
                : ""}
          </p>

      {metaPath && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-6"
          onClick={() => setMetaPath(null)}
        >
          <div
            className="max-h-full w-full max-w-2xl overflow-auto rounded-xl border border-[var(--mf-line-2)] bg-[var(--mf-panel)] p-5"
            onClick={(e) => e.stopPropagation()}
          >
            <div className="flex items-start gap-2">
              <h2 className="text-base font-semibold text-[var(--mf-text)]">
                {meta?.title ?? "Metadata"}
              </h2>
              <button
                onClick={() => setMetaPath(null)}
                className="ml-auto rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
              >
                Close
              </button>
            </div>
            {metaBusy && (
              <p className="mt-3 text-xs text-[var(--mf-text-3)]">Fetching metadata…</p>
            )}
            {(() => {
              const item = entries.find((e) => e.path === metaPath);
              if (!item) return null;
              return (
                <div className="mt-3 flex flex-wrap items-center gap-2">
                  <button
                    onClick={() => void toggleInfoList()}
                    className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                  >
                    {item.in_list ? "In my list ✓" : "Add to my list"}
                  </button>
                  <button
                    onClick={() => void rateInfo(1)}
                    title="Thumbs up"
                    className={`rounded-lg border px-3 py-1.5 text-xs ${
                      item.rating === 1 ? "border-[var(--mf-accent)] text-[var(--mf-accent)]" : "border-[var(--mf-line-2)] text-[var(--mf-text-2)]"
                    }`}
                  >
                    👍
                  </button>
                  <button
                    onClick={() => void rateInfo(-1)}
                    title="Thumbs down"
                    className={`rounded-lg border px-3 py-1.5 text-xs ${
                      item.rating === -1 ? "border-[var(--mf-accent)] text-[var(--mf-accent)]" : "border-[var(--mf-line-2)] text-[var(--mf-text-2)]"
                    }`}
                  >
                    👎
                  </button>
                </div>
              );
            })()}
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
                  <div className="font-mono text-[11px] text-[var(--mf-text-3)]">
                    {meta.provider} · {meta.year ?? "?"} · score{" "}
                    {(meta.score * 100).toFixed(0)}%
                  </div>
                  <p className="mt-2 whitespace-pre-line text-xs leading-relaxed text-[var(--mf-text-3)]">
                    {meta.overview || "No overview."}
                  </p>
                  <p className="mt-3 truncate font-mono text-[10px] text-[var(--mf-text-4)]">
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
  onNext,
}: {
  path: string;
  start: number;
  onClose: () => void;
  onNext: (path: string) => void;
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
  const [next, setNext] = useState<NextEpisode | null>(null);
  const [countdown, setCountdown] = useState(10);
  const askedNext = useRef(false);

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
            // Tracks appear a moment after the file opens, so retry briefly.
            void (async () => {
              for (let i = 0; i < 20 && !cancelled; i++) {
                const m = await invoke<PlayerStatus>("player_track_memory").catch(() => null);
                if (cancelled || !m || !m.open) return;
                setStatus(m);
                if (m.audio.length > 0 || m.subtitle.length > 0) {
                  // One more pass now that the tracks exist, to apply the match.
                  const applied = await invoke<PlayerStatus>("player_track_memory").catch(() => null);
                  if (!cancelled && applied && applied.open) setStatus(applied);
                  return;
                }
                await new Promise((r) => setTimeout(r, 250));
              }
            })();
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
      askedNext.current = false;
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

  // Ask for the next episode once the file ends, then count down to it.
  useEffect(() => {
    if (!status?.ended || askedNext.current) return;
    askedNext.current = true;
    invoke<NextEpisode | null>("next_episode_get", { path })
      .then((n) => {
        if (n) {
          setNext(n);
          setCountdown(10);
        }
      })
      .catch(() => {});
  }, [status?.ended, path]);

  useEffect(() => {
    if (!next) return;
    const id = window.setInterval(() => {
      setCountdown((c) => {
        if (c <= 1) {
          window.clearInterval(id);
          onNext(next.path);
          return 0;
        }
        return c - 1;
      });
    }, 1000);
    return () => window.clearInterval(id);
  }, [next, onNext]);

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

  async function skip(kind: "intro" | "credits") {
    try {
      setStatus(await invoke<PlayerStatus>("player_skip", { kind }));
    } catch (e) {
      setError(String(e));
    }
  }

  async function selectTrack(kind: "audio" | "sub", id: number) {
    try {
      setStatus(await invoke<PlayerStatus>("player_track_select", { kind, id }));
    } catch (e) {
      setError(String(e));
    }
  }

  function trackName(t: Track): string {
    const lang = t.lang ? t.lang.toUpperCase() : "Track";
    return t.title ? `${lang} · ${t.title}` : lang;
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

      <div className="border-t border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-4 py-3">
        <div className="flex items-center gap-2">
          <div className="truncate text-sm font-medium text-[var(--mf-text)]">
            {status?.title || "Loading…"}
          </div>
          <div className="ml-2 flex flex-wrap gap-1">
            {(status?.quality ?? []).map((t) => (
              <Badge key={`q-${t}`}>{t}</Badge>
            ))}
            {tags.map((t) => (
              <Badge key={t}>{t}</Badge>
            ))}
          </div>
          <div className="ml-auto flex items-center gap-3 font-mono text-[11px] text-[var(--mf-text-3)]">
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

        {(status?.intro || status?.credits) && (
          <div className="mt-2 flex flex-wrap gap-2">
            {status.intro && (
              <button
                onClick={() => void skip("intro")}
                className="rounded-lg border border-[var(--mf-line-2)] bg-[var(--mf-hover)] px-3 py-1.5 text-xs text-[var(--mf-text)] transition hover:bg-[var(--mf-active)]"
              >
                Skip Intro
              </button>
            )}
            {status.credits && (
              <button
                onClick={() => void skip("credits")}
                className="rounded-lg border border-[var(--mf-line-2)] bg-[var(--mf-hover)] px-3 py-1.5 text-xs text-[var(--mf-text)] transition hover:bg-[var(--mf-active)]"
              >
                Skip Credits
              </button>
            )}
          </div>
        )}

        {next && status?.ended && (
          <div className="mt-2 flex flex-wrap items-center gap-3 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-hover)] px-3 py-2">
            <span className="text-xs text-[var(--mf-text-2)]">
              Up next: {next.title}{" "}
              {next.season > 0 ? `S${pad(next.season)}E${pad(next.episode)}` : `E${pad(next.episode)}`} · playing in{" "}
              {countdown}s
            </span>
            <button
              onClick={() => onNext(next.path)}
              className="rounded-lg bg-[var(--mf-accent)] px-3 py-1 text-xs font-medium text-[var(--mf-accent-ink)]"
            >
              Play next
            </button>
            <button
              onClick={() => {
                setNext(null);
                void skip("credits");
              }}
              className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-active)]"
            >
              Watch credits
            </button>
            <button
              onClick={() => setNext(null)}
              className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-active)]"
            >
              Cancel
            </button>
          </div>
        )}

        {error && (
          <p className="mt-2 rounded-md border border-red-500/30 bg-red-950/30 px-2 py-1 text-xs text-red-300">
            {error}
          </p>
        )}

        <div className="mt-2 flex items-center gap-3">
          <button
            onClick={togglePause}
            className="w-16 rounded-lg bg-[var(--mf-accent)] px-3 py-1.5 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
          >
            {status?.paused ? "Play" : "Pause"}
          </button>
          <span className="w-14 text-right font-mono text-[11px] text-[var(--mf-text-3)]">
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
            className="h-1 flex-1 cursor-pointer appearance-none rounded bg-white/15 accent-[var(--mf-accent)]"
          />
          <span className="w-14 font-mono text-[11px] text-[var(--mf-text-3)]">
            {clock(duration)}
          </span>
          <span className="text-[11px] text-[var(--mf-text-3)]">vol</span>
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={Math.round(status?.volume ?? 0)}
            onChange={(e) => changeVolume(Number(e.target.value))}
            className="w-24 accent-[var(--mf-accent)]"
          />
          {status && status.audio.length > 0 && (
            <select
              title="Audio track"
              value={status.audio.find((t) => t.selected)?.id ?? 0}
              onChange={(e) => void selectTrack("audio", Number(e.target.value))}
              className="max-w-36 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-1.5 text-[11px] text-[var(--mf-text-2)] outline-none"
            >
              {status.audio.map((t) => (
                <option key={t.id} value={t.id}>
                  {trackName(t)}
                </option>
              ))}
            </select>
          )}
          {status && status.subtitle.length > 0 && (
            <select
              title="Subtitle track"
              value={status.subtitle.find((t) => t.selected)?.id ?? 0}
              onChange={(e) => void selectTrack("sub", Number(e.target.value))}
              className="max-w-36 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-1.5 text-[11px] text-[var(--mf-text-2)] outline-none"
            >
              <option value={0}>Subtitles: off</option>
              {status.subtitle.map((t) => (
                <option key={t.id} value={t.id}>
                  {trackName(t)}
                </option>
              ))}
            </select>
          )}
          <button
            onClick={() => void closePlayer()}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}

const PAGES: { id: Page; label: string; glyph: string }[] = [
  { id: "home", label: "Home", glyph: "⌂" },
  { id: "library", label: "Library", glyph: "▦" },
  { id: "history", label: "Recently Watched", glyph: "◷" },
  { id: "list", label: "My List", glyph: "♥" },
  { id: "recap", label: "Recap", glyph: "▤" },
  { id: "settings", label: "Settings", glyph: "⚙" },
];

const TAB_LABELS: Record<LibraryTab, string> = {
  all: "All",
  movies: "Movies",
  series: "Series",
  anime: "Anime",
  review: "Needs review",
};

const ACCENTS: { name: string; color: string; hover: string }[] = [
  { name: "Blue", color: "#7aa2ff", hover: "#a9c4ff" },
  { name: "Violet", color: "#a78bfa", hover: "#c4b5fd" },
  { name: "Green", color: "#34d399", hover: "#6ee7b7" },
  { name: "Amber", color: "#f59e0b", hover: "#fbbf24" },
  { name: "Rose", color: "#fb7185", hover: "#fda4af" },
];

function readPage(): Page {
  const raw = window.location.hash.replace(/^#\/?/, "");
  return (PAGES.find((p) => p.id === raw)?.id ?? "library") as Page;
}

/// Writes the look onto the document as data-theme plus two CSS variables.
function paintLook(look: Appearance) {
  const media = window.matchMedia?.("(prefers-color-scheme: light)");
  const theme =
    look.theme === "system"
      ? media && media.matches
        ? "light"
        : "dark"
      : look.theme;
  document.documentElement.dataset.theme = theme;
  const preset = ACCENTS.find((a) => a.color === look.accent) ?? ACCENTS[0];
  document.documentElement.style.setProperty("--mf-accent", preset.color);
  document.documentElement.style.setProperty("--mf-accent-2", preset.hover);
}

function EmptyState({
  title,
  note,
  action,
  onAction,
}: {
  title: string;
  note: string;
  action?: string;
  onAction?: () => void;
}) {
  return (
    <section
      data-empty="1"
      className="rounded-xl border border-dashed border-[var(--mf-line-2)] bg-[var(--mf-panel-2)] p-8 text-center"
    >
      <p className="text-sm text-[var(--mf-text-2)]">{title}</p>
      <p className="mt-1 text-xs text-[var(--mf-text-4)]">{note}</p>
      {action && onAction && (
        <button
          onClick={onAction}
          className="mt-3 rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
        >
          {action}
        </button>
      )}
    </section>
  );
}

const WIZARD_STEPS = ["Profile", "Folder", "Metadata", "Finish"];

function Wizard({
  profiles,
  onDone,
  onRenamed,
}: {
  profiles: Profile[];
  onDone: () => void;
  onRenamed: (profile: Profile) => void;
}) {
  const [step, setStep] = useState(0);
  const [name, setName] = useState(profiles.find((p) => p.active)?.name ?? "Me");
  const [folder, setFolder] = useState("");
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [scanNote, setScanNote] = useState<string | null>(null);
  const [keyNote, setKeyNote] = useState<string | null>(null);

  const active = profiles.find((p) => p.active) ?? profiles[0];

  async function saveName() {
    setError(null);
    if (!active) return;
    try {
      const renamed = await invoke<Profile>("profile_rename", {
        id: active.id,
        name: name.trim() || "Me",
      });
      // Show the new name in the top-right picker as soon as the wizard closes.
      onRenamed(renamed);
      setStep(1);
    } catch (e) {
      setError(String(e));
    }
  }

  async function scanFolder() {
    setError(null);
    if (!folder.trim()) {
      setStep(2);
      return;
    }
    setBusy(true);
    try {
      const r = await invoke<ScanReport>("library_scan", { path: folder.trim() });
      setScanNote(`Scanned ${r.files_seen} files and added ${r.added}.`);
      setBusy(false);
      setStep(2);
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  }

  async function saveKey() {
    setError(null);
    if (!key.trim()) {
      setStep(3);
      return;
    }
    setBusy(true);
    try {
      await invoke("set_tmdb_key", { key: key.trim() });
      setKeyNote("TMDB key saved.");
      setBusy(false);
      setStep(3);
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  }

  async function finish() {
    setError(null);
    setBusy(true);
    try {
      await invoke("onboarding_complete");
      onDone();
    } catch (e) {
      setBusy(false);
      setError(String(e));
    }
  }

  return (
    <div className="flex h-full items-center justify-center bg-[var(--mf-bg)] px-6 text-[var(--mf-text)]">
      <div className="w-full max-w-lg rounded-2xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-6">
        <div className="flex items-center gap-2">
          <span className="text-base font-semibold">MoonFros Player</span>
          <span className="ml-auto text-[11px] text-[var(--mf-text-3)]">
            Step {step + 1} of {WIZARD_STEPS.length}
          </span>
        </div>
        <div className="mt-3 flex gap-1">
          {WIZARD_STEPS.map((label, i) => (
            <div
              key={label}
              className={`h-1 flex-1 rounded-full ${i <= step ? "bg-[var(--mf-accent)]" : "bg-[var(--mf-hover)]"}`}
            />
          ))}
        </div>

        {step === 0 && (
          <div className="mt-5 space-y-3">
            <h1 className="text-lg font-semibold">Welcome to MoonFros Player</h1>
            <p className="text-xs text-[var(--mf-text-3)]">
              Give this profile a name. Its watch progress stays separate from other profiles.
            </p>
            <label className="block text-[11px] text-[var(--mf-text-3)]" htmlFor="wizard-name">
              Profile name
            </label>
            <input
              id="wizard-name"
              title="Profile name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              className="w-full rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 text-sm outline-none focus:border-[var(--mf-accent)]"
            />
            <button
              onClick={() => void saveName()}
              className="w-full rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-sm font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
            >
              Next
            </button>
          </div>
        )}

        {step === 1 && (
          <div className="mt-5 space-y-3">
            <h1 className="text-lg font-semibold">Add your first folder</h1>
            <p className="text-xs text-[var(--mf-text-3)]">
              Point at a folder of video files. You can add more folders later in Settings.
            </p>
            <input
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
              placeholder="Folder path"
              title="Folder path"
              className="w-full rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 font-mono text-xs outline-none focus:border-[var(--mf-accent)]"
            />
            <button
              onClick={() => void scanFolder()}
              disabled={busy}
              className="w-full rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-sm font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:opacity-40"
            >
              {busy ? "Scanning…" : "Scan folder"}
            </button>
            <button
              onClick={() => setStep(2)}
              className="w-full rounded-lg border border-[var(--mf-line-2)] px-4 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
            >
              Skip for now
            </button>
            {scanNote && <p className="text-xs text-[var(--mf-text-3)]">{scanNote}</p>}
          </div>
        )}

        {step === 2 && (
          <div className="mt-5 space-y-3">
            <h1 className="text-lg font-semibold">Add a TMDB key (optional)</h1>
            <p className="text-xs text-[var(--mf-text-3)]">
              A TMDB API key adds posters, years and show details. Without it, files keep their
              parsed names.
            </p>
            <input
              value={key}
              onChange={(e) => setKey(e.target.value)}
              placeholder="TMDB API key"
              title="TMDB key"
              className="w-full rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 font-mono text-xs outline-none focus:border-[var(--mf-accent)]"
            />
            <button
              onClick={() => void saveKey()}
              disabled={busy}
              className="w-full rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-sm font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:opacity-40"
            >
              {key.trim() ? "Save key" : "Next"}
            </button>
            <button
              onClick={() => setStep(3)}
              className="w-full rounded-lg border border-[var(--mf-line-2)] px-4 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
            >
              Skip for now
            </button>
          </div>
        )}

        {step === 3 && (
          <div className="mt-5 space-y-3">
            <h1 className="text-lg font-semibold">You are ready</h1>
            <ul className="space-y-1 text-xs text-[var(--mf-text-3)]">
              <li>Profile: {name.trim() || "Me"}</li>
              <li>Folder: {folder.trim() || "none yet, add one in Settings"}</li>
              <li>TMDB key: {keyNote ? "saved" : "not set"}</li>
              {scanNote && <li>{scanNote}</li>}
            </ul>
            <button
              onClick={() => void finish()}
              disabled={busy}
              className="w-full rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-sm font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:opacity-40"
            >
              Finish
            </button>
          </div>
        )}

        {error && <p className="mt-3 text-xs text-red-400">{error}</p>}
      </div>
    </div>
  );
}

function PageTitle({ title, note }: { title: string; note: string }) {
  return (
    <div>
      <h2 className="text-lg font-semibold">{title}</h2>
      <p className="mt-1 text-xs text-[var(--mf-text-3)]">{note}</p>
    </div>
  );
}

function shuffle<T>(items: T[]): T[] {
  const out = items.slice();
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(Math.random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function HomeRow({
  title,
  entries,
  onPlay,
}: {
  title: string;
  entries: LibEntry[];
  onPlay: (path: string, start: number) => void;
}) {
  if (entries.length === 0) return null;
  return (
    <section>
      <h3 className="text-sm font-semibold text-[var(--mf-text)]">{title}</h3>
      <div className="mt-2 flex gap-3 overflow-x-auto pb-2">
        {entries.map((e) => (
          <button
            key={e.id}
            onClick={() => onPlay(e.path, resumeAt(e))}
            className="w-44 shrink-0 overflow-hidden rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] text-left transition hover:border-[var(--mf-accent)]/60"
          >
            <div className="relative flex aspect-video items-center justify-center overflow-hidden bg-gradient-to-br from-[#1b2340] to-[#0a0d17]">
              {e.meta_poster ? (
                <img
                  src={e.meta_poster}
                  alt=""
                  className="absolute inset-0 h-full w-full object-cover opacity-80"
                  referrerPolicy="no-referrer"
                />
              ) : (
                <span className="text-lg text-white/25">
                  {(e.meta_title ?? e.title ?? "?").slice(0, 1).toUpperCase()}
                </span>
              )}
              {resumeAt(e) > 0 && (
                <div className="absolute bottom-0 left-0 h-1 bg-[var(--mf-accent)]" style={{ width: `${Math.min(100, (e.position_ms / Math.max(1, e.duration_ms)) * 100)}%` }} />
              )}
            </div>
            <div className="truncate p-2 text-xs text-[var(--mf-text-2)]">
              {e.meta_title ?? e.title ?? e.relative_path}
            </div>
          </button>
        ))}
      </div>
    </section>
  );
}

function HomePage({
  profileId,
  onPlay,
  onInfo,
  onGo,
}: {
  profileId: number | null;
  onPlay: (path: string, start: number) => void;
  onInfo: (path: string) => void;
  onGo: (page: Page) => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [picks, setPicks] = useState<LibEntry[]>([]);
  const [slide, setSlide] = useState(0);
  const [paused, setPaused] = useState(false);

  useEffect(() => {
    invoke<LibraryOverview>("library_overview")
      .then((v) => {
        setView(v);
        setPicks(shuffle(v.entries).slice(0, 5));
        setSlide(0);
      })
      .catch(() => setView(null));
  }, [profileId]);

  const count = picks.length;
  useEffect(() => {
    if (paused || count < 2) return;
    const id = window.setInterval(() => setSlide((s) => (s + 1) % count), 8000);
    return () => window.clearInterval(id);
  }, [paused, count]);

  const entries = view?.entries ?? [];
  const hero = picks[slide] ?? null;
  const resume = entries.filter((e) => resumeAt(e) > 0);
  const recent = entries
    .slice()
    .sort((a, b) => b.added_at.localeCompare(a.added_at))
    .slice(0, 12);
  const movies = entries.filter((e) => e.kind === "movie");
  const episodes = entries.filter((e) => e.kind === "episode");

  if (entries.length === 0) {
    return (
      <div className="mx-auto max-w-6xl space-y-4">
        <h2 className="text-2xl font-semibold">Home</h2>
        <EmptyState
          title="Your library is empty."
          note="Add a folder of video files in Settings and scan it. Then Home fills with your titles."
          action="Open Settings"
          onAction={() => onGo("settings")}
        />
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-6xl space-y-6">
      {hero && (
        <section
          title="Hero"
          onMouseEnter={() => setPaused(true)}
          onMouseLeave={() => setPaused(false)}
          className="relative overflow-hidden rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)]"
        >
          <div className="relative flex min-h-[240px] items-end">
            {hero.meta_poster ? (
              <img
                src={hero.meta_poster}
                alt=""
                className="absolute inset-0 h-full w-full object-cover opacity-40"
                referrerPolicy="no-referrer"
              />
            ) : (
              <div className="absolute inset-0 bg-gradient-to-br from-[#1b2340] to-[#0a0d17]" />
            )}
            <div className="relative w-full bg-gradient-to-t from-black/70 to-transparent p-6">
              <div className="font-mono text-[11px] uppercase tracking-widest text-white/50">
                Pick {slide + 1} of {count}
              </div>
              <h2 className="mt-1 max-w-xl text-2xl font-semibold text-white">
                {hero.meta_title ?? hero.title ?? hero.relative_path}
              </h2>
              <p className="mt-1 text-xs text-white/60">
                {[hero.meta_year ?? hero.year, hero.duration_ms > 0 ? clock(hero.duration_ms / 1000) : null, hero.meta_provider]
                  .filter(Boolean)
                  .join(" · ")}
              </p>
              {hero.meta_overview && (
                <p className="mt-2 max-w-xl text-xs leading-relaxed text-white/55">
                  {hero.meta_overview.length > 220 ? `${hero.meta_overview.slice(0, 220)}…` : hero.meta_overview}
                </p>
              )}
              <div className="mt-4 flex flex-wrap gap-2">
                <button
                  onClick={() => onPlay(hero.path, resumeAt(hero))}
                  className="rounded-lg bg-[var(--mf-accent)] px-4 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
                >
                  Play
                </button>
                <button
                  onClick={() => onInfo(hero.path)}
                  className="rounded-lg border border-white/25 px-4 py-2 text-xs text-white/80 transition hover:bg-white/10"
                >
                  More info
                </button>
              </div>
              {count > 1 && (
                <div className="mt-4 flex gap-1.5">
                  {picks.map((p, i) => (
                    <button
                      key={p.id}
                      title={`Slide ${i + 1}`}
                      onClick={() => setSlide(i)}
                      className={`h-1.5 w-6 rounded-full transition ${i === slide ? "bg-[var(--mf-accent)]" : "bg-white/25"}`}
                    />
                  ))}
                </div>
              )}
            </div>
          </div>
        </section>
      )}

      <HomeRow title="Continue watching" entries={resume} onPlay={onPlay} />
      <HomeRow title="Recently added" entries={recent} onPlay={onPlay} />
      <HomeRow title="Movies" entries={movies} onPlay={onPlay} />
      <HomeRow title="Episodes" entries={episodes} onPlay={onPlay} />
    </div>
  );
}

const HISTORY_GROUPS = ["Today", "Yesterday", "This week", "Earlier"] as const;

function historyGroup(days: number): (typeof HISTORY_GROUPS)[number] {
  if (days <= 0) return "Today";
  if (days === 1) return "Yesterday";
  if (days <= 7) return "This week";
  return "Earlier";
}

function HistoryPage({
  profileId,
  onPlay,
  onGo,
}: {
  profileId: number | null;
  onPlay: (path: string, start: number) => void;
  onGo: (page: Page) => void;
}) {
  const [rows, setRows] = useState<HistoryEntry[]>([]);
  const load = useCallback(async () => {
    try {
      setRows(await invoke<HistoryEntry[]>("history_list"));
    } catch {
      setRows([]);
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load, profileId]);

  async function remove(id: number) {
    try {
      await invoke("history_remove", { sessionId: id });
      await load();
    } catch {
      /* keep the row */
    }
  }

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <PageTitle
        title="Recently Watched"
        note="Watch sessions for the active profile, newest first."
      />
      {rows.length === 0 ? (
        <EmptyState
          title="No watch history for this profile yet."
          note="Open the Library and press Play on a file. Its session shows up here."
          action="Open Library"
          onAction={() => onGo("library")}
        />
      ) : (
        HISTORY_GROUPS.map((group) => {
          const items = rows.filter((r) => historyGroup(r.days_ago) === group);
          if (items.length === 0) return null;
          return (
            <section key={group}>
              <h3 className="text-sm font-semibold text-[var(--mf-text)]">{group}</h3>
              <ul className="mt-2 space-y-1">
                {items.map((r) => (
                  <li
                    key={r.id}
                    className="flex flex-wrap items-center gap-3 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
                  >
                    <span className="min-w-0 flex-1 truncate text-xs text-[var(--mf-text-2)]">{r.title}</span>
                    <span className="font-mono text-[11px] text-[var(--mf-text-3)]">
                      {clock(r.end_position_ms / 1000)}
                    </span>
                    <span className="text-[11px] text-[var(--mf-text-4)]">{r.started_at}</span>
                    <button
                      onClick={() => onPlay(r.path, r.end_position_ms / 1000)}
                      className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                    >
                      {r.end_position_ms > 1000 ? "Resume" : "Play"}
                    </button>
                    <button
                      onClick={() => void remove(r.id)}
                      className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                    >
                      Remove
                    </button>
                  </li>
                ))}
              </ul>
            </section>
          );
        })
      )}
    </div>
  );
}

function MyListPage({
  profileId,
  onPlay,
  onGo,
}: {
  profileId: number | null;
  onPlay: (path: string, start: number) => void;
  onGo: (page: Page) => void;
}) {
  const [rows, setRows] = useState<ListEntry[]>([]);
  const load = useCallback(async () => {
    try {
      setRows(await invoke<ListEntry[]>("my_list_get"));
    } catch {
      setRows([]);
    }
  }, []);
  useEffect(() => {
    void load();
  }, [load, profileId]);

  async function toggle(path: string) {
    try {
      await invoke("my_list_toggle", { path });
      await load();
    } catch {
      /* keep the row */
    }
  }

  async function rate(path: string, value: number, current: number | null) {
    try {
      await invoke("rating_set", { path, value: current === value ? 0 : value });
      await load();
    } catch {
      /* keep the row */
    }
  }

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <PageTitle
        title="My List"
        note="Saved titles for the active profile. Press Add to my list on any item's Info panel."
      />
      {rows.length === 0 ? (
        <EmptyState
          title="Nothing saved yet."
          note="Open the Library, press Info on a card and choose Add to my list."
          action="Open Library"
          onAction={() => onGo("library")}
        />
      ) : (
        <ul className="space-y-1">
          {rows.map((r) => (
            <li
              key={r.media_item_id}
              className="flex flex-wrap items-center gap-3 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
            >
              <div className="h-12 w-20 shrink-0 overflow-hidden rounded bg-gradient-to-br from-[#1b2340] to-[#0a0d17]">
                {r.poster && (
                  <img src={r.poster} alt="" className="h-full w-full object-cover" referrerPolicy="no-referrer" />
                )}
              </div>
              <span className="min-w-0 flex-1 truncate text-xs text-[var(--mf-text-2)]">{r.title}</span>
              <button
                onClick={() => void rate(r.path, 1, r.rating)}
                title="Thumbs up"
                className={`rounded-md border px-2 py-1 text-[11px] ${
                  r.rating === 1 ? "border-[var(--mf-accent)] text-[var(--mf-accent)]" : "border-[var(--mf-line-2)] text-[var(--mf-text-2)]"
                }`}
              >
                👍
              </button>
              <button
                onClick={() => void rate(r.path, -1, r.rating)}
                title="Thumbs down"
                className={`rounded-md border px-2 py-1 text-[11px] ${
                  r.rating === -1 ? "border-[var(--mf-accent)] text-[var(--mf-accent)]" : "border-[var(--mf-line-2)] text-[var(--mf-text-2)]"
                }`}
              >
                👎
              </button>
              <button
                onClick={() => onPlay(r.path, 0)}
                className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
              >
                Play
              </button>
              <button
                onClick={() => void toggle(r.path)}
                title="Remove from my list"
                className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
              >
                Remove
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

const MONTH_NAMES = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];

function monthLabel(key: string): string {
  const [year, month] = key.split("-");
  const name = MONTH_NAMES[Number(month) - 1];
  return name ? `${name} ${year}` : key;
}

function watchTime(sec: number): string {
  const s = Math.max(0, Math.round(sec));
  const h = Math.floor(s / 3600);
  const m = Math.round((s % 3600) / 60);
  if (h > 0) return m > 0 ? `${h} h ${m} min` : `${h} h`;
  if (m > 0) return `${m} min`;
  return `${s} s`;
}

function RecapBars({
  title,
  buckets,
  labelOf,
}: {
  title: string;
  buckets: RecapBucket[];
  labelOf: (label: string) => string;
}) {
  const max = Math.max(1, ...buckets.map((b) => b.seconds));
  return (
    <section>
      <h3 className="text-sm font-semibold text-[var(--mf-text)]">{title}</h3>
      <ul className="mt-2 space-y-1">
        {buckets.map((b) => (
          <li
            key={b.label}
            className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
          >
            <div className="flex items-center justify-between gap-3 text-xs">
              <span className="text-[var(--mf-text-2)]">{labelOf(b.label)}</span>
              <span className="text-[var(--mf-text-3)]">
                {watchTime(b.seconds)} · {b.sessions} {b.sessions === 1 ? "session" : "sessions"}
              </span>
            </div>
            <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-[var(--mf-hover)]">
              <div
                className="h-full rounded-full bg-[var(--mf-accent)]"
                style={{ width: `${Math.max(2, Math.round((b.seconds / max) * 100))}%` }}
              />
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}

function RecapPage({
  profileId,
  onGo,
}: {
  profileId: number | null;
  onGo: (page: Page) => void;
}) {
  const [recap, setRecap] = useState<Recap | null>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    setFailed(false);
    invoke<Recap>("recap_get")
      .then(setRecap)
      .catch(() => {
        setRecap(null);
        setFailed(true);
      });
  }, [profileId]);

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <PageTitle title="Recap" note="Watch time for the active profile, from its sessions." />
      {failed ? (
        <p className="text-sm text-[var(--mf-text-3)]">Could not read watch time.</p>
      ) : !recap ? (
        <p className="text-sm text-[var(--mf-text-3)]">Reading watch time…</p>
      ) : recap.total_sessions === 0 ? (
        <EmptyState
          title="No watch sessions for this profile yet."
          note="Watch something from the Library. Your watch time appears here by month and year."
          action="Open Library"
          onAction={() => onGo("library")}
        />
      ) : (
        <>
          <div className="flex flex-wrap gap-2">
            <Stat label="total watch time" value={watchTime(recap.total_seconds)} />
            <Stat label="sessions" value={recap.total_sessions} />
            <Stat label="titles watched" value={recap.titles} />
            <Stat label="years with sessions" value={recap.years.length} />
          </div>
          <RecapBars title="By year" buckets={recap.years} labelOf={(l) => l} />
          <RecapBars title="By month" buckets={recap.months} labelOf={monthLabel} />
        </>
      )}
    </div>
  );
}

function SettingsPage({
  look,
  onLook,
  db,
  dbError,
}: {
  look: Appearance;
  onLook: (next: Appearance) => void;
  db: DbStatus | null;
  dbError: string | null;
}) {
  const [tmdbSet, setTmdbSet] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyMsg, setKeyMsg] = useState<string | null>(null);
  const [backupPath, setBackupPath] = useState("");
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);

  useEffect(() => {
    if (!db?.path) return;
    const dir = db.path.replace(/[\\/][^\\/]+$/, "");
    setBackupPath(`${dir}\\moonfros-backup.mfb`);
  }, [db?.path]);

  async function saveBackup() {
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const info = await invoke<BackupInfo>("backup_create", { path: backupPath });
      setBackupMsg(
        `Backup saved: ${Math.max(1, Math.round(info.bytes / 1024))} KB, schema v${info.schema_version}, ${info.profiles} profiles, ${info.files} files.`
      );
    } catch (e) {
      setBackupMsg(String(e));
    } finally {
      setBackupBusy(false);
    }
  }

  async function restoreBackup() {
    setBackupBusy(true);
    setBackupMsg(null);
    try {
      const info = await invoke<BackupInfo>("backup_restore", { path: backupPath });
      setBackupMsg(
        `Restored schema v${info.schema_version} with ${info.profiles} profiles and ${info.files} files. Reloading…`
      );
      const testMode = (window as unknown as { __MF_UITEST_MODE?: string }).__MF_UITEST_MODE;
      if (!testMode) window.setTimeout(() => window.location.reload(), 1200);
    } catch (e) {
      setBackupMsg(String(e));
    } finally {
      setBackupBusy(false);
    }
  }

  useEffect(() => {
    invoke<MetadataStatus>("metadata_status")
      .then((s) => setTmdbSet(s.tmdb_key_set))
      .catch(() => {});
  }, []);

  async function saveKey() {
    setKeyBusy(true);
    setKeyMsg(null);
    try {
      await invoke("set_tmdb_key", { key: keyInput });
      setTmdbSet(true);
      setKeyInput("");
      setKeyMsg("Key saved.");
    } catch (e) {
      setKeyMsg(String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <PageTitle
        title="Settings"
        note="Theme, accent, metadata and backups are saved in the database."
      />
      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Backup</h3>
        <p className="mt-1 text-xs text-[var(--mf-text-3)]">
          One file holds the library, settings and profiles. Restore checks the file before it
          replaces the current data.
        </p>
        <div className="mt-3 flex flex-wrap items-center gap-2">
          <input
            title="Backup path"
            value={backupPath}
            onChange={(e) => setBackupPath(e.target.value)}
            placeholder="Backup file path"
            className="min-w-0 flex-1 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 font-mono text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
          />
          <button
            onClick={() => void saveBackup()}
            disabled={backupBusy || !backupPath.trim()}
            className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            Save backup
          </button>
          <button
            onClick={() => void restoreBackup()}
            disabled={backupBusy || !backupPath.trim()}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            Restore backup
          </button>
        </div>
        {backupMsg && (
          <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{backupMsg}</p>
        )}
      </section>
      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Look</h3>
        <div className="mt-3 flex flex-wrap items-center gap-3">
          <label className="text-xs text-[var(--mf-text-3)]" htmlFor="theme">
            Theme
          </label>
          <select
            id="theme"
            title="Theme"
            value={look.theme}
            onChange={(e) => onLook({ ...look, theme: e.target.value as Theme })}
            className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-2 py-1.5 text-xs text-[var(--mf-text-2)] outline-none"
          >
            <option value="dark">Dark</option>
            <option value="light">Light</option>
            <option value="system">Follow Windows</option>
          </select>
        </div>
        <div className="mt-4 flex flex-wrap items-center gap-2">
          <span className="text-xs text-[var(--mf-text-3)]">Accent</span>
          {ACCENTS.map((a) => (
            <button
              key={a.name}
              title={`Accent ${a.name}`}
              onClick={() => onLook({ ...look, accent: a.color })}
              className={`h-7 w-7 rounded-full border-2 transition ${
                look.accent === a.color ? "border-white/80" : "border-transparent"
              }`}
              style={{ background: a.color }}
            />
          ))}
        </div>
      </section>
      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Metadata</h3>
        <p className="mt-2 text-xs leading-relaxed text-[var(--mf-text-3)]">
          Anime uses AniList and needs no key. Movies use TMDB. The key is saved
          in your local database, never in the project files.
        </p>
        <div className="mt-3 flex flex-wrap gap-2">
          <input
            type="password"
            title="TMDB key"
            value={keyInput}
            onChange={(e) => setKeyInput(e.target.value)}
            placeholder={tmdbSet ? "A key is saved; paste a new one to replace it" : "Paste your TMDB v3 API key"}
            className="min-w-0 flex-1 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 font-mono text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
          />
          <button
            onClick={() => void saveKey()}
            disabled={keyBusy || !keyInput.trim()}
            className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {keyBusy ? "Saving…" : "Save key"}
          </button>
        </div>
        <p className="mt-2 text-[11px] text-[var(--mf-text-4)]">
          {keyMsg ?? (tmdbSet ? "A TMDB key is set." : "No TMDB key yet. Anime matching still works.")}
        </p>
      </section>

      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Storage</h3>
        <p className="mt-2 break-all font-mono text-[11px] text-[var(--mf-text-3)]">
          {dbError ? `database error: ${dbError}` : db ? `${db.path} · schema v${db.schema_version}` : "no database yet"}
        </p>
      </section>
    </div>
  );
}

function Shell() {
  const [page, setPage] = useState<Page>(readPage);
  const [collapsed, setCollapsed] = useState(false);
  const [look, setLook] = useState<Appearance>({ theme: "dark", accent: "#7aa2ff" });
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [activeId, setActiveId] = useState<number | null>(null);
  const [db, setDb] = useState<DbStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [play, setPlay] = useState<{ path: string; start: number } | null>(null);
  const [playCount, setPlayCount] = useState(0);
  const [pendingInfo, setPendingInfo] = useState<string | null>(null);
  const [onboarding, setOnboarding] = useState<boolean | null>(null);

  const openPlayer = useCallback((path: string, start: number) => {
    setPlay({ path, start });
  }, []);

  const loadProfiles = useCallback(async () => {
    try {
      const list = await invoke<Profile[]>("profiles_list");
      setProfiles(list);
      const active = list.find((p) => p.active);
      if (active) setActiveId(active.id);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    const onHash = () => setPage(readPage());
    window.addEventListener("hashchange", onHash);
    invoke<DbStatus>("db_status")
      .then(setDb)
      .catch((e) => setError(String(e)));
    invoke<Appearance>("appearance_get")
      .then((l) => {
        setLook(l);
        paintLook(l);
      })
      .catch(() => {});
    // Old on-screen tests start on a fresh data dir; only the P8 tests want the wizard.
    const testMode = (window as unknown as { __MF_UITEST_MODE?: string }).__MF_UITEST_MODE;
    const wizardAllowed = !testMode || testMode === "p8" || testMode === "p8e";
    invoke<OnboardingStatus>("onboarding_status")
      .then((s) => setOnboarding(!s.complete && wizardAllowed))
      .catch(() => setOnboarding(false));
    void loadProfiles();
    return () => window.removeEventListener("hashchange", onHash);
  }, [loadProfiles]);

  useEffect(() => {
    if (look.theme !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const onChange = () => paintLook(look);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [look]);

  function go(next: Page) {
    window.location.hash = `#/${next}`;
    setPage(next);
  }

  async function saveLook(next: Appearance) {
    setLook(next);
    paintLook(next);
    try {
      setLook(await invoke<Appearance>("appearance_set", { theme: next.theme, accent: next.accent }));
    } catch (e) {
      setError(String(e));
    }
  }

  async function switchProfile(id: number) {
    try {
      await invoke("profile_set_active", { id });
      setActiveId(id);
      await loadProfiles();
    } catch (e) {
      setError(String(e));
    }
  }

  async function newProfile() {
    try {
      await invoke<Profile>("profile_create", { name: `Profile ${profiles.length + 1}` });
      await loadProfiles();
    } catch (e) {
      setError(String(e));
    }
  }

  const current = PAGES.find((p) => p.id === page) ?? PAGES[1];

  if (onboarding && !play) {
    return (
      <Wizard
        profiles={profiles}
        onRenamed={(renamed) =>
          setProfiles((list) => list.map((p) => (p.id === renamed.id ? renamed : p)))
        }
        onDone={() => {
          // Reload first, so the header never renders with the old name.
          void loadProfiles().then(() => {
            setOnboarding(false);
            go("library");
          });
        }}
      />
    );
  }

  if (play) {
    return (
      <Player
        path={play.path}
        start={play.start}
        onClose={() => {
          setPlay(null);
          setPlayCount((n) => n + 1);
        }}
        onNext={(nextPath) => setPlay({ path: nextPath, start: 0 })}
      />
    );
  }

  return (
    <div className="flex h-full bg-[var(--mf-bg)] text-[var(--mf-text)]">
      <aside
        className={`flex shrink-0 flex-col border-r border-[var(--mf-line)] bg-[var(--mf-panel)] py-4 transition-[width] ${
          collapsed ? "w-16" : "w-56"
        }`}
      >
        <div className="px-4">
          <div className="truncate text-base font-semibold">
            {collapsed ? "M" : brand.name}
          </div>
          {!collapsed && (
            <div className="mt-0.5 truncate text-[11px] text-[var(--mf-text-3)]">{brand.maker}</div>
          )}
        </div>
        <nav className="mt-5 flex flex-col gap-1 px-2">
          {PAGES.map((p) => (
            <button
              key={p.id}
              onClick={() => go(p.id)}
              title={p.label}
              className={`flex items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition ${
                page === p.id
                  ? "bg-[var(--mf-hover)] text-white/90"
                  : "text-[var(--mf-text-3)] hover:bg-[var(--mf-hover)] hover:text-[var(--mf-text)]"
              }`}
            >
              <span className="w-4 text-center text-[var(--mf-accent)]">{p.glyph}</span>
              {!collapsed && <span className="truncate">{p.label}</span>}
            </button>
          ))}
        </nav>
        <button
          onClick={() => setCollapsed(!collapsed)}
          className="mx-2 mt-auto rounded-lg px-3 py-2 text-left text-xs text-[var(--mf-text-3)] transition hover:bg-[var(--mf-hover)]"
        >
          {collapsed ? "»" : "« Collapse"}
        </button>
      </aside>

      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center gap-3 border-b border-[var(--mf-line)] px-6 py-3">
          <h1 className="text-sm font-semibold">{current.label}</h1>
          <div className="ml-auto flex items-center gap-2">
            <select
              value={activeId ?? ""}
              onChange={(e) => void switchProfile(Number(e.target.value))}
              title="Profile"
              className="rounded-lg border border-[var(--mf-line-2)] bg-[var(--mf-panel-2)] px-2 py-1.5 text-xs text-[var(--mf-text-2)] outline-none"
            >
              {profiles.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
            <button
              onClick={newProfile}
              className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
            >
              New profile
            </button>
          </div>
        </header>
        {error && (
          <p className="px-6 pt-3 text-xs text-red-400">{error}</p>
        )}
        <main className="flex-1 overflow-auto px-6 py-5">
          {page === "library" && (
            <Library
              db={db}
              dbError={error}
              profileId={activeId}
              onPlay={openPlayer}
              playVersion={playCount}
              infoPath={pendingInfo}
              onInfoHandled={() => setPendingInfo(null)}
              onGo={go}
            />
          )}
          {page === "home" && (
            <HomePage
              profileId={activeId}
              onPlay={openPlayer}
              onInfo={(path) => {
                setPendingInfo(path);
                go("library");
              }}
              onGo={go}
            />
          )}
          {page === "history" && (
            <HistoryPage profileId={activeId} onPlay={openPlayer} onGo={go} />
          )}
          {page === "list" && (
            <MyListPage profileId={activeId} onPlay={openPlayer} onGo={go} />
          )}
          {page === "recap" && <RecapPage profileId={activeId} onGo={go} />}
          {page === "settings" && (
            <SettingsPage look={look} onLook={saveLook} db={db} dbError={error} />
          )}
        </main>
      </div>
    </div>
  );
}

export default function App() {
  return <Shell />;
}
