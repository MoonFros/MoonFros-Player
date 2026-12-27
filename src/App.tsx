import { Fragment, useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { artwork, useArtwork } from "./artwork";
import { MetadataDialog } from "./MetadataDialog";
import { AutoFindPanel, EnrichPanel, HealthPanel, UpdatePanel, UpdatePopup, isUpdatePostponed, type UpdateInfo } from "./Panels";
import { brand } from "./brand";
import { MobileChrome, type MobileNavItem } from "./mobile";
import { Player } from "./player/Player";
import {
  Hero,
  Icon,
  MediaRow,
  AppChrome,
  AlphabetIndex,
  type HeroSlide,
  type IconName,
  type MediaCardData,
  type PreviewAction,
  type SearchItem,
} from "./ui";

// True on Android. Set when app_platform answers, so screens lower in the tree
// can branch without passing a prop down every level.
let ANDROID = false;
function onAndroid(): boolean {
  return ANDROID;
}

type ScanReport = {
  folder: string;
  files_seen: number;
  added: number;
  updated: number;
  moved?: number;
  missing: number;
  errors: string[];
  warning?: string | null;
  duration_ms: number;
};

type CleanupReport = { files: number; items: number };

type LibraryTab = "all" | "movies" | "series" | "anime" | "review";

type FolderStatus = "available" | "drive_disconnected" | "folder_missing";

type FolderInfo = {
  id: number;
  path: string;
  files: number;
  missing: number;
  online: boolean;
  status: FolderStatus;
  last_checked_at: string | null;
};

/** New file found by a change scan, waiting for the user to add it. */
type PendingFile = {
  id: number;
  folder_id: number;
  folder: string;
  path: string;
  relative_path: string;
  title: string;
  size_bytes: number;
  discovered_at: string;
};

/** Registered file that is not at its path while its folder is reachable. */
type MissingFile = {
  file_id: number;
  media_item_id: number;
  folder_id: number;
  folder: string;
  folder_status: FolderStatus;
  title: string;
  path: string;
  relative_path: string;
  size_bytes: number;
  last_seen_at: string;
  ignored: boolean;
};

type MaintenanceInfo = { pending: PendingFile[]; missing: MissingFile[] };

type TitleRemoveReport = { kind: string; title: string; removed_items: number };

/** One level of the Android folder browser returned by `media_browse_folder`. */
type BrowseFolder = {
  uri: string;
  docId: string;
  rootId: string;
  isRoot: boolean;
  name?: string;
  folders: { docId: string; name: string }[];
  videos: { uri: string; name: string; docId: string; size: number; mtime: number }[];
};

type LibraryNotice = { folder_id: number; path: string; status: string; kind: string; message: string };

type FolderScanResult = {
  folder_id: number;
  path: string;
  status: FolderStatus;
  files_seen: number;
  added: number;
  updated: number;
  moved: number;
  discovered: number;
  missing: number;
  errors: string[];
  message: string | null;
  duration_ms: number;
};

type ReconcileReport = {
  folders: FolderScanResult[];
  scanned: number;
  skipped_offline: number;
  added: number;
  moved: number;
  discovered: number;
  missing: number;
  duration_ms: number;
};

type CheckResult = { status: FolderStatus; message: string };

type OnboardingStatus = { complete: boolean };

type BackupInfo = {
  path: string;
  bytes: number;
  schema_version: number;
  profiles: number;
  files: number;
  created_at: string;
};

type ArtworkStatus = { shows: number; saved: number; missing: number; bytes: number };

type ArtworkReport = {
  shows: number;
  downloaded: number;
  cached: number;
  failed: number;
  bytes: number;
};

type OfflineReport = {
  items: number;
  matched: number;
  failed: number;
  message: string | null;
  artwork: ArtworkReport;
};

type Profile = {
  id: number;
  name: string;
  is_kids: boolean;
  active: boolean;
  accent: string | null;
  avatar: string | null;
};

type Page = "home" | "library" | "movies" | "series" | "history" | "list" | "recap" | "settings";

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

type RecapCount = { label: string; seconds: number; count: number };
type RecapTitle = { title: string; seconds: number; sessions: number };
type RecapLine = { label: string; value: string };

type Recap = {
  total_seconds: number;
  total_sessions: number;
  titles: number;
  months: RecapBucket[];
  years: RecapBucket[];
  movies_seconds: number;
  episodes_seconds: number;
  movies_sessions: number;
  episodes_sessions: number;
  average_seconds: number;
  active_month: string | null;
  active_weekday: string | null;
  weekdays: RecapBucket[];
  hours: RecapBucket[];
  longest_streak_days: number;
  top_genres: RecapCount[];
  top_cast: RecapCount[];
  top_directors: RecapCount[];
  top_titles: RecapTitle[];
  personality: RecapLine[];
};

type CastMember = {
  name: string;
  character: string | null;
  photo: string | null;
};

type TitleDetails = {
  genres: string[];
  keywords: string[];
  cast: string[];
  cast_details?: CastMember[];
  tagline?: string | null;
  original_title?: string | null;
  directors: string[];
  writers: string[];
  studios: string[];
  language: string | null;
  country: string | null;
  content_rating: string | null;
  status: string | null;
  network: string | null;
  runtime: number | null;
  rating: number | null;
  seasons: number | null;
  episodes: number | null;
  anime_format: string | null;
  first_air_date: string | null;
};

type DiscoverItem = {
  key: string;
  target: string;
  path: string;
  start_ms: number;
  title: string;
  year: number | null;
  poster: string | null;
  backdrop: string | null;
  overview: string | null;
  kind: string;
  meta: string;
  reason: string;
  strength: string;
  progress: number;
};

type DiscoverRow = { id: string; title: string; subtitle: string; items: DiscoverItem[] };
type Discovery = { rows: DiscoverRow[]; total_titles: number; enriched_titles: number };
type Bookmark = { id: number; position_ms: number; note: string; created_at: string };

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
  series_key: string;
  series_title: string;
  tags: string[];
  added_at: string;
  meta_title: string | null;
  meta_year: number | null;
  meta_overview: string | null;
  meta_poster: string | null;
  meta_backdrop: string | null;
  meta_provider: string | null;
  position_ms: number;
  duration_ms: number;
  watched: boolean;
  watched_at: string | null;
  rating: number | null;
  in_list: boolean;
  standalone: boolean;
  has_override: boolean;
  quality: string[];
  width: number;
  height: number;
  details: TitleDetails | null;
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

// View state that outlives a screen: the Library keeps its search, sort and
// filters when you open a series and come back.
const viewCache = new Map<string, unknown>();
function useCachedState<T>(key: string, initial: T): [T, (value: T | ((cur: T) => T)) => void] {
  const [value, setValue] = useState<T>(() =>
    viewCache.has(key) ? (viewCache.get(key) as T) : initial
  );
  const set = useCallback(
    (next: T | ((cur: T) => T)) => {
      setValue((cur) => {
        const resolved =
          typeof next === "function" ? (next as (c: T) => T)(cur) : next;
        viewCache.set(key, resolved);
        return resolved;
      });
    },
    [key]
  );
  return [value, set];
}

function folderStatusLabel(status: FolderStatus): string {
  if (status === "drive_disconnected") return "Drive Disconnected";
  if (status === "folder_missing") return "Folder Missing";
  return "Available";
}

function isAndroidFolder(path: string): boolean {
  return path.startsWith("content://");
}

/** Human label for an Android folder URI: "Shared storage · Movies". */
function folderLabel(path: string): string {
  if (!path.startsWith("content://")) return path;
  try {
    const raw = decodeURIComponent(path);
    const at = raw.indexOf("/tree/");
    if (at >= 0) {
      const id = raw.slice(at + 6).split("/document/")[0];
      const colon = id.indexOf(":");
      const volume = colon >= 0 ? id.slice(0, colon) : "";
      const rest = (colon >= 0 ? id.slice(colon + 1) : id).replace(/^\/+|\/+$/g, "");
      const leaf = rest.split("/").filter(Boolean).pop() || rest || id;
      const where = volume.toLowerCase() === "primary" ? "Shared storage" : volume || "Storage";
      return `${where} · ${leaf}`;
    }
  } catch {
    // Not a well-formed URI: show it as it is.
  }
  return path;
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
  onDetails,
  onRemove,
  onMenu,
}: {
  entry: LibEntry;
  onPlay: (path: string, startSeconds: number) => void;
  onInfo: (path: string) => void;
  onDetails?: (entry: LibEntry) => void;
  onRemove?: (entry: LibEntry) => void;
  onMenu?: (entry: LibEntry, x: number, y: number) => void;
}) {
  const resume = resumeAt(entry);
  const poster = useArtwork(entry.meta_poster);
  const percent = entry.duration_ms > 0
    ? Math.min(100, (entry.position_ms / entry.duration_ms) * 100)
    : 0;
  return (
    <div
      className="mf-card mf-card-poster"
      title={entry.path}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        onMenu(entry, e.clientX, e.clientY);
      }}
    >
      <button
        onClick={() => (onDetails ? onDetails(entry) : onPlay(entry.path, resume))}
        title={onDetails ? "Open details" : "Play"}
        className="block h-full w-full text-left"
      >
        <div className="mf-card-image">
          {poster ? (
            <img src={poster} alt="" loading="lazy" referrerPolicy="no-referrer" />
          ) : (
            <div className="mf-card-fallback">{(entry.meta_title ?? entry.title).slice(0, 1).toUpperCase()}</div>
          )}
        </div>
        <div className="mf-card-shade" />
        <span className="mf-card-badges">
          {entry.quality.slice(0, 2).map((q) => <em key={q}>{q}</em>)}
        </span>
        <span className="mf-card-play"><Icon name="play" size={18} /></span>
        <div className="mf-card-caption">
          <span>{entry.meta_title ?? entry.title ?? entry.relative_path}</span>
          <small>{entry.meta_year ?? meta(entry)} · {bytes(entry.size_bytes)}</small>
        </div>
        {percent > 0 && !entry.watched && (
          <span className="mf-card-progress"><i style={{ width: `${percent}%` }} /></span>
        )}
      </button>
      <div className="absolute right-2 top-2 z-10 flex gap-1">
        {onDetails && (
          <>
            <button
              onClick={() => onPlay(entry.path, resume)}
              title="Play now"
              className="rounded-md border border-white/25 bg-black/50 px-2 py-1 text-[10px] text-white/80 transition hover:bg-black/80"
            >
              <Icon name="play" size={10} /> Play
            </button>
            <button
              onClick={() => onDetails(entry)}
              title="Details"
              className="rounded-md border border-white/25 bg-black/50 px-2 py-1 text-[10px] text-white/80 transition hover:bg-black/80"
            >
              Details
            </button>
          </>
        )}
        <button
          onClick={() => onInfo(entry.path)}
          title="Info"
          className="rounded-md border border-white/25 bg-black/50 px-2 py-1 text-[10px] text-white/80 transition hover:bg-black/80"
        >
          Info
        </button>
        {onRemove && (
          <button
            onClick={(e) => {
              e.stopPropagation();
              onRemove(entry);
            }}
            title="Remove from library"
            className="rounded-md border border-red-400/60 bg-black/60 px-2 py-1 text-[10px] text-red-400 transition hover:bg-black/80"
          >
            <Icon name="trash" size={10} /> Remove
          </button>
        )}
      </div>
    </div>
  );
}

function EntrySection({
  title,
  entries,
  onPlay,
  onInfo,
  onRemove,
  onMenu,
}: {
  title: string;
  entries: LibEntry[];
  onPlay: (path: string, startSeconds: number) => void;
  onInfo: (path: string) => void;
  onRemove?: (entry: LibEntry) => void;
  onMenu?: (entry: LibEntry, x: number, y: number) => void;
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
            onRemove={onRemove}
            onMenu={onMenu}
          />
        ))}
      </div>
    </section>
  );
}

type SeriesGroup = {
  key: string;
  title: string;
  folderTitle: string;
  entries: LibEntry[];
  poster: string | null;
  backdrop: string | null;
  overview: string | null;
  year: number | null;
  seasons: number[];
  watchedCount: number;
  next: LibEntry;
  addedAt: string;
};

function episodeKey(e: LibEntry): [number, number] {
  return [e.season ?? 0, e.episode ?? e.absolute ?? 0];
}

/// Groups every episode of the same show into one series card. The backend
/// gives each file a `series_key` derived from its folder, so a show folder
/// stays one series even when episode file names disagree.
function buildSeries(entries: LibEntry[]): SeriesGroup[] {
  const groups = new Map<string, LibEntry[]>();
  for (const e of entries) {
    if (e.kind !== "episode") continue;
    const key = e.series_key || e.title.trim().toLowerCase();
    if (!key) continue;
    const list = groups.get(key);
    if (list) list.push(e);
    else groups.set(key, [e]);
  }
  const out: SeriesGroup[] = [];
  for (const [key, list] of groups) {
    const sorted = list.slice().sort((a, b) => {
      const [as, ae] = episodeKey(a);
      const [bs, be] = episodeKey(b);
      return as !== bs ? as - bs : ae - be;
    });
    const meta = sorted.find((e) => e.meta_title) ?? sorted[0];
    const folderTitle = sorted.find((e) => e.series_title)?.series_title ?? meta.title;
    const next =
      sorted.find((e) => resumeAt(e) > 0) ??
      sorted.find((e) => !e.watched) ??
      sorted[0];
    out.push({
      key,
      title: meta.meta_title ?? folderTitle,
      folderTitle,
      entries: sorted,
      poster: sorted.find((e) => e.meta_poster)?.meta_poster ?? null,
      backdrop: sorted.find((e) => e.meta_backdrop)?.meta_backdrop ?? null,
      overview: sorted.find((e) => e.meta_overview)?.meta_overview ?? null,
      year: sorted.find((e) => (e.meta_year ?? e.year) != null)?.meta_year ??
        sorted[0].year ?? null,
      seasons: [...new Set(sorted.map((e) => e.season ?? 0))].sort((a, b) => a - b),
      watchedCount: sorted.filter((e) => e.watched).length,
      next,
      addedAt: sorted.reduce((m, e) => (e.added_at > m ? e.added_at : m), sorted[0].added_at),
    });
  }
  return out;
}

function episodeLabel(e: LibEntry): string {
  if (e.season != null && e.episode != null) return `S${pad(e.season)}E${pad(e.episode)}`;
  if (e.absolute != null) return `Episode ${e.absolute}`;
  return e.relative_path;
}

function seriesProgress(group: SeriesGroup): number {
  const withProgress = group.entries
    .map((e) => (e.duration_ms > 0 ? e.position_ms / e.duration_ms : 0))
    .sort((a, b) => b - a)[0];
  return Math.min(100, Math.round((withProgress ?? 0) * 100));
}

function SeriesCard({
  group,
  onOpen,
  onInfo,
  onRemove,
  onMenu,
}: {
  group: SeriesGroup;
  onOpen: (group: SeriesGroup) => void;
  onInfo: (path: string) => void;
  onRemove?: (group: SeriesGroup) => void;
  onMenu?: (group: SeriesGroup, x: number, y: number) => void;
}) {
  const percent = seriesProgress(group);
  const poster = useArtwork(group.poster);
  return (
    <div
      className="mf-card mf-card-poster"
      title={`Folder: ${group.folderTitle}`}
      onContextMenu={(e) => {
        if (!onMenu) return;
        e.preventDefault();
        onMenu(group, e.clientX, e.clientY);
      }}
    >
      <button onClick={() => onOpen(group)} className="block h-full w-full text-left">
        <div className="mf-card-image" style={{ aspectRatio: "2 / 3" }}>
          {poster ? (
            <img src={poster} alt="" loading="lazy" referrerPolicy="no-referrer" />
          ) : (
            <div className="mf-card-fallback">{group.title.slice(0, 1).toUpperCase()}</div>
          )}
        </div>
        <div className="mf-card-shade" />
        <span className="mf-card-badges">
          <em><Icon name="folder" size={10} /> {group.entries.length} ep</em>
          {group.entries[0].quality.slice(0, 1).map((q) => <em key={q}>{q}</em>)}
        </span>
        <span className="mf-card-play"><Icon name="play" size={18} /></span>
        <div className="mf-card-caption">
          <span>{group.title}</span>
          <small>
            {group.seasons.length > 1 ? `${group.seasons.length} seasons` : "Series"} · {group.watchedCount}/{group.entries.length} watched
          </small>
        </div>
        {percent > 0 && percent < 100 && (
          <span className="mf-card-progress"><i style={{ width: `${percent}%` }} /></span>
        )}
      </button>
      <button
        onClick={() => onInfo(group.next.path)}
        title="Series info"
        className="absolute right-2 top-2 z-10 rounded-md border border-white/25 bg-black/50 px-2 py-1 text-[10px] text-white/80 transition hover:bg-black/80"
      >
        Info
      </button>
      {onRemove && (
        <button
          onClick={(e) => {
            e.stopPropagation();
            onRemove(group);
          }}
          title="Remove series from library"
          className="absolute right-2 top-10 z-10 rounded-md border border-red-400/60 bg-black/60 px-2 py-1 text-[10px] text-red-400 transition hover:bg-black/80"
        >
          <Icon name="trash" size={10} /> Remove
        </button>
      )}
    </div>
  );
}

/// Searchable text for one entry, including enriched metadata so a search for
/// an actor, director, studio, genre or theme finds the title offline.
function entryText(e: LibEntry): string {
  const d = e.details;
  return [
    e.meta_title,
    e.title,
    e.series_title,
    e.relative_path,
    ...(e.tags ?? []),
    ...(d?.genres ?? []),
    ...(d?.cast ?? []),
    ...(d?.directors ?? []),
    ...(d?.writers ?? []),
    ...(d?.studios ?? []),
    ...(d?.keywords ?? []),
  ]
    .filter(Boolean)
    .join(" ");
}

/// A row of round cast photos with role names, when details have them.
function CastRow({ details }: { details?: TitleDetails | null }) {
  const members = details?.cast_details ?? [];
  if (members.length === 0) return null;
  return (
    <section>
      <h2 className="text-base font-bold">
        Cast <span className="text-[var(--mf-text-4)]">{members.length}</span>
      </h2>
      <div className="mf-cast-row">
        {members.map((m) => (
          <div
            key={m.name}
            className="mf-cast-card"
            title={m.character ? `${m.name} as ${m.character}` : m.name}
          >
            <div className="mf-cast-photo">
              {m.photo ? (
                <img
                  src={artwork(m.photo) ?? undefined}
                  alt=""
                  loading="lazy"
                  referrerPolicy="no-referrer"
                />
              ) : (
                <span>{m.name.slice(0, 1).toUpperCase()}</span>
              )}
            </div>
            <div className="truncate text-[11px] font-semibold text-[var(--mf-text)]">{m.name}</div>
            {m.character && (
              <div className="truncate text-[10px] text-[var(--mf-text-3)]">{m.character}</div>
            )}
          </div>
        ))}
      </div>
    </section>
  );
}

/// Small label/value grid for title facts on a details page.
function FactGrid({ rows }: { rows: [string, string][] }) {
  const shown = rows.filter(([, value]) => value && value !== "—");
  if (shown.length === 0) return null;
  return (
    <div className="mf-fact-grid">
      {shown.map(([label, value]) => (
        <div key={label} className="mf-fact">
          <div className="mf-fact-label">{label}</div>
          <div className="mf-fact-value">{value}</div>
        </div>
      ))}
    </div>
  );
}

/// Genres, cast and crew lines on a title details page.
function TitleMeta({ details }: { details?: TitleDetails | null }) {
  const d = details;
  if (!d) return null;
  const rows: [string, string][] = [];
  if (d.cast.length) rows.push(["Cast", d.cast.slice(0, 6).join(", ")]);
  if (d.directors.length) rows.push(["Director", d.directors.join(", ")]);
  if (d.writers.length) rows.push(["Writers", d.writers.slice(0, 4).join(", ")]);
  if (d.studios.length) rows.push(["Studio", d.studios.slice(0, 4).join(", ")]);
  if (d.network) rows.push(["Network", d.network]);
  if (d.keywords.length) rows.push(["Themes", d.keywords.slice(0, 6).join(", ")]);
  if (d.status) rows.push(["Status", d.status]);
  if (d.content_rating) rows.push(["Rated", d.content_rating]);
  if (d.country) rows.push(["Country", d.country]);
  if (d.genres.length === 0 && rows.length === 0) return null;
  return (
    <div className="mf-series-facts mt-3 space-y-1.5">
      {d.genres.length > 0 && (
        <div className="flex flex-wrap gap-1.5">
          {d.genres.map((g) => (
            <span key={g} className="mf-chip !py-0.5 !text-[10px]">{g}</span>
          ))}
        </div>
      )}
      {rows.map(([label, value]) => (
        <div key={label} className="text-[11px] leading-relaxed text-[var(--mf-text-3)]">
          <span className="text-[var(--mf-text-4)]">{label}: </span>{value}
        </div>
      ))}
    </div>
  );
}

/// Card data for a discovery row item, with its explanation in the preview.
function discoverCard(
  it: DiscoverItem,
  open: (it: DiscoverItem) => void,
  onInfo?: (path: string) => void
): MediaCardData {
  const actions: PreviewAction[] = [
    {
      label: it.kind === "series" ? "Open series" : it.start_ms > 0 ? "Resume" : "Play",
      icon: "play",
      primary: true,
      onClick: () => open(it),
    },
  ];
  if (onInfo) {
    actions.push({ label: "Info", icon: "info", onClick: () => onInfo(it.path) });
  }
  return {
    key: it.key,
    title: it.title,
    image: it.poster,
    meta: it.reason || it.meta,
    badges: it.strength && it.strength !== "None" ? [it.strength] : [],
    progress: it.progress,
    onClick: () => open(it),
    preview: {
      title: it.title,
      image: it.backdrop ?? it.poster,
      meta: it.meta,
      overview: it.overview,
      badges: it.strength && it.strength !== "None" ? [it.strength] : [],
      progress: it.progress,
      note: it.reason,
      actions,
    },
  };
}

function SeriesPage({
  title,
  focusEpisodeId,
  onBack,
  onPlay,
  onInfo,
  onOpenSeries,
  onOpenMovie,
  onRemoved,
}: {
  title: string;
  focusEpisodeId: number | null;
  onBack: () => void;
  onPlay: (path: string, start: number) => void;
  onInfo: (path: string) => void;
  onOpenSeries: (key: string, focus: number | null) => void;
  onOpenMovie: (path: string) => void;
  onRemoved: () => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [season, setSeason] = useState<number | "all">("all");
  const [filter, setFilter] = useState("");
  const [inList, setInList] = useState(false);
  const [similar, setSimilar] = useState<DiscoverItem[]>([]);
  const [error, setError] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);

  useEffect(() => {
    if (!view) return;
    const group = buildSeries(view.entries).find((g) => g.key === title.toLowerCase());
    if (!group) {
      setSimilar([]);
      return;
    }
    let cancelled = false;
    invoke<DiscoverItem[]>("similar_titles", { key: `s:${group.key}`, limit: 10 })
      .then((list) => { if (!cancelled) setSimilar(list); })
      .catch(() => { if (!cancelled) setSimilar([]); });
    return () => { cancelled = true; };
  }, [view, title]);

  useEffect(() => {
    setError(null);
    invoke<LibraryOverview>("library_overview")
      .then((v) => {
        setView(v);
        if (focusEpisodeId != null) {
          const hit = v.entries.find((e) => e.id === focusEpisodeId);
          if (hit) setSeason(hit.season ?? 0);
        }
      })
      .catch((e) => setError(String(e)));
  }, [title, focusEpisodeId]);

  async function toggleList() {
    if (!view) return;
    const episode = buildSeries(view.entries).find((g) => g.key === title.toLowerCase())?.next;
    if (!episode) return;
    try {
      const added = await invoke<boolean>("my_list_toggle", { path: episode.path });
      setInList(added);
    } catch {
      /* keep the current state */
    }
  }

  /// Removes the whole series from the library database. Files stay on disk.
  async function removeSeries() {
    if (!view) return;
    const first = buildSeries(view.entries).find((g) => g.key === title.toLowerCase())?.entries[0];
    if (!first) return;
    setRemoveBusy(true);
    setRemoveError(null);
    try {
      await invoke<TitleRemoveReport>("library_series_remove", { mediaItemId: first.id });
      onRemoved();
    } catch (e) {
      setRemoveError(String(e));
      setRemoveBusy(false);
    }
  }

  if (error) {
    return (
      <div className="mf-page space-y-3">
        <button onClick={onBack} className="mf-btn-icon"><Icon name="back" size={14} /> Back</button>
        <p className="text-sm text-red-400">{error}</p>
      </div>
    );
  }
  if (!view) return <p className="mf-page text-sm text-[var(--mf-text-3)]">Loading series…</p>;
  const group = buildSeries(view.entries).find((g) => g.key === title.toLowerCase());
  if (!group) {
    return (
      <div className="mf-page space-y-3">
        <button onClick={onBack} className="mf-btn-icon"><Icon name="back" size={14} /> Back</button>
        <EmptyState title="This series is no longer in the library." note="Rescan its folder in Settings." />
      </div>
    );
  }

  const needle = filter.trim().toLowerCase();
  const episodes = group.entries.filter((e) => {
    if (season !== "all" && (e.season ?? 0) !== season) return false;
    if (!needle) return true;
    return `${episodeLabel(e)} ${e.title} ${e.meta_title ?? ""} ${e.relative_path}`
      .toLowerCase()
      .includes(needle);
  });
  const next = group.next;
  const percent = seriesProgress(group);
  const details = group.entries.find((e) => e.details)?.details ?? null;
  const rating = details?.rating ?? null;
  const runtime = details?.runtime ?? null;
  const openSimilar = (it: DiscoverItem) => {
    if (it.kind === "series") onOpenSeries(it.target, null);
    else onOpenMovie(it.path);
  };

  return (
    <div className="mf-page space-y-6">
      <button onClick={onBack} className="mf-btn-icon">
        <Icon name="back" size={14} /> Back to library
      </button>

      <section className="mf-series-hero">
        {(group.backdrop ?? group.poster) && (
          <img
            src={artwork(group.backdrop ?? group.poster) ?? undefined}
            alt=""
            className="mf-series-backdrop"
            referrerPolicy="no-referrer"
          />
        )}
        <div className="mf-series-poster">
          {group.poster ? (
            <img src={artwork(group.poster) ?? undefined} alt="" referrerPolicy="no-referrer" />
          ) : (
            <div>{group.title.slice(0, 1).toUpperCase()}</div>
          )}
        </div>
        <div className="flex min-w-0 flex-col justify-center">
          <div className="mf-eyebrow"><Icon name="spark" size={13} /> Series</div>
          <h1 className="mf-series-title mt-2">{group.title}</h1>
          {details?.tagline && (
            <p className="mt-1.5 text-xs italic text-[var(--mf-text-3)]">{details.tagline}</p>
          )}
          <div className="mf-hero-meta">
            {[
              String(group.year ?? ""),
              rating ? `★ ${rating.toFixed(1)}` : "",
              runtime ? `${runtime} min` : "",
              `${group.seasons.length} ${group.seasons.length === 1 ? "season" : "seasons"}`,
              `${group.entries.length} episodes`,
              `${group.watchedCount} watched`,
              ...group.entries[0].quality.slice(0, 2),
            ].filter(Boolean).map((m) => <span key={m}>{m}</span>)}
          </div>
          {group.overview && (
            <p className="mf-series-overview mf-clamp-3 mt-3 max-w-2xl text-[13px] leading-relaxed">
              {group.overview}
            </p>
          )}
          <TitleMeta details={details} />
          {percent > 0 && percent < 100 && (
            <div className="mt-4 max-w-md">
              <div className="mb-1 text-[10px] text-[var(--mf-text-3)]">Continue watching · {percent}%</div>
              <div className="h-1.5 overflow-hidden rounded-full bg-white/10">
                <div className="h-full rounded-full bg-[var(--mf-accent)]" style={{ width: `${percent}%` }} />
              </div>
            </div>
          )}
          <div className="mt-5 flex flex-wrap gap-2">
            <button className="mf-btn-primary" onClick={() => onPlay(next.path, resumeAt(next))}>
              <Icon name="play" size={17} /> {resumeAt(next) > 0 ? "Resume" : "Play"} {episodeLabel(next)}
            </button>
            <button className="mf-btn-icon" onClick={() => void toggleList()}>
              <Icon name={inList ? "check" : "plus"} size={15} /> {inList ? "In my list" : "My list"}
            </button>
            <button className="mf-btn-icon" onClick={() => onInfo(next.path)}>
              <Icon name="info" size={15} /> Info
            </button>
            <button
              className="mf-btn-icon"
              title="Remove this series and all its episodes from the library. Files on disk are kept."
              onClick={() => setConfirmRemove(true)}
            >
              <Icon name="close" size={15} /> Remove series
            </button>
          </div>
          {confirmRemove && (
            <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-red-400/35 bg-red-400/10 px-3 py-2 text-[11px] text-red-200">
              <span className="min-w-0 flex-1">
                Remove “{group.title}” and all {group.entries.length} episodes from the library? Files on disk are not deleted. A later scan of the folder adds them again.
              </span>
              <button
                className="mf-btn-icon !border-red-400/50 !text-red-200"
                disabled={removeBusy}
                onClick={() => void removeSeries()}
              >
                {removeBusy ? "Removing…" : "Confirm remove series"}
              </button>
              <button className="mf-btn-icon" disabled={removeBusy} onClick={() => setConfirmRemove(false)}>
                Cancel
              </button>
            </div>
          )}
          {removeError && <p className="mt-2 text-[11px] text-red-300" role="alert">{removeError}</p>}
        </div>
      </section>

      {details && (
        <FactGrid
          rows={[
            ["First aired", details.first_air_date ?? ""],
            ["Status", details.status ?? ""],
            ["Network", details.network ?? ""],
            ["Language", details.language ?? ""],
            ["Country", details.country ?? ""],
            ["Rated", details.content_rating ?? ""],
            ["Seasons", details.seasons ? String(details.seasons) : ""],
            ["Episodes", details.episodes ? String(details.episodes) : ""],
            ["Studio", details.studios.slice(0, 3).join(", ")],
            ["Anime format", details.anime_format ?? ""],
          ]}
        />
      )}

      <CastRow details={details} />

      <section>
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 className="text-base font-bold">Episodes <span className="text-[var(--mf-text-4)]">{episodes.length}</span></h2>
          <input
            className="mf-input w-64"
            value={filter}
            onChange={(e) => setFilter(e.target.value)}
            placeholder="Find an episode…"
            title="Search episodes in this series"
          />
        </div>
        {group.seasons.length > 1 && (
          <div className="mt-3 flex flex-wrap gap-2">
            {(["all", ...group.seasons] as (number | "all")[]).map((s) => (
              <button
                key={String(s)}
                onClick={() => setSeason(s)}
                className={`mf-chip ${season === s ? "on" : ""}`}
              >
                {s === "all" ? "All seasons" : s === 0 ? "Specials" : `Season ${s}`}
              </button>
            ))}
          </div>
        )}
        <ul className="mt-4 space-y-2">
          {episodes.map((e) => {
            const resume = resumeAt(e);
            const pct = e.duration_ms > 0 ? Math.min(100, (e.position_ms / e.duration_ms) * 100) : 0;
            return (
              <li key={e.id} className={`mf-episode ${e.id === focusEpisodeId ? "focus" : ""}`}>
                <div className="mf-episode-thumb">
                  {group.poster ? <img src={artwork(group.poster) ?? undefined} alt="" referrerPolicy="no-referrer" /> : null}
                </div>
                <span className="w-16 shrink-0 font-mono text-[11px] text-[var(--mf-accent)]">{episodeLabel(e)}</span>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-xs font-semibold text-[var(--mf-text)]">
                    {e.meta_title ?? e.title}
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-2 text-[10px] text-[var(--mf-text-4)]">
                    {e.duration_ms > 0 && <span>{clock(e.duration_ms / 1000)}</span>}
                    {e.quality.slice(0, 3).map((q) => <span key={q}>{q}</span>)}
                    {e.watched && <span className="text-emerald-400">✓ Watched</span>}
                  </div>
                  {pct > 0 && !e.watched && (
                    <div className="mt-1.5 h-0.5 w-full max-w-xs overflow-hidden rounded bg-white/10">
                      <div className="h-full bg-[var(--mf-accent)]" style={{ width: `${pct}%` }} />
                    </div>
                  )}
                </div>
                <button className="mf-btn-primary px-3 py-1.5 text-[11px]" onClick={() => onPlay(e.path, resume)}>
                  <Icon name="play" size={13} /> {resume > 0 ? "Resume" : "Play"}
                </button>
                <button className="mf-btn-icon px-2 py-1.5" title="Info" onClick={() => onInfo(e.path)}>
                  <Icon name="info" size={14} />
                </button>
              </li>
            );
          })}
        </ul>
        {episodes.length === 0 && (
          <p className="mt-4 text-xs text-[var(--mf-text-3)]">No episodes match “{filter}” in this season.</p>
        )}
      </section>

      {similar.length > 0 && (
        <MediaRow
          title="More like this"
          subtitle="Recommended from your library by shared genres, cast, crew and more"
          items={similar.map((it) => discoverCard(it, openSimilar, onInfo))}
        />
      )}
    </div>
  );
}

/// Full details page for one movie: backdrop, facts, cast and crew, similar
/// titles and technical file information.
function MovieDetail({
  path,
  profileId,
  version,
  onBack,
  onPlay,
  onInfo,
  onOpenSeries,
  onOpenMovie,
  onRemoved,
}: {
  path: string;
  profileId: number | null;
  version: number;
  onBack: () => void;
  onPlay: (path: string, start: number) => void;
  onInfo: (path: string) => void;
  onOpenSeries: (key: string, focus: number | null) => void;
  onOpenMovie: (path: string) => void;
  onRemoved: () => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [similar, setSimilar] = useState<DiscoverItem[]>([]);
  const [inList, setInList] = useState(false);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [confirmRemove, setConfirmRemove] = useState(false);
  const [removeBusy, setRemoveBusy] = useState(false);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const entry = view?.entries.find((e) => e.path === path) ?? null;
  const entryId = entry?.id ?? null;

  useEffect(() => {
    setError(null);
    invoke<LibraryOverview>("library_overview")
      .then(setView)
      .catch((e) => setError(String(e)));
  }, [path, profileId, version]);

  useEffect(() => {
    setInList(Boolean(entry?.in_list));
  }, [entry?.in_list]);

  useEffect(() => {
    let cancelled = false;
    invoke<Bookmark[]>("bookmarks_list", { path })
      .then((list) => { if (!cancelled) setBookmarks(list); })
      .catch(() => { if (!cancelled) setBookmarks([]); });
    return () => { cancelled = true; };
  }, [path, version]);

  useEffect(() => {
    if (entryId == null) return;
    let cancelled = false;
    invoke<DiscoverItem[]>("similar_titles", { key: `m:${entryId}`, limit: 10 })
      .then((list) => { if (!cancelled) setSimilar(list); })
      .catch(() => { if (!cancelled) setSimilar([]); });
    return () => { cancelled = true; };
  }, [entryId]);

  async function toggleList() {
    try {
      const added = await invoke<boolean>("my_list_toggle", { path });
      setInList(added);
    } catch {
      /* keep the current state */
    }
  }

  async function removeBookmark(id: number) {
    try {
      await invoke("bookmark_remove", { id });
      setBookmarks((list) => list.filter((b) => b.id !== id));
    } catch {
      /* keep the current list */
    }
  }

  /// Removes this movie from the library database. The file stays on disk.
  async function removeMovie() {
    if (!entry) return;
    setRemoveBusy(true);
    setRemoveError(null);
    try {
      await invoke<TitleRemoveReport>("library_title_remove", { mediaItemId: entry.id });
      onRemoved();
    } catch (e) {
      setRemoveError(String(e));
      setRemoveBusy(false);
    }
  }

  if (error) {
    return (
      <div className="mf-page space-y-3">
        <button onClick={onBack} className="mf-btn-icon"><Icon name="back" size={14} /> Back</button>
        <p className="text-sm text-red-400">{error}</p>
      </div>
    );
  }
  if (!view) return <p className="mf-page text-sm text-[var(--mf-text-3)]">Loading details…</p>;
  if (!entry) {
    return (
      <div className="mf-page space-y-3">
        <button onClick={onBack} className="mf-btn-icon"><Icon name="back" size={14} /> Back</button>
        <EmptyState title="This title is no longer in the library." note="Rescan its folder in Settings." />
      </div>
    );
  }

  const title = entry.meta_title ?? entry.title;
  const year = entry.meta_year ?? entry.year;
  const resume = resumeAt(entry);
  const percent = entry.duration_ms > 0
    ? Math.min(100, Math.round((entry.position_ms / entry.duration_ms) * 100))
    : 0;
  const d = entry.details;
  const facts = [
    year ? String(year) : "",
    d?.runtime ? `${d.runtime} min` : "",
    d?.rating ? `★ ${d.rating.toFixed(1)}` : "",
    d?.content_rating ?? "",
    ...entry.quality.slice(0, 2),
  ].filter(Boolean);
  const open = (it: DiscoverItem) => {
    if (it.kind === "series") onOpenSeries(it.target, null);
    else onOpenMovie(it.path);
  };

  return (
    <div className="mf-page space-y-6">
      <button onClick={onBack} className="mf-btn-icon">
        <Icon name="back" size={14} /> Back
      </button>
      <section className="mf-series-hero">
        {(entry.meta_backdrop ?? entry.meta_poster) && (
          <img
            src={artwork(entry.meta_backdrop ?? entry.meta_poster) ?? undefined}
            alt=""
            className="mf-series-backdrop"
            referrerPolicy="no-referrer"
          />
        )}
        <div className="mf-series-poster">
          {entry.meta_poster ? (
            <img src={artwork(entry.meta_poster) ?? undefined} alt="" referrerPolicy="no-referrer" />
          ) : (
            <div>{title.slice(0, 1).toUpperCase()}</div>
          )}
        </div>
        <div className="flex min-w-0 flex-col justify-center">
          <div className="mf-eyebrow"><Icon name="spark" size={13} /> Movie</div>
          <h1 className="mf-series-title mt-2">{title}</h1>
          {d?.tagline && (
            <p className="mt-1.5 text-xs italic text-[var(--mf-text-3)]">{d.tagline}</p>
          )}
          <div className="mf-hero-meta">
            {facts.map((m) => <span key={m}>{m}</span>)}
          </div>
          {entry.meta_overview && (
            <p className="mf-series-overview mf-clamp-3 mt-3 max-w-2xl text-[13px] leading-relaxed">
              {entry.meta_overview}
            </p>
          )}
          {percent > 0 && !entry.watched && (
            <div className="mt-4 max-w-md">
              <div className="mb-1 text-[10px] text-[var(--mf-text-3)]">
                Continue watching · {percent}%
              </div>
              <div className="h-1.5 overflow-hidden rounded-full bg-white/10">
                <div className="h-full rounded-full bg-[var(--mf-accent)]" style={{ width: `${percent}%` }} />
              </div>
            </div>
          )}
          <TitleMeta details={d} />
          <div className="mt-5 flex flex-wrap gap-2">
            <button className="mf-btn-primary" onClick={() => onPlay(entry.path, resume)}>
              <Icon name="play" size={17} /> {resume > 0 ? `Resume ${clock(resume)}` : "Play movie"}
            </button>
            <button className="mf-btn-icon" onClick={() => void toggleList()}>
              <Icon name={inList ? "check" : "plus"} size={15} /> {inList ? "In my list" : "My list"}
            </button>
            <button className="mf-btn-icon" onClick={() => onInfo(entry.path)}>
              <Icon name="info" size={15} /> Info
            </button>
            <button
              className="mf-btn-icon"
              title="Remove this movie from the library. The file on disk is kept."
              onClick={() => setConfirmRemove(true)}
            >
              <Icon name="close" size={15} /> Remove movie
            </button>
            {entry.watched && <span className="mf-badge">Watched</span>}
          </div>
          {confirmRemove && (
            <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-red-400/35 bg-red-400/10 px-3 py-2 text-[11px] text-red-200">
              <span className="min-w-0 flex-1">
                Remove “{title}” from the library? The file on disk is not deleted. A later scan of the folder adds it again.
              </span>
              <button
                className="mf-btn-icon !border-red-400/50 !text-red-200"
                disabled={removeBusy}
                onClick={() => void removeMovie()}
              >
                {removeBusy ? "Removing…" : "Confirm remove movie"}
              </button>
              <button className="mf-btn-icon" disabled={removeBusy} onClick={() => setConfirmRemove(false)}>
                Cancel
              </button>
            </div>
          )}
          {removeError && <p className="mt-2 text-[11px] text-red-300" role="alert">{removeError}</p>}
          <div className="mt-4 space-y-1 font-mono text-[10px] text-[var(--mf-text-4)]">
            <div className="break-all">
              {entry.relative_path} · {bytes(entry.size_bytes)}
              {entry.width > 0 ? ` · ${entry.width}×${entry.height}` : ""}
            </div>
          </div>
        </div>
      </section>

      {d && (
        <FactGrid
          rows={[
            ["Released", d.first_air_date ?? ""],
            ["Status", d.status ?? ""],
            ["Language", d.language ?? ""],
            ["Country", d.country ?? ""],
            ["Rated", d.content_rating ?? ""],
            ["Runtime", d.runtime ? `${d.runtime} min` : ""],
            ["Rating", d.rating ? `★ ${d.rating.toFixed(1)}` : ""],
            ["Studio", d.studios.slice(0, 3).join(", ")],
            ["Director", d.directors.join(", ")],
            ["Writer", d.writers.slice(0, 3).join(", ")],
          ]}
        />
      )}

      <CastRow details={d} />

      {bookmarks.length > 0 && (
        <section>
          <h2 className="text-base font-bold">Your bookmarks</h2>
          <div className="mt-3 flex flex-wrap gap-2">
            {bookmarks.map((b) => (
              <span
                key={b.id}
                className="inline-flex items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-1.5 text-xs"
              >
                <button
                  className="font-mono text-[var(--mf-accent-2)]"
                  title={`Play from ${clock(b.position_ms / 1000)}`}
                  onClick={() => onPlay(entry.path, b.position_ms / 1000)}
                >
                  <Icon name="play" size={11} /> {clock(b.position_ms / 1000)}
                </button>
                <button
                  className="text-[var(--mf-text-4)] hover:text-red-400"
                  title="Remove bookmark"
                  onClick={() => void removeBookmark(b.id)}
                >
                  <Icon name="close" size={11} />
                </button>
              </span>
            ))}
          </div>
        </section>
      )}

      {similar.length > 0 && (
        <MediaRow
          title="More like this"
          subtitle="Recommended from your library by shared genres, cast, crew and more"
          items={similar.map((it) => discoverCard(it, open, onInfo))}
        />
      )}
    </div>
  );
}

type CardMenuState =
  | { kind: "entry"; x: number; y: number; entry: LibEntry }
  | { kind: "series"; x: number; y: number; group: SeriesGroup };

function Library({
  db,
  dbError,
  profileId,
  onPlay,
  playVersion,
  refreshKey,
  tab,
  onTab,
  onInfo,
  onGo,
  onOpenSeries,
  onLibraryChanged,
}: {
  db: DbStatus | null;
  dbError: string | null;
  profileId: number | null;
  onPlay: (path: string, startSeconds: number) => void;
  playVersion: number;
  refreshKey: number;
  tab: LibraryTab;
  onTab: (tab: LibraryTab) => void;
  onInfo: (path: string) => void;
  onGo: (page: Page) => void;
  onOpenSeries: (title: string, focusEpisodeId: number | null) => void;
  /** Tells the shell the library changed, so Home and lists refresh too. */
  onLibraryChanged: () => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [maint, setMaint] = useState<MaintenanceInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [report, setReport] = useState<ScanReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<{ kind: "ok" | "warn"; text: string } | null>(null);
  const [pathInput, setPathInput] = useState("");
  // Filters survive opening a series or movie and coming back.
  const [query, setQuery] = useCachedState("lib.query", "");
  const [sort, setSort] = useCachedState<SortKey>("lib.sort", "title");
  const [watchFilter, setWatchFilter] = useCachedState<"all" | "watched" | "unwatched">(
    "lib.watch",
    "all"
  );
  const [resFilter, setResFilter] = useCachedState("lib.res", "all");
  const [yearFilter, setYearFilter] = useCachedState("lib.year", "all");
  const [pendingRemove, setPendingRemove] = useState<string | null>(null);
  const [pendingRemoveItem, setPendingRemoveItem] = useState<number | null>(null);
  const [selectedMissing, setSelectedMissing] = useState<Set<number>>(new Set());
  const [confirmMissing, setConfirmMissing] = useState<number[] | null>(null);
  const [cardMenu, setCardMenu] = useState<CardMenuState | null>(null);
  const [busyFolder, setBusyFolder] = useState<number | null>(null);
  const [cleanup, setCleanup] = useState<CleanupReport | null>(null);
  const azListRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!cardMenu) return;
    const closeOnKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setCardMenu(null);
    };
    const close = () => setCardMenu(null);
    window.addEventListener("keydown", closeOnKey);
    window.addEventListener("resize", close);
    window.addEventListener("blur", close);
    return () => {
      window.removeEventListener("keydown", closeOnKey);
      window.removeEventListener("resize", close);
      window.removeEventListener("blur", close);
    };
  }, [cardMenu]);

  const reload = useCallback(async () => {
    try {
      const [nextView, nextMaint] = await Promise.all([
        invoke<LibraryOverview>("library_overview"),
        invoke<MaintenanceInfo>("library_maintenance"),
      ]);
      setView(nextView);
      setMaint(nextMaint);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void reload();
  }, [reload, profileId, playVersion, refreshKey]);

  const scan = useCallback(
    async (path: string) => {
      if (!path.trim()) {
        setError("Type a folder path first.");
        return;
      }
      setBusy(true);
      setError(null);
      setReport(null);
      setNotice(null);
      try {
        const result = await invoke<ScanReport>("library_scan", { path });
        setReport(result);
        if (result.warning) setNotice({ kind: "warn", text: result.warning });
        await reload();
        onLibraryChanged();
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(false);
      }
    },
    [reload, onLibraryChanged]
  );

  async function addFolder() {
    try {
      if (onAndroid()) {
        // Phone: the system folder picker returns a folder URI.
        const uri = await invoke<string | null>("media_pick_folder");
        if (!uri) return;
        setPathInput(uri);
        await scan(uri);
        return;
      }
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
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function runCleanup() {
    try {
      const result = await invoke<CleanupReport>("library_cleanup_missing");
      setCleanup(result);
      await reload();
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    }
  }

  async function rescanAll() {
    if (!view) return;
    setError(null);
    for (const folder of view.folders) {
      // Offline folders are skipped: rescanning one must never look like a
      // reason to drop its files.
      if (folder.status !== "available") continue;
      await scan(folder.path);
    }
  }

  // -------------------------------------------------------------------------
  // Folder health, change scans and new/missing content
  // -------------------------------------------------------------------------

  function showFolderResult(result: FolderScanResult, fallbackLabel: string) {
    if (result.status !== "available") {
      setNotice({ kind: "warn", text: result.message ?? `${folderStatusLabel(result.status)}: ${result.path}` });
      return;
    }
    if (result.message) {
      setNotice({ kind: "warn", text: result.message });
      return;
    }
    const bits = [`${result.files_seen} files checked`];
    if (result.moved > 0) bits.push(`${result.moved} moved`);
    if (result.discovered > 0) bits.push(`${result.discovered} new`);
    if (result.added > 0) bits.push(`${result.added} added`);
    bits.push(`${result.missing} missing`);
    setNotice({ kind: result.missing > 0 || result.errors.length > 0 ? "warn" : "ok", text: `${fallbackLabel}: ${bits.join(" · ")}` });
  }

  /** Manual check of every folder that changed on disk: new files are held for review. */
  async function scanForChanges() {
    setScanning(true);
    setError(null);
    setNotice(null);
    try {
      const report = await invoke<ReconcileReport>("library_reconcile", { folderId: null });
      const bits = [`${report.scanned} folder${report.scanned === 1 ? "" : "s"} checked`];
      if (report.added > 0) bits.push(`${report.added} added`);
      if (report.discovered > 0) bits.push(`${report.discovered} new for review`);
      if (report.moved > 0) bits.push(`${report.moved} moved`);
      if (report.missing > 0) bits.push(`${report.missing} missing`);
      if (report.skipped_offline > 0) bits.push(`${report.skipped_offline} offline, left untouched`);
      const problems = report.folders.filter((f) => f.errors.length > 0 || (f.message && f.status === "available"));
      setNotice({
        kind: report.skipped_offline > 0 || report.missing > 0 || problems.length > 0 ? "warn" : "ok",
        text: `Scan for Changes: ${bits.join(" · ")}.`,
      });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    } finally {
      setScanning(false);
    }
  }

  async function checkFolder(folder: FolderInfo) {
    setBusyFolder(folder.id);
    setError(null);
    setNotice(null);
    try {
      // Reachable folders are checked incrementally (new files are held for
      // review); offline folders only report their state and files are untouched.
      const result = await invoke<FolderScanResult>("library_folder_check", { folderId: folder.id });
      showFolderResult(result, folder.path);
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    } finally {
      setBusyFolder(null);
    }
  }

  async function locateFolder(folder: FolderInfo) {
    try {
      const dir = await openDialog({ directory: true, multiple: false });
      if (typeof dir !== "string" || !dir) return;
      setBusyFolder(folder.id);
      setError(null);
      setNotice(null);
      const result = await invoke<FolderScanResult>("library_folder_relocate", { folderId: folder.id, path: dir });
      showFolderResult(result, result.path);
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    } finally {
      setBusyFolder(null);
    }
  }

  /** Android: picks the same folder again so the system renews read access. */
  async function repickFolder(folder: FolderInfo) {
    setBusyFolder(folder.id);
    setError(null);
    setNotice(null);
    try {
      const uri = await invoke<string | null>("media_pick_folder");
      if (!uri) return;
      const result = await invoke<FolderScanResult>("library_folder_relocate", { folderId: folder.id, path: uri });
      setPathInput(uri);
      showFolderResult(result, folderLabel(result.path));
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    } finally {
      setBusyFolder(null);
    }
  }

  async function checkMissing(item: MissingFile) {
    setError(null);
    try {
      if (item.folder_status !== "available") {
        const folderResult = await invoke<FolderScanResult>("library_folder_check", { folderId: item.folder_id });
        showFolderResult(folderResult, item.folder);
      } else {
        const result = await invoke<CheckResult>("library_item_check", { mediaItemId: item.media_item_id });
        setNotice({ kind: result.status === "available" ? "ok" : "warn", text: result.message });
      }
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function locateMissingItem(item: MissingFile) {
    try {
      const file = await openDialog({ directory: false, multiple: false });
      if (typeof file !== "string" || !file) return;
      const result = await invoke<CheckResult>("library_item_locate", { mediaItemId: item.media_item_id, path: file });
      setNotice({ kind: "ok", text: result.message });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function locateMissingFolder(item: MissingFile) {
    try {
      const dir = await openDialog({ directory: true, multiple: false });
      if (typeof dir !== "string" || !dir) return;
      const result = await invoke<FolderScanResult>("library_folder_relocate", { folderId: item.folder_id, path: dir });
      showFolderResult(result, result.path);
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function ignoreMissing(item: MissingFile) {
    setError(null);
    try {
      await invoke("library_item_ignore", { mediaItemId: item.media_item_id, ignored: true });
      setNotice({ kind: "ok", text: `Ignored the missing file for “${item.title}”. It stays in your library.` });
      await reload();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function removeMissingItem(item: MissingFile) {
    setError(null);
    try {
      await invoke("library_item_remove", { mediaItemId: item.media_item_id });
      setPendingRemoveItem(null);
      setNotice({ kind: "ok", text: `Removed “${item.title}” from the library. The file on disk was not touched.` });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function removeMissingItems(ids: number[]) {
    setError(null);
    if (ids.length === 0) return;
    try {
      let count = 0;
      for (const mediaItemId of ids) {
        await invoke("library_item_remove", { mediaItemId });
        count++;
      }
      setSelectedMissing((prev) => {
        const next = new Set(prev);
        for (const id of ids) next.delete(id);
        return next;
      });
      setConfirmMissing(null);
      setPendingRemoveItem(null);
      setNotice({ kind: "ok", text: `Removed ${count} missing item(s) from the library. Files on disk were not touched.` });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function removeSelectedMissing() {
    if (selectedMissing.size === 0) return;
    await removeMissingItems([...selectedMissing]);
    setSelectedMissing(new Set());
  }

  function openEntryMenu(entry: LibEntry, x: number, y: number) {
    setCardMenu({
      kind: "entry",
      entry,
      x: Math.max(8, Math.min(x, window.innerWidth - 236)),
      y: Math.max(8, Math.min(y, window.innerHeight - 112)),
    });
  }

  function openSeriesMenu(group: SeriesGroup, x: number, y: number) {
    setCardMenu({
      kind: "series",
      group,
      x: Math.max(8, Math.min(x, window.innerWidth - 236)),
      y: Math.max(8, Math.min(y, window.innerHeight - 112)),
    });
  }

  async function removeEntry(entry: LibEntry) {
    setError(null);
    try {
      await invoke("library_item_remove", { mediaItemId: entry.id });
      setNotice({ kind: "ok", text: `Removed “${entry.meta_title ?? entry.title}” from the library. The file on disk was not touched.` });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  async function removeSeriesFromCard(group: SeriesGroup) {
    setError(null);
    try {
      const first = group.entries[0];
      if (!first) return;
      await invoke<TitleRemoveReport>("library_series_remove", { mediaItemId: first.id });
      setNotice({ kind: "ok", text: `Removed “${group.title}” and ${group.entries.length} episode(s) from the library. Files on disk were not touched.` });
      await reload();
      onLibraryChanged();
    } catch (e) {
      setNotice({ kind: "warn", text: String(e) });
    }
  }

  const entries = view?.entries ?? [];
  const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matchesText = (text: string) => {
    if (tokens.length === 0) return true;
    const hay = text.toLowerCase();
    return tokens.every((t) => hay.includes(t));
  };
  const matches = (e: LibEntry) =>
    matchesText(
      `${e.title} ${e.meta_title ?? ""} ${e.relative_path} ${e.tags.join(" ")} ${e.year ?? ""} ` +
        (e.season != null ? `s${pad(e.season)}e${pad(e.episode ?? 0)} ` : "")
    );
  const resolutionOf = (e: LibEntry): string => {
    const tag = e.tags
      .map((t) => t.toLowerCase())
      .find((t) => ["2160p", "4k", "1080p", "720p", "480p"].includes(t));
    if (!tag) return "other";
    return tag === "4k" ? "2160p" : tag;
  };
  const isAnime = (e: LibEntry) => e.tags.some((t) => t.toLowerCase() === "anime");
  const seriesAll = buildSeries(entries);
  const tabCount = (t: LibraryTab) => {
    if (t === "movies") return entries.filter(matches).filter((e) => e.kind === "movie").length;
    if (t === "series") return seriesAll.filter((g) => matchesText(g.title) || g.entries.some(matches)).length;
    if (t === "anime")
      return seriesAll.filter(
        (g) => g.entries.some(isAnime) && (matchesText(g.title) || g.entries.some(matches))
      ).length;
    if (t === "review") return entries.filter(matches).filter((e) => !e.meta_title).length;
    return entries.filter(matches).length;
  };
  const years = [
    ...new Set(entries.map((e) => e.year).filter((y): y is number => y != null)),
  ].sort((a, b) => b - a);
  const passes = (e: LibEntry) =>
    (watchFilter === "all" ? true : watchFilter === "watched" ? e.watched : !e.watched) &&
    (resFilter === "all" || resolutionOf(e) === resFilter) &&
    (yearFilter === "all" || String(e.year ?? "") === yearFilter);
  const bySort = (a: LibEntry, b: LibEntry) => {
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
  };
  const visible = entries.filter(matches).filter(passes);
  const movies = visible.filter((e) => e.kind === "movie").slice().sort(bySort);
  const others = visible
    .filter((e) => e.kind !== "movie" && e.kind !== "episode")
    .slice()
    .sort(bySort);
  const showsSeries = tab === "all" || tab === "series" || tab === "anime" || tab === "review";
  const groups = showsSeries
    ? seriesAll
        .filter((g) => matchesText(g.title) || g.entries.some(matches))
        .map((g) => ({ ...g, entries: g.entries.filter(passes) }))
        .filter((g) => g.entries.length > 0)
        .filter((g) => tab !== "anime" || g.entries.some(isAnime))
        .filter((g) => tab !== "review" || g.entries.some((e) => !e.meta_title))
        .sort((a, b) => {
          if (sort === "added") return b.addedAt.localeCompare(a.addedAt);
          if (sort === "year") return (b.year ?? 0) - (a.year ?? 0);
          if (sort === "runtime")
            return b.entries.reduce((n, e) => n + e.duration_ms, 0) -
              a.entries.reduce((n, e) => n + e.duration_ms, 0);
          return a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
        })
    : [];
  const continueGroups = groups.filter((g) => g.entries.some((e) => resumeAt(e) > 0));
  const episodeHits = tokens.length > 0 ? visible.filter((e) => e.kind === "episode").slice(0, 12) : [];
  const nothingShown = groups.length === 0 && movies.length === 0 && others.length === 0;

  const letterOf = (title: string) => {
    const cleaned = title.replace(/^(the|a|an)\s+/i, "").trim().toUpperCase();
    return /^[A-Z]/.test(cleaned) ? cleaned[0] : "#";
  };
  const browseCards: { key: string; title: string; node: ReactNode }[] = [
    ...groups.map((g) => ({
      key: `s:${g.key}`,
      title: g.title,
      node: (
        <SeriesCard
          group={g}
          onOpen={(group) => onOpenSeries(group.key, null)}
          onInfo={onInfo}
          onRemove={removeSeriesFromCard}
          onMenu={onAndroid() ? undefined : openSeriesMenu}
        />
      ),
    })),
    ...movies.map((e) => ({
      key: `m:${e.id}`,
      title: e.meta_title ?? e.title,
      node: (
        <EntryCard
          entry={e}
          onPlay={onPlay}
          onInfo={onInfo}
          onRemove={removeEntry}
          onMenu={onAndroid() ? undefined : openEntryMenu}
        />
      ),
    })),
  ];
  const azMap = new Map<string, typeof browseCards>();
  for (const card of browseCards) {
    const letter = letterOf(card.title);
    const list = azMap.get(letter);
    if (list) list.push(card);
    else azMap.set(letter, [card]);
  }
  const azLetters = [...azMap.keys()].sort((a, b) => (a === "#" ? 1 : b === "#" ? -1 : a.localeCompare(b)));
  const azGroups = azLetters.map((letter) => ({
    letter,
    items: azMap.get(letter)!.sort((a, b) => a.title.localeCompare(b.title, undefined, { sensitivity: "base" })),
  }));
  const activeSelectedMissing = (maint?.missing ?? [])
    .filter((m) => selectedMissing.has(m.media_item_id))
    .map((m) => m.media_item_id);
  const allMissingSelected =
    !!maint && maint.missing.length > 0 && activeSelectedMissing.length === maint.missing.length;

  return (
    <div className="mf-page-inner space-y-5">
          <div className="flex flex-wrap items-center gap-2">
          <button
            onClick={addFolder}
            className="rounded-lg bg-[var(--mf-accent)] px-3 py-1.5 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)]"
          >
            Add folder…
          </button>
          <button
            onClick={() => void scanForChanges()}
            disabled={scanning || busy || !view || view.folders.length === 0}
            title="Check all folders for added, moved, renamed or missing files"
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {scanning ? "Checking folders…" : "Scan for Changes"}
          </button>
          <button
            onClick={rescanAll}
            disabled={busy || !view || view.folders.length === 0}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-1.5 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            Rescan all
          </button>
          {(maint?.missing.length ?? 0) > 0 && (
            <span className="rounded-full border border-amber-400/50 px-2.5 py-1 text-[11px] text-amber-300">
              {maint!.missing.length} missing
            </span>
          )}
        </div>

        {notice && (
          <p
            role="status"
            className={`break-words rounded-lg border px-3 py-2 text-xs ${
              notice.kind === "ok"
                ? "border-emerald-400/40 text-emerald-300"
                : "border-amber-400/50 text-amber-200"
            }`}
          >
            {notice.text}
          </p>
        )}

        {maint && maint.missing.length > 0 && !onAndroid() && (
          <section
            aria-label="Missing content"
            className="rounded-xl border border-amber-400/40 bg-[var(--mf-panel)] p-4"
          >
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-sm font-semibold text-[var(--mf-text)]">
                Missing content{" "}
                <span className="ml-1 text-[var(--mf-text-4)]">{maint.missing.length}</span>
              </h2>
              <span className="text-[11px] text-[var(--mf-text-3)]">
                Select titles to clean up the library. Nothing is deleted from disk.
              </span>
              <div className="mf-missing-actions ml-auto flex flex-wrap items-center gap-2">
                <label className="mf-missing-selectall inline-flex cursor-pointer items-center gap-1.5 rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)]">
                  <input
                    type="checkbox"
                    checked={allMissingSelected}
                    onChange={(e) => {
                      if (e.target.checked) {
                        setSelectedMissing(new Set(maint.missing.map((m) => m.media_item_id)));
                      } else {
                        setSelectedMissing(new Set());
                      }
                    }}
                    className="h-4 w-4 accent-red-400"
                  />
                  Select all
                </label>
                <button
                  type="button"
                  onClick={() => {
                    if (activeSelectedMissing.length > 0) setConfirmMissing(activeSelectedMissing);
                  }}
                  disabled={activeSelectedMissing.length === 0}
                  className="rounded-md border border-red-400/60 px-2.5 py-1 text-[11px] font-medium text-red-400 transition hover:bg-red-500/10 disabled:cursor-not-allowed disabled:opacity-40"
                >
                  Remove selected ({activeSelectedMissing.length})
                </button>
              </div>
            </div>

            {confirmMissing && confirmMissing.length > 0 && (
              <div
                role="alertdialog"
                aria-label="Confirm removing missing titles"
                className="mf-missing-confirm mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-red-400/50 bg-red-500/10 px-3 py-2 text-xs text-[var(--mf-text)]"
              >
                <span>
                  Remove {confirmMissing.length} selected {confirmMissing.length === 1 ? "title" : "titles"} from the library?
                  Files on disk are not touched, and a later scan can add them again.
                </span>
                <div className="ml-auto flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void removeMissingItems(confirmMissing)}
                    className="rounded-md border border-red-400/70 bg-red-500/20 px-2.5 py-1 text-[11px] font-medium text-red-200 transition hover:bg-red-500/30"
                  >
                    Confirm remove
                  </button>
                  <button
                    type="button"
                    onClick={() => setConfirmMissing(null)}
                    className="rounded-md border border-[var(--mf-line-2)] px-2.5 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}

            <div className="mf-missing-grid mt-3 grid gap-3 sm:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4">
              {maint.missing.map((item) => {
                const status = item.folder_status;
                const badge =
                  status === "available"
                    ? "border-red-400/50 text-red-400"
                    : status === "drive_disconnected"
                      ? "border-amber-400/60 text-amber-300"
                      : "border-orange-400/60 text-orange-300";
                const busyFolderRow = busyFolder === item.folder_id;
                const checked = selectedMissing.has(item.media_item_id);
                return (
                  <article
                    key={item.file_id}
                    data-missing-id={item.media_item_id}
                    className={
                      "mf-missing-card flex min-w-0 flex-col rounded-xl border bg-[var(--mf-panel-2)] p-3 transition " +
                      (checked ? "border-red-400/60" : "border-[var(--mf-line)]")
                    }
                  >
                    <div className="flex items-start gap-2">
                      <input
                        type="checkbox"
                        aria-label={`Select missing title ${item.title}`}
                        checked={checked}
                        onChange={(e) => {
                          setSelectedMissing((prev) => {
                            const next = new Set(prev);
                            if (e.target.checked) next.add(item.media_item_id);
                            else next.delete(item.media_item_id);
                            return next;
                          });
                        }}
                        className="mt-0.5 h-4 w-4 shrink-0 accent-red-400"
                      />
                      <div className="min-w-0 flex-1">
                        <span className="block truncate text-xs font-semibold text-[var(--mf-text)]" title={item.title}>
                          {item.title}
                        </span>
                        <span
                          className="mt-1 block truncate font-mono text-[10px] text-[var(--mf-text-3)]"
                          title={item.relative_path}
                        >
                          {item.relative_path}
                        </span>
                        <span
                          className="mt-0.5 block truncate font-mono text-[10px] text-[var(--mf-text-4)]"
                          title={item.folder}
                        >
                          {item.folder}
                        </span>
                      </div>
                      <span className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badge}`}>
                        {folderStatusLabel(status)}
                      </span>
                    </div>
                    <div className="mt-3 flex flex-wrap gap-1.5">
                      <button
                        type="button"
                        onClick={() => void checkMissing(item)}
                        disabled={busyFolderRow}
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                      >
                        Check Again
                      </button>
                      {status === "available" && (
                        <button
                          type="button"
                          onClick={() => void locateMissingItem(item)}
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                        >
                          Locate File…
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => void locateMissingFolder(item)}
                        disabled={busyFolderRow}
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                      >
                        Locate Folder…
                      </button>
                      {status === "available" && (
                        <button
                          type="button"
                          onClick={() => void ignoreMissing(item)}
                          title="Keep it in the library and hide this warning"
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                        >
                          Ignore
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => setConfirmMissing([item.media_item_id])}
                        title="Remove from the library only; the file on disk is untouched"
                        className="ml-auto rounded-md border border-red-400/50 px-2 py-1 text-[11px] text-red-400 transition hover:bg-red-500/10"
                      >
                        Remove from Library
                      </button>
                    </div>
                  </article>
                );
              })}
            </div>
          </section>
        )}

        {maint && maint.missing.length > 0 && onAndroid() && (
          <section
            aria-label="Missing content"
            className="rounded-xl border border-amber-400/40 bg-[var(--mf-panel)] p-4"
          >
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-sm font-semibold text-[var(--mf-text)]">
                Missing content{" "}
                <span className="ml-1 text-[var(--mf-text-4)]">{maint.missing.length}</span>
              </h2>
              <span className="text-[11px] text-[var(--mf-text-3)]">
                These titles stay in your library until you decide. Nothing was deleted from disk.
              </span>
              {selectedMissing.size > 0 && (
                <button
                  onClick={() => void removeSelectedMissing()}
                  className="rounded-md border border-red-400/60 px-2 py-1 text-[11px] text-red-400 transition hover:bg-[var(--mf-hover)]"
                >
                  Remove {selectedMissing.size} selected
                </button>
              )}
            </div>
            <ul className="mt-2 space-y-1">
              {maint.missing.map((item) => {
                const status = item.folder_status;
                const badge =
                  status === "available"
                    ? "border-red-400/50 text-red-400"
                    : status === "drive_disconnected"
                      ? "border-amber-400/60 text-amber-300"
                      : "border-orange-400/60 text-orange-300";
                const busyFolderRow = busyFolder === item.folder_id;
                return (
                  <li
                    key={item.file_id}
                    className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
                  >
                    <input
                      type="checkbox"
                      checked={selectedMissing.has(item.media_item_id)}
                      onChange={(e) => {
                        setSelectedMissing((prev) => {
                          const next = new Set(prev);
                          if (e.target.checked) next.add(item.media_item_id);
                          else next.delete(item.media_item_id);
                          return next;
                        });
                      }}
                      className="h-4 w-4 shrink-0 accent-red-400"
                    />
                    <span className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badge}`}>
                      {folderStatusLabel(status)}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-xs font-medium text-[var(--mf-text)]">{item.title}</span>
                      <span className="block truncate font-mono text-[10px] text-[var(--mf-text-4)]">
                        {item.relative_path} · {onAndroid() ? folderLabel(item.folder) : item.folder}
                      </span>
                    </span>
                    <button
                      onClick={() => void checkMissing(item)}
                      disabled={busyFolderRow}
                      className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                    >
                      Check Again
                    </button>
                    {!onAndroid() && status === "available" && (
                      <button
                        onClick={() => void locateMissingItem(item)}
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                      >
                        Locate File…
                      </button>
                    )}
                    {!onAndroid() && (
                      <button
                        onClick={() => void locateMissingFolder(item)}
                        disabled={busyFolderRow}
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                      >
                        Locate Folder…
                      </button>
                    )}
                    {status === "available" && (
                      <button
                        onClick={() => void ignoreMissing(item)}
                        title="Keep it in the library and hide this warning"
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                      >
                        Ignore
                      </button>
                    )}
                    {pendingRemoveItem === item.media_item_id ? (
                      <>
                        <button
                          onClick={() => void removeMissingItem(item)}
                          className="rounded-md border border-red-400/60 px-2 py-1 text-[11px] text-red-400"
                        >
                          Confirm remove
                        </button>
                        <button
                          onClick={() => setPendingRemoveItem(null)}
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)]"
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        onClick={() => setPendingRemoveItem(item.media_item_id)}
                        title="Remove from the library only; the file on disk is untouched"
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                      >
                        Remove from Library
                      </button>
                    )}
                  </li>
                );
              })}
            </ul>
          </section>
        )}

          <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
            {!onAndroid() && (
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
            )}
            {busy && onAndroid() && (
              <p className="text-xs text-[var(--mf-text-3)]">Scanning the folder…</p>
            )}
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
                  onClick={() => onTab(t)}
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
                {groups.length + movies.length + others.length} shown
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
                {view.folders.map((folder) => {
                  const status = folder.status;
                  const badge =
                    status === "available"
                      ? "border-emerald-400/50 text-emerald-400"
                      : status === "drive_disconnected"
                        ? "border-amber-400/60 text-amber-300"
                        : "border-orange-400/60 text-orange-300";
                  const folderBusy = busyFolder === folder.id;
                  return (
                    <li
                      key={folder.id}
                      className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2"
                    >
                      <span
                        title={folderStatusLabel(status)}
                        className={`h-2 w-2 shrink-0 rounded-full ${
                          status === "available" ? "bg-emerald-400" : "bg-amber-400"
                        }`}
                      />
                      <span
                        className="min-w-0 flex-1 truncate font-mono text-[11px] text-[var(--mf-text-3)]"
                        title={folder.path}
                      >
                        {onAndroid() ? folderLabel(folder.path) : folder.path}
                      </span>
                      <span className={`shrink-0 rounded-full border px-2 py-0.5 text-[10px] font-semibold ${badge}`}>
                        {folderStatusLabel(status)}
                      </span>
                      <span className="text-[11px] text-[var(--mf-text-4)]">
                        {folder.files} files
                        {folder.missing > 0 ? ` · ${folder.missing} missing` : ""}
                        {status !== "available" ? " · files kept" : ""}
                      </span>
                      <button
                        onClick={() => void checkFolder(folder)}
                        disabled={folderBusy}
                        title="Check this folder again"
                        className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                      >
                        {folderBusy ? "Checking…" : "Check Again"}
                      </button>
                      {!onAndroid() && status !== "available" && (
                        <button
                          onClick={() => void locateFolder(folder)}
                          disabled={folderBusy}
                          title="Point to where this folder is now"
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                        >
                          Locate Folder…
                        </button>
                      )}
                      {onAndroid() && isAndroidFolder(folder.path) && (
                        <button
                          onClick={() => void repickFolder(folder)}
                          disabled={folderBusy}
                          title="Pick this folder again so Android renews the app's read access"
                          className="rounded-md border border-[var(--mf-accent)]/60 px-2 py-1 text-[11px] text-[var(--mf-accent)] transition hover:bg-[var(--mf-hover)] disabled:opacity-40"
                        >
                          Pick folder again
                        </button>
                      )}
                      <button
                        onClick={() => scan(folder.path)}
                        disabled={busy || folderBusy}
                        title="Scan every file in this folder now"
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
                          title="Remove this folder from the library (files on disk are untouched)"
                          className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
                        >
                          Remove
                        </button>
                      )}
                      {onAndroid() && isAndroidFolder(folder.path) && status !== "available" && (
                        <p className="w-full rounded-md border border-amber-400/30 bg-amber-400/5 px-2 py-1.5 text-[11px] leading-relaxed text-amber-200">
                          Android no longer lets the app read this folder (the system can revoke access after
                          an update, clearing app data, or a long time unused). Nothing was deleted: the{" "}
                          {folder.files} registered {folder.files === 1 ? "file stays" : "files stay"} in your
                          library. Use <strong>Pick folder again</strong> to restore access, or remove the
                          folder and add it again with <strong>Add folder…</strong>. Videos kept in shared
                          storage can also be found through MediaStore while the folder grant is restricted.
                        </p>
                      )}
                    </li>
                  );
                })}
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
              {nothingShown && tokens.length > 0 && (
                <p className="text-sm text-[var(--mf-text-3)]">
                  No matches for “{query}”. Check the spelling, or search the folder path.
                </p>
              )}
              {continueGroups.length > 0 && (
                <section>
                  <h2 className="text-sm font-semibold text-[var(--mf-text)]">Continue watching</h2>
                  <div className="mt-2 grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
                    {continueGroups.map((g) => (
                      <SeriesCard
                        key={g.key}
                        group={g}
                        onOpen={(group) => onOpenSeries(group.key, null)}
                        onInfo={onInfo}
                        onRemove={onAndroid() ? undefined : removeSeriesFromCard}
                        onMenu={onAndroid() ? undefined : openSeriesMenu}
                      />
                    ))}
                  </div>
                </section>
              )}
              {episodeHits.length > 0 && (
                <section>
                  <h2 className="text-sm font-semibold text-[var(--mf-text)]">
                    Episode matches <span className="ml-1 text-[var(--mf-text-4)]">{episodeHits.length}</span>
                  </h2>
                  <ul className="mt-2 space-y-1">
                    {episodeHits.map((e) => (
                      <li key={e.id}>
                        <button
                          onClick={() => onOpenSeries(e.series_key || e.title.toLowerCase(), e.id)}
                          className="flex w-full flex-wrap items-center gap-3 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2 text-left transition hover:border-[var(--mf-accent)]/60 hover:bg-[var(--mf-hover)]"
                        >
                          <span className="w-16 shrink-0 font-mono text-[11px] text-[var(--mf-text-3)]">{episodeLabel(e)}</span>
                          <span className="min-w-0 flex-1 truncate text-xs text-[var(--mf-text)]">{e.meta_title ?? e.title}</span>
                          <span className="truncate font-mono text-[10px] text-[var(--mf-text-4)]">{e.relative_path}</span>
                          <span className="text-[10px] text-[var(--mf-accent)]">Open series →</span>
                        </button>
                      </li>
                    ))}
                  </ul>
                </section>
              )}
              {azGroups.length > 0 && (
                <section>
                  <div className="flex items-center justify-between gap-3">
                    <h2 className="text-sm font-semibold text-[var(--mf-text)]">
                      Browse A–Z <span className="ml-1 text-[var(--mf-text-4)]">{browseCards.length}</span>
                    </h2>
                  </div>
                  <div className={"mf-az-wrap mt-2" + (onAndroid() ? "" : " is-desktop")}>
                    <div className="mf-az-list" ref={azListRef}>
                      <div className="mf-grid-5">
                        {azGroups.map((group) => (
                          <Fragment key={group.letter}>
                            <div id={`letter-${group.letter}`} className="mf-az-letter">{group.letter}</div>
                            {group.items.map((card) => (
                              <div key={card.key}>{card.node}</div>
                            ))}
                          </Fragment>
                        ))}
                      </div>
                    </div>
                    <AlphabetIndex
                      letters={azLetters}
                      onPick={(letter) => {
                        const list = azListRef.current;
                        const target = document.getElementById(`letter-${letter}`);
                        if (!onAndroid() && list && target) {
                          // Desktop: the A-Z browser is its own scroll area, so
                          // jumping a letter never moves the main library page.
                          const top = list.scrollTop + target.getBoundingClientRect().top - list.getBoundingClientRect().top;
                          list.scrollTo({ top: Math.max(0, top), behavior: "smooth" });
                          return;
                        }
                        target?.scrollIntoView({
                          behavior: "smooth",
                          block: "start",
                        });
                      }}
                    />
                  </div>
                </section>
              )}
              <EntrySection
                title="Other"
                entries={others}
                onPlay={onPlay}
                onInfo={onInfo}
                onRemove={onAndroid() ? undefined : removeEntry}
                onMenu={onAndroid() ? undefined : openEntryMenu}
              />
            </>
          )}

          <p className="break-all text-[10px] text-[var(--mf-text-4)]">
            {dbError
              ? `Database error: ${dbError}`
              : db
                ? `${view?.files ?? 0} files · schema v${db.schema_version}`
                : ""}
          </p>

          {cardMenu && (
            <div
              className="mf-ctx-backdrop"
              onPointerDown={() => setCardMenu(null)}
              onContextMenu={(e) => {
                e.preventDefault();
                setCardMenu(null);
              }}
            >
              <div
                className="mf-ctx-menu"
                role="menu"
                aria-label={
                  cardMenu.kind === "entry"
                    ? `Actions for ${cardMenu.entry.meta_title ?? cardMenu.entry.title}`
                    : `Actions for ${cardMenu.group.title}`
                }
                style={{ left: cardMenu.x, top: cardMenu.y }}
                onPointerDown={(e) => e.stopPropagation()}
                onContextMenu={(e) => e.preventDefault()}
              >
                <div className="mf-ctx-title">
                  {cardMenu.kind === "entry"
                    ? (cardMenu.entry.meta_title ?? cardMenu.entry.title)
                    : cardMenu.group.title}
                </div>
                <button
                  type="button"
                  role="menuitem"
                  className="mf-ctx-danger"
                  onClick={() => {
                    const menu = cardMenu;
                    setCardMenu(null);
                    if (menu.kind === "entry") void removeEntry(menu.entry);
                    else void removeSeriesFromCard(menu.group);
                  }}
                >
                  <Icon name="trash" size={14} /> Remove from Library
                </button>
                <span className="mf-ctx-note">Files on disk are not touched.</span>
              </div>
            </div>
          )}

    </div>
  );
}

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

/// Deterministic PRNG so the discovery hero changes once per hour but stays
/// the same if the app is closed and reopened a few minutes later.
function mulberry32(seed: number): () => number {
  let value = seed | 0;
  return () => {
    value = (value + 0x6D2B79F5) | 0;
    let t = Math.imul(value ^ (value >>> 15), 1 | value);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function seededShuffle<T>(items: T[], random: () => number): T[] {
  const out = items.slice();
  for (let i = out.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [out[i], out[j]] = [out[j], out[i]];
  }
  return out;
}

function HomePage({
  profileId,
  onPlay,
  onInfo,
  onGo,
  onGoTab,
  onOpenSeries,
  onOpenMovie,
  onGenre,
}: {
  profileId: number | null;
  onPlay: (path: string, start: number) => void;
  onInfo: (path: string) => void;
  onGo: (page: Page) => void;
  onGoTab: (tab: LibraryTab) => void;
  onOpenSeries: (title: string, focusEpisodeId: number | null) => void;
  onOpenMovie: (path: string) => void;
  onGenre: (genre: string) => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [picks, setPicks] = useState<HeroSlide[]>([]);
  const [discovery, setDiscovery] = useState<Discovery | null>(null);

  useEffect(() => {
    invoke<Discovery>("discover_get")
      .then(setDiscovery)
      .catch(() => setDiscovery(null));
    invoke<LibraryOverview>("library_overview")
      .then((v) => {
        setView(v);
        const shows = buildSeries(v.entries);
        const films = v.entries.filter((e) => e.kind === "movie");
        const seriesSlide = (g: SeriesGroup, eyebrow: string): HeroSlide => ({
          key: `s:${g.key}`,
          title: g.title,
          image: g.backdrop ?? g.poster,
          eyebrow,
          badges: ["Series", ...g.entries[0].quality.slice(0, 2)],
          meta: [
            String(g.year ?? ""),
            `${g.seasons.length} ${g.seasons.length === 1 ? "season" : "seasons"}`,
            `${g.entries.length} episodes`,
            ...g.entries[0].quality.slice(0, 2),
          ],
          overview: g.overview,
          primaryLabel: resumeAt(g.next) > 0 ? "Resume series" : "Play series",
          onPrimary: () => onOpenSeries(g.key, null),
          onInfo: () => onOpenSeries(g.key, null),
        });
        const movieSlide = (m: LibEntry, eyebrow: string): HeroSlide => ({
          key: `m:${m.id}`,
          title: m.meta_title ?? m.title,
          image: m.meta_backdrop ?? m.meta_poster,
          eyebrow,
          badges: ["Movie", ...m.quality.slice(0, 2)],
          meta: [String(m.meta_year ?? m.year ?? ""), clock(m.duration_ms / 1000), ...m.quality.slice(0, 2)],
          overview: m.meta_overview,
          primaryLabel: resumeAt(m) > 0 ? `Resume ${clock(resumeAt(m))}` : "Play movie",
          onPrimary: () => onPlay(m.path, resumeAt(m)),
          onInfo: () => onOpenMovie(m.path),
        });

        const random = mulberry32(Math.floor(Date.now() / 3600000) + (profileId ?? 0));
        const take = <T,>(list: T[], n: number): T[] => seededShuffle(list, random).slice(0, n);

        const continuing = [
          ...shows
            .filter((g) => seriesProgress(g) > 0 && seriesProgress(g) < 100)
            .map((g) => seriesSlide(g, "Continue watching")),
          ...films.filter((m) => resumeAt(m) > 0).map((m) => movieSlide(m, "Continue watching")),
        ];
        const newMovies = films
          .slice()
          .sort((a, b) => b.added_at.localeCompare(a.added_at))
          .map((m) => movieSlide(m, "New movie"));
        const newSeries = shows
          .slice()
          .sort((a, b) => b.addedAt.localeCompare(a.addedAt))
          .map((g) => seriesSlide(g, "New series"));
        const chosen = new Set([...continuing, ...newMovies, ...newSeries].map((s) => s.key));
        const discover = [
          ...shows.map((g) => seriesSlide(g, "Discover")),
          ...films.map((m) => movieSlide(m, "Discover")),
        ].filter((s) => !chosen.has(s.key));

        const heroes: HeroSlide[] = [
          ...take(continuing, 3),
          ...take(newMovies, 2),
          ...take(newSeries, 2),
          ...take(discover, 5),
        ];
        setPicks(heroes);

      })
      .catch(() => setView(null));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [profileId]);

  const entries = view?.entries ?? [];
  const series = buildSeries(entries);
  const films = entries.filter((e) => e.kind === "movie");
  const scoreOf = (g: SeriesGroup) => seriesProgress(g) + g.watchedCount * 2;

  const seriesCard = (g: SeriesGroup, rank?: number): MediaCardData => ({
    key: `s:${g.key}`,
    title: g.title,
    image: g.poster,
    meta: `${g.entries.length} episodes · ${g.watchedCount} watched`,
    badges: g.entries[0].quality.slice(0, 2),
    progress: seriesProgress(g),
    rank,
    onClick: () => onOpenSeries(g.key, null),
    preview: {
      title: g.title,
      image: g.poster,
      meta: [g.year, `${g.entries.length} episodes`, `${g.seasons.length} ${g.seasons.length === 1 ? "season" : "seasons"}`].filter(Boolean).join(" · "),
      overview: g.overview,
      badges: g.entries[0].quality,
      progress: seriesProgress(g),
      note: `Next: ${episodeLabel(g.next)}`,
      episodes: g.entries.slice(0, 3).map((e) => ({ label: episodeLabel(e), title: e.meta_title ?? e.title })),
      actions: [
        { label: resumeAt(g.next) > 0 ? "Resume" : "Play", icon: "play", primary: true, onClick: () => onOpenSeries(g.key, null) },
        { label: "More info", icon: "info", onClick: () => onOpenSeries(g.key, null) },
      ],
    },
  });
  const filmCard = (e: LibEntry, rank?: number): MediaCardData => ({
    key: `m:${e.id}`,
    title: e.meta_title ?? e.title,
    image: e.meta_poster,
    meta: e.watched ? "Watched" : resumeAt(e) > 0 ? `Resume ${clock(resumeAt(e))}` : String(e.meta_year ?? e.year ?? e.kind),
    badges: e.quality.slice(0, 2),
    progress: e.duration_ms > 0 ? Math.min(100, (e.position_ms / e.duration_ms) * 100) : 0,
    rank,
    onClick: () => onOpenMovie(e.path),
    preview: {
      title: e.meta_title ?? e.title,
      image: e.meta_backdrop ?? e.meta_poster,
      meta: [e.meta_year ?? e.year, e.watched ? "Watched" : e.kind, ...e.quality.slice(0, 2)].filter(Boolean).join(" · "),
      overview: e.meta_overview,
      badges: e.quality,
      progress: e.duration_ms > 0 ? Math.min(100, (e.position_ms / e.duration_ms) * 100) : 0,
      note: resumeAt(e) > 0 ? `Resume from ${clock(resumeAt(e))}` : clock(e.duration_ms / 1000),
      actions: [
        { label: resumeAt(e) > 0 ? "Resume" : "Play", icon: "play", primary: true, onClick: () => onPlay(e.path, resumeAt(e)) },
        { label: "More info", icon: "info", onClick: () => onOpenMovie(e.path) },
      ],
    },
  });

  const continueItems: MediaCardData[] = [
    ...series.filter((g) => seriesProgress(g) > 0 && seriesProgress(g) < 100).map((g) => seriesCard(g)),
    ...films.filter((e) => resumeAt(e) > 0).map((e) => filmCard(e)),
  ];
  const recent = [
    ...series.slice().sort((a, b) => b.addedAt.localeCompare(a.addedAt)).map((g) => seriesCard(g)),
    ...films.slice().sort((a, b) => b.added_at.localeCompare(a.added_at)).map((e) => filmCard(e)),
  ].slice(0, 14);
  const top = [
    ...series.slice().sort((a, b) => scoreOf(b) - scoreOf(a)).map((g) => seriesCard(g)),
    ...films.slice().sort((a, b) => Number(b.watched) - Number(a.watched)).map((e) => filmCard(e)),
  ].slice(0, 10).map((item, i) => ({ ...item, rank: i + 1 }));
  const openDiscover = (it: DiscoverItem) => {
    if (it.kind === "series") onOpenSeries(it.target, null);
    else onPlay(it.path, it.start_ms / 1000);
  };

  function surpriseMe() {
    const pool: { series?: string; movie?: LibEntry }[] = [
      ...series.map((g) => ({ series: g.key })),
      ...films.map((e) => ({ movie: e })),
    ];
    if (pool.length === 0) return;
    const pick = pool[Math.floor(Math.random() * pool.length)];
    if (pick.series) onOpenSeries(pick.series, null);
    else if (pick.movie) onPlay(pick.movie.path, resumeAt(pick.movie));
  }

  const genreCounts = new Map<string, { count: number; poster: string | null }>();
  for (const e of entries) {
    for (const g of e.details?.genres ?? []) {
      const cur = genreCounts.get(g) ?? { count: 0, poster: null };
      cur.count += 1;
      cur.poster = cur.poster ?? e.meta_backdrop ?? e.meta_poster;
      genreCounts.set(g, cur);
    }
  }
  const genreTiles = [...genreCounts.entries()]
    .sort((a, b) => b[1].count - a[1].count || a[0].localeCompare(b[0]))
    .slice(0, 8);

  if (entries.length === 0) {
    return (
      <div className="mf-page space-y-5">
        <div className="mf-page-title"><h2>Home</h2></div>
        <EmptyState
          title="Your library is empty."
          note="Add a folder of movies or TV shows and scan it. Home will fill with your titles."
          action="Open settings"
          onAction={() => onGo("settings")}
        />
      </div>
    );
  }

  return (
    <div className="mf-page space-y-2">
      <div className="flex justify-end px-8 pt-4">
        <button className="mf-btn-icon" onClick={surpriseMe} title="Pick something from your library at random">
          <Icon name="spark" size={14} /> Surprise me
        </button>
      </div>
      <Hero slides={picks} />
      {genreTiles.length > 0 && (
        <section className="mf-genres px-8">
          <div className="mf-row-head px-0">
            <div className="flex items-baseline gap-3">
              <h2>Browse by genre</h2>
              <span>Built from your title details</span>
            </div>
          </div>
          <div className="mf-genre-grid">
            {genreTiles.map(([name, info]) => (
              <button
                key={name}
                className="mf-genre-tile"
                title={`Show ${name} titles`}
                onClick={() => onGenre(name)}
              >
                {info.poster && (
                  <img src={artwork(info.poster) ?? undefined} alt="" loading="lazy" referrerPolicy="no-referrer" />
                )}
                <span>{name}</span>
                <small>{info.count} {info.count === 1 ? "title" : "titles"}</small>
              </button>
            ))}
          </div>
        </section>
      )}
      <div className="px-8">
      <MediaRow title="Continue watching" items={continueItems} variant="landscape" subtitle="Pick up where you left off" />
      {discovery?.rows.filter((r) => r.id !== "recent").map((row) => (
        <MediaRow
          key={row.id}
          title={row.title}
          subtitle={row.subtitle}
          variant={row.id === "next_episode" ? "landscape" : "poster"}
          items={row.items.map((it) => discoverCard(it, openDiscover, onInfo))}
        />
      ))}
      {discovery && discovery.total_titles > 0 && discovery.enriched_titles === 0 && (
        <div className="mx-8 flex flex-wrap items-center gap-2 rounded-xl border border-dashed border-[var(--mf-line-2)] bg-[var(--mf-panel-2)] px-4 py-3 text-xs text-[var(--mf-text-3)]">
          <span>Get genres, cast and “Because you watched” rows: update title details in Settings.</span>
          <button className="mf-link" onClick={() => onGo("settings")}>Open Settings</button>
        </div>
      )}
      <MediaRow title="Top 10 in your library" items={top} variant="ranked" />
      <MediaRow title="TV shows" items={series.map((g) => seriesCard(g))} onSeeAll={() => onGoTab("series")} />
      <MediaRow title="Movies" items={films.map((e) => filmCard(e))} onSeeAll={() => onGoTab("movies")} />
      <MediaRow title="Recently added" items={recent} />
      </div>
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
    <div className="mf-page-inner space-y-4">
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
    <div className="mf-page-inner space-y-4">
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
                  <img src={artwork(r.poster) ?? undefined} alt="" className="h-full w-full object-cover" referrerPolicy="no-referrer" />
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

/// Bar list for taste and title breakdowns in Recap.
function RecapCounts({ title, rows }: { title: string; rows: { label: string; seconds: number; detail?: string }[] }) {
  const max = Math.max(1, ...rows.map((r) => r.seconds));
  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <h3 className="text-sm font-semibold text-[var(--mf-text)]">{title}</h3>
      <div className="mt-3 space-y-2">
        {rows.map((row) => (
          <div key={row.label} className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 text-xs">
            <span className="truncate text-[var(--mf-text-2)]">{row.label}</span>
            <span className="font-mono text-[11px] text-[var(--mf-text-3)]">
              {watchTime(row.seconds)}{row.detail ? ` · ${row.detail}` : ""}
            </span>
            <div className="col-span-2 h-1.5 overflow-hidden rounded-full bg-[var(--mf-panel-2)]">
              <div className="h-full rounded-full bg-[var(--mf-accent)]" style={{ width: `${Math.max(3, Math.round((row.seconds / max) * 100))}%` }} />
            </div>
          </div>
        ))}
      </div>
    </section>
  );
}

/// Vertical bar chart for one time series: months, weekdays or hours.
function RecapColumns({
  title,
  buckets,
  labels,
  sub,
}: {
  title: string;
  buckets: RecapBucket[];
  labels: string[];
  sub?: string;
}) {
  const max = Math.max(1, ...buckets.map((b) => b.seconds));
  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <div className="flex items-baseline justify-between gap-2">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">{title}</h3>
        {sub && <span className="text-[10px] text-[var(--mf-text-4)]">{sub}</span>}
      </div>
      <div className="mf-columns mt-4">
        {buckets.map((b, i) => (
          <div
            key={b.label}
            className="mf-column"
            title={`${labels[i] || b.label} · ${watchTime(b.seconds)} · ${b.sessions} ${b.sessions === 1 ? "session" : "sessions"}`}
          >
            <div
              className={`mf-column-fill ${b.seconds === 0 ? "empty" : ""}`}
              style={{ height: `${b.seconds > 0 ? Math.max(4, Math.round((b.seconds / max) * 100)) : 1}%` }}
            />
          </div>
        ))}
      </div>
      <div className="mf-column-labels">
        {buckets.map((b, i) => (
          <span key={b.label}>{labels[i] ?? ""}</span>
        ))}
      </div>
    </section>
  );
}

/// Ring chart for the movies versus episodes split.
function RecapDonut({ movies, episodes }: { movies: number; episodes: number }) {
  const total = Math.max(1, movies + episodes);
  const pct = Math.round((movies / total) * 100);
  const r = 44;
  const c = 2 * Math.PI * r;
  return (
    <div className="mf-donut">
      <svg viewBox="0 0 110 110" className="h-32 w-32 -rotate-90">
        <circle cx="55" cy="55" r={r} fill="none" stroke="var(--mf-hover)" strokeWidth="11" />
        <circle
          cx="55"
          cy="55"
          r={r}
          fill="none"
          stroke="var(--mf-accent)"
          strokeWidth="11"
          strokeLinecap="round"
          strokeDasharray={`${(movies / total) * c} ${c}`}
        />
      </svg>
      <div className="mf-donut-label">
        <strong>{pct}%</strong>
        <span>movies</span>
      </div>
    </div>
  );
}

const MONTH_SHORT = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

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

  const monthsAsc = recap ? recap.months.slice().reverse() : [];
  const monthStep = monthsAsc.length > 18 ? 3 : monthsAsc.length > 10 ? 2 : 1;
  const monthLabels = monthsAsc.map((b, i) => {
    if (i % monthStep !== 0) return "";
    const month = Number(b.label.split("-")[1]);
    return `${MONTH_SHORT[month - 1] ?? b.label} ${b.label.slice(2, 4)}`;
  });
  const hourLabels = recap
    ? recap.hours.map((b, i) => (i % 3 === 0 ? `${b.label}h` : ""))
    : [];

  return (
    <div className="mf-page-inner space-y-5">
      <PageTitle title="Recap" note="Your viewing story in numbers, from your watch sessions." />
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
          <section className="mf-recap-hero">
            <div className="min-w-0">
              <div className="mf-eyebrow"><Icon name="spark" size={13} /> Your watch story</div>
              <h2 className="mt-3 text-4xl font-black tracking-tight">{watchTime(recap.total_seconds)}</h2>
              <p className="mt-2 max-w-xl text-xs leading-relaxed text-[var(--mf-text-2)]">
                {recap.total_sessions} {recap.total_sessions === 1 ? "session" : "sessions"} over {recap.titles}{" "}
                {recap.titles === 1 ? "title" : "titles"}
                {recap.years.length > 0 ? ` · since ${recap.years[recap.years.length - 1].label}` : ""}
                {recap.active_month ? ` · busiest month ${recap.active_month}` : ""}
                {recap.active_weekday ? ` · favourite day ${recap.active_weekday}` : ""}
              </p>
            </div>
            <div className="mf-recap-stats">
              <div className="mf-recap-stat"><span>Total watch time</span><strong>{watchTime(recap.total_seconds)}</strong></div>
              <div className="mf-recap-stat"><span>Sessions</span><strong>{recap.total_sessions}</strong></div>
              <div className="mf-recap-stat"><span>Titles watched</span><strong>{recap.titles}</strong></div>
              {recap.average_seconds > 0 && (
                <div className="mf-recap-stat"><span>Average session</span><strong>{watchTime(recap.average_seconds)}</strong></div>
              )}
              {recap.longest_streak_days > 1 && (
                <div className="mf-recap-stat"><span>Best day streak</span><strong>{recap.longest_streak_days} days</strong></div>
              )}
              {recap.movies_seconds > 0 && (
                <div className="mf-recap-stat"><span>In movies</span><strong>{watchTime(recap.movies_seconds)}</strong></div>
              )}
              {recap.episodes_seconds > 0 && (
                <div className="mf-recap-stat"><span>In episodes</span><strong>{watchTime(recap.episodes_seconds)}</strong></div>
              )}
            </div>
          </section>

          <div className="grid gap-4 lg:grid-cols-3">
            <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
              <h3 className="text-sm font-semibold text-[var(--mf-text)]">Movies vs episodes</h3>
              <div className="mt-4 flex items-center gap-5">
                <RecapDonut movies={recap.movies_seconds} episodes={recap.episodes_seconds} />
                <div className="space-y-3 text-xs">
                  <div>
                    <span className="mf-legend-dot" style={{ background: "var(--mf-accent)" }} />
                    Movies
                    <div className="mt-0.5 font-semibold text-[var(--mf-text)]">{watchTime(recap.movies_seconds)}</div>
                    <div className="text-[10px] text-[var(--mf-text-4)]">{recap.movies_sessions} {recap.movies_sessions === 1 ? "session" : "sessions"}</div>
                  </div>
                  <div>
                    <span className="mf-legend-dot" style={{ background: "var(--mf-accent-2)" }} />
                    Episodes
                    <div className="mt-0.5 font-semibold text-[var(--mf-text)]">{watchTime(recap.episodes_seconds)}</div>
                    <div className="text-[10px] text-[var(--mf-text-4)]">{recap.episodes_sessions} {recap.episodes_sessions === 1 ? "session" : "sessions"}</div>
                  </div>
                </div>
              </div>
            </section>
            <div className="lg:col-span-2">
              <RecapBars title="By year" buckets={recap.years} labelOf={(l) => l} />
            </div>
          </div>

          <RecapColumns
            title="By month"
            buckets={monthsAsc}
            labels={monthLabels}
            sub={`${recap.months.length} active ${recap.months.length === 1 ? "month" : "months"}`}
          />

          <div className="grid gap-4 lg:grid-cols-2">
            <RecapColumns
              title="When you watch · weekday"
              buckets={recap.weekdays}
              labels={["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]}
            />
            <RecapColumns title="When you watch · hour" buckets={recap.hours} labels={hourLabels} />
          </div>

          {recap.personality.length > 0 && (
            <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
              <h3 className="text-sm font-semibold text-[var(--mf-text)]">Your viewing personality</h3>
              <div className="mt-3 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
                {recap.personality.map((line) => (
                  <div key={line.label} className="mf-persona">
                    <div className="text-[10px] uppercase tracking-widest text-[var(--mf-text-4)]">{line.label}</div>
                    <div className="mt-1 text-sm font-semibold text-[var(--mf-text)]">{line.value}</div>
                  </div>
                ))}
              </div>
            </section>
          )}

          <div className="grid gap-4 lg:grid-cols-2">
            {recap.top_titles.length > 0 && (
              <RecapCounts title="Top titles" rows={recap.top_titles.map((t) => ({ label: t.title, seconds: t.seconds, detail: `${t.sessions} ${t.sessions === 1 ? "session" : "sessions"}` }))} />
            )}
            {recap.top_genres.length > 0 && (
              <RecapCounts title="Most-watched genres" rows={recap.top_genres.map((g) => ({ label: g.label, seconds: g.seconds }))} />
            )}
            {recap.top_cast.length > 0 && (
              <RecapCounts title="Most-watched actors" rows={recap.top_cast.map((g) => ({ label: g.label, seconds: g.seconds }))} />
            )}
            {recap.top_directors.length > 0 && (
              <RecapCounts title="Most-watched directors" rows={recap.top_directors.map((g) => ({ label: g.label, seconds: g.seconds }))} />
            )}
          </div>
          {recap.top_genres.length === 0 && (
            <p className="text-[11px] text-[var(--mf-text-4)]">
              Update title details in Settings to see your top genres, actors and directors here.
            </p>
          )}
        </>
      )}
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Android library: browse the device folders, VLC style.                     */
/* Tap a folder, walk into sub-folders, tap a video to play it. The Home page */
/* still arranges every found video and series by rows.                       */
/* -------------------------------------------------------------------------- */

function MobileLibrary({
  refreshKey,
  onPlay,
  onLibraryChanged,
  onNotice,
}: {
  refreshKey: number;
  onPlay: (path: string, startSeconds: number) => void;
  onLibraryChanged: () => void;
  onNotice: (text: string, kind?: "ok" | "warn") => void;
}) {
  const [folders, setFolders] = useState<FolderInfo[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [addBusy, setAddBusy] = useState(false);
  const [manage, setManage] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState<number | null>(null);
  const [busyFolder, setBusyFolder] = useState<number | null>(null);
  const [rootUri, setRootUri] = useState("");
  const [crumb, setCrumb] = useState<{ docId: string; name: string }[]>([]);
  const [view, setView] = useState<BrowseFolder | null>(null);

  const loadFolders = useCallback(async () => {
    try {
      setFolders((await invoke<LibraryOverview>("library_overview")).folders);
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void loadFolders();
  }, [loadFolders, refreshKey]);

  async function browse(uri: string, docId: string) {
    setBusy(true);
    setError(null);
    try {
      setView(await invoke<BrowseFolder>("media_browse_folder", { uri, docId }));
    } catch (e) {
      setView(null);
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function openFolder(folder: FolderInfo) {
    if (!isAndroidFolder(folder.path)) {
      setError("This folder is not a phone folder. Add it again from the phone storage.");
      return;
    }
    setRootUri(folder.path);
    setCrumb([]);
    setManage(false);
    setError(null);
    void browse(folder.path, "");
  }

  function leaveBrowser() {
    setView(null);
    setRootUri("");
    setCrumb([]);
    setError(null);
    void loadFolders();
  }

  function goUp() {
    if (crumb.length === 0) {
      leaveBrowser();
      return;
    }
    const parent = crumb[crumb.length - 1];
    setCrumb((list) => list.slice(0, -1));
    void browse(rootUri, parent.docId === view?.rootId ? "" : parent.docId);
  }

  function enterFolder(folder: { docId: string; name: string }) {
    if (!view) return;
    setCrumb((list) => [...list, { docId: view.docId, name: view.name || "Folder" }]);
    void browse(rootUri, folder.docId);
  }

  async function addFolder() {
    setAddBusy(true);
    setError(null);
    try {
      const uri = await invoke<string | null>("media_pick_folder");
      if (!uri) return;
      const result = await invoke<ScanReport>("library_scan", { path: uri });
      onNotice(
        result.warning ?? `Folder added: ${result.added} new videos, ${result.files_seen} files checked.`,
        result.warning ? "warn" : "ok",
      );
      await loadFolders();
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setAddBusy(false);
    }
  }

  async function rescanFolder(folder: FolderInfo) {
    setBusyFolder(folder.id);
    setError(null);
    try {
      const result = await invoke<FolderScanResult>("library_folder_check", { folderId: folder.id });
      onNotice(result.message ?? `Checked ${folderLabel(folder.path)}: ${result.files_seen} files.`, "ok");
      await loadFolders();
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFolder(null);
    }
  }

  async function removeFolder(folder: FolderInfo) {
    setBusyFolder(folder.id);
    setError(null);
    try {
      await invoke("library_folder_remove", { path: folder.path });
      setConfirmRemove(null);
      onNotice(`Removed ${folderLabel(folder.path)} from the library. Files on the phone are not deleted.`, "ok");
      await loadFolders();
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFolder(null);
    }
  }

  async function repickFolder(folder: FolderInfo) {
    setBusyFolder(folder.id);
    setError(null);
    try {
      const uri = await invoke<string | null>("media_pick_folder");
      if (!uri) return;
      const result = await invoke<FolderScanResult>("library_folder_relocate", { folderId: folder.id, path: uri });
      onNotice(result.message ?? `Access restored for ${folderLabel(result.path)}.`, "ok");
      await loadFolders();
      onLibraryChanged();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusyFolder(null);
    }
  }

  if (view) {
    const title = view.name || crumb[crumb.length - 1]?.name || "Folder";
    return (
      <div className="mf-page-inner space-y-4">
        <div className="flex flex-wrap items-center gap-2">
          <button onClick={goUp} className="mf-btn-icon" title="Up one folder">
            <Icon name="back" size={15} /> Up
          </button>
          <button onClick={leaveBrowser} className="mf-btn-icon">All folders</button>
        </div>
        {crumb.length > 0 && (
          <p className="truncate text-[11px] text-[var(--mf-text-4)]" title={crumb.map((c) => c.name).join(" › ")}>
            {crumb.map((c) => c.name).join(" › ")}
          </p>
        )}
        <h2 className="text-base font-bold">{title}</h2>
        {error && <p role="alert" className="text-xs text-red-400">{error}</p>}
        {busy && <p className="mf-subtle text-xs" role="status">Opening folder…</p>}
        {!busy && view.folders.length === 0 && view.videos.length === 0 && (
          <p className="text-xs text-[var(--mf-text-3)]">No sub-folders or videos in this folder.</p>
        )}
        {view.folders.length > 0 && (
          <ul className="space-y-1.5">
            {view.folders.map((f) => (
              <li key={f.docId}>
                <button
                  className="flex w-full items-center gap-3 rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2.5 text-left"
                  onClick={() => enterFolder(f)}
                  title={`Open ${f.name}`}
                >
                  <Icon name="folder" size={18} />
                  <span className="min-w-0 flex-1 truncate text-sm">{f.name}</span>
                  <Icon name="next" size={14} />
                </button>
              </li>
            ))}
          </ul>
        )}
        {view.videos.length > 0 && (
          <ul className="space-y-1.5">
            {view.videos.map((v) => (
              <li key={v.uri}>
                <button
                  className="flex w-full items-center gap-3 rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] px-3 py-2.5 text-left"
                  onClick={() => onPlay(v.uri, 0)}
                  title={`Play ${v.name}`}
                >
                  <span className="grid h-9 w-9 shrink-0 place-items-center rounded-lg bg-[var(--mf-hover)]"><Icon name="play" size={15} /></span>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate text-sm text-[var(--mf-text)]">{v.name}</span>
                    <span className="block text-[10px] text-[var(--mf-text-4)]">{bytes(v.size)}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    );
  }

  const list = folders ?? [];
  return (
    <div className="mf-page-inner space-y-4">
      <div className="flex flex-wrap items-center gap-2">
        <button onClick={() => void addFolder()} disabled={addBusy} className="mf-btn-primary">
          <Icon name="plus" size={15} /> {addBusy ? "Adding folder…" : "Add folder"}
        </button>
        <button onClick={() => setManage((m) => !m)} className="mf-btn-icon">
          {manage ? "Done" : "Manage folders"}
        </button>
        <button onClick={() => void loadFolders()} className="mf-btn-icon" title="Read the folder list again">
          Refresh
        </button>
      </div>
      {error && <p role="alert" className="text-xs text-red-400">{error}</p>}
      <p className="text-[11px] leading-relaxed text-[var(--mf-text-3)]">
        Tap a folder to open it and pick a video, like a file manager. The Home page
        shows the videos and series found in your folders.
      </p>
      {folders === null && <p className="mf-subtle text-xs">Reading folders…</p>}
      {folders !== null && list.length === 0 && (
        <EmptyState
          title="No folders yet."
          note="Tap Add folder and choose a folder on this phone. Its videos appear on Home, Movies and TV shows."
        />
      )}
      <ul className="space-y-2">
        {list.map((folder) => (
          <li key={folder.id} className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-3">
            <button
              className="flex w-full items-center gap-3 text-left"
              onClick={() => openFolder(folder)}
              title={`Open ${folderLabel(folder.path)}`}
            >
              <span className="grid h-10 w-10 shrink-0 place-items-center rounded-lg bg-[var(--mf-hover)]"><Icon name="folder" size={19} /></span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-sm font-medium text-[var(--mf-text)]">{folderLabel(folder.path)}</span>
                <span className="block text-[10px] text-[var(--mf-text-4)]">
                  {folder.files} {folder.files === 1 ? "video" : "videos"}
                  {folder.missing > 0 ? ` · ${folder.missing} missing` : ""}
                  {folder.online
                    ? ""
                    : folder.status === "drive_disconnected"
                      ? " · storage not available"
                      : " · folder missing"}
                </span>
              </span>
              <Icon name="next" size={14} />
            </button>
            {!folder.online && isAndroidFolder(folder.path) && (
              <button
                onClick={() => void repickFolder(folder)}
                disabled={busyFolder === folder.id}
                className="mf-btn-icon mt-2"
              >
                Pick folder again
              </button>
            )}
            {manage && (
              <div className="mt-2 flex flex-wrap items-center gap-2">
                <button
                  onClick={() => void rescanFolder(folder)}
                  disabled={busyFolder === folder.id}
                  className="mf-btn-icon"
                >
                  {busyFolder === folder.id ? "Working…" : "Rescan"}
                </button>
                {isAndroidFolder(folder.path) && folder.online && (
                  <button
                    onClick={() => void repickFolder(folder)}
                    disabled={busyFolder === folder.id}
                    className="mf-btn-icon"
                  >
                    Pick folder again
                  </button>
                )}
                {confirmRemove === folder.id ? (
                  <>
                    <button
                      onClick={() => void removeFolder(folder)}
                      disabled={busyFolder === folder.id}
                      className="mf-btn-icon !border-red-400/50 !text-red-300"
                    >
                      Confirm remove
                    </button>
                    <button onClick={() => setConfirmRemove(null)} className="mf-btn-icon">
                      Cancel
                    </button>
                  </>
                ) : (
                  <button onClick={() => setConfirmRemove(folder.id)} className="mf-btn-icon">
                    Remove
                  </button>
                )}
              </div>
            )}
            {confirmRemove === folder.id && (
              <p className="mt-1.5 text-[10px] text-[var(--mf-text-4)]">
                Removes this folder and its videos from the library. Files on the phone are not deleted.
              </p>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}

function SettingsPage({
  look,
  onLook,
  db,
  dbError,
  profiles,
  onSwitchProfile,
  onNewProfile,
  onRenameProfile,
  onDeleteProfile,
  onStyleProfile,
}: {
  look: Appearance;
  onLook: (next: Appearance) => void;
  db: DbStatus | null;
  dbError: string | null;
  profiles: Profile[];
  onSwitchProfile: (id: number) => void;
  onNewProfile: () => void;
  onRenameProfile: (id: number, name: string) => void;
  onDeleteProfile: (id: number) => void;
  onStyleProfile: (id: number, accent: string, avatar: string) => void;
}) {
  const [tmdbSet, setTmdbSet] = useState(false);
  const [keyInput, setKeyInput] = useState("");
  const [keyBusy, setKeyBusy] = useState(false);
  const [keyMsg, setKeyMsg] = useState<string | null>(null);
  const [backupPath, setBackupPath] = useState("");
  const [backupMsg, setBackupMsg] = useState<string | null>(null);
  const [backupBusy, setBackupBusy] = useState(false);
  const [offline, setOffline] = useState<ArtworkStatus | null>(null);
  const [offlineMsg, setOfflineMsg] = useState<string | null>(null);
  const [offlineBusy, setOfflineBusy] = useState(false);
  const [editingProfile, setEditingProfile] = useState<number | null>(null);
  const [draftName, setDraftName] = useState("");

  const refreshOffline = useCallback(() => {
    invoke<ArtworkStatus>("artwork_status")
      .then(setOffline)
      .catch(() => {});
  }, []);

  useEffect(() => {
    refreshOffline();
  }, [refreshOffline]);

  async function downloadAll() {
    setOfflineBusy(true);
    setOfflineMsg(null);
    try {
      const r = await invoke<OfflineReport>("offline_cache_all");
      const art = r.artwork;
      const parts = [
        `${r.matched} of ${r.items} files matched metadata`,
        `${art.downloaded} new pictures, ${art.cached} already saved`,
        `${Math.max(1, Math.round(art.bytes / 1024))} KB on disk`,
      ];
      if (r.failed > 0) parts.push(`${r.failed} could not be matched`);
      if (art.failed > 0) parts.push(`${art.failed} pictures failed`);
      setOfflineMsg(`Saved for offline use: ${parts.join(", ")}.`);
      refreshOffline();
    } catch (e) {
      setOfflineMsg(String(e));
    } finally {
      setOfflineBusy(false);
    }
  }

  async function downloadArtwork() {
    setOfflineBusy(true);
    setOfflineMsg(null);
    try {
      const r = await invoke<ArtworkReport>("artwork_cache_all");
      setOfflineMsg(
        `Pictures: ${r.downloaded} downloaded, ${r.cached} already saved, ${r.failed} failed. ${Math.max(1, Math.round(r.bytes / 1024))} KB on disk.`
      );
      refreshOffline();
    } catch (e) {
      setOfflineMsg(String(e));
    } finally {
      setOfflineBusy(false);
    }
  }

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
      setKeyMsg("Key saved. Use Test key to confirm TMDB accepts it.");
    } catch (e) {
      setKeyMsg(String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  async function testKey() {
    setKeyBusy(true);
    setKeyMsg(null);
    try {
      setKeyMsg(await invoke<string>("metadata_test_key"));
    } catch (e) {
      setKeyMsg(String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  return (
    <div className="mf-page-inner space-y-4">
      <PageTitle
        title="Settings"
        note="Theme, accent, metadata and backups are saved in the database."
      />
      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Offline use</h3>
        <p className="mt-1 text-xs leading-relaxed text-[var(--mf-text-3)]">
          Titles, summaries and pictures are saved on this PC. Playback, browsing and
          search work with no internet. Download the library once to keep every poster
          and every missing match.
        </p>
        <p className="mt-2 font-mono text-[11px] text-[var(--mf-text-4)]">
          {offline
            ? `pictures saved: ${offline.saved} of ${offline.shows} · ${Math.max(1, Math.round(offline.bytes / 1024))} KB`
            : "pictures saved: reading…"}
        </p>
        <div className="mt-3 flex flex-wrap gap-2">
          <button
            onClick={() => void downloadAll()}
            disabled={offlineBusy}
            className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {offlineBusy ? "Downloading…" : "Download library for offline"}
          </button>
          <button
            onClick={() => void downloadArtwork()}
            disabled={offlineBusy}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            Pictures only
          </button>
        </div>
        {offlineMsg && (
          <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{offlineMsg}</p>
        )}
      </section>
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
        <div className="flex items-center justify-between gap-3">
          <h3 className="text-sm font-semibold text-[var(--mf-text)]">Profiles</h3>
          <button className="mf-btn-icon" onClick={onNewProfile}><Icon name="plus" size={14} /> New profile</button>
        </div>
        <p className="mf-subtle mt-1">
          Each profile has its own library folders, watch history and My List. A new profile starts empty until you scan a folder while it is active.
        </p>
        <div className="mt-3 space-y-2">
          {profiles.map((profile) => (
            <div key={profile.id} className="flex flex-wrap items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-2">
              <span
                className="grid h-9 w-9 shrink-0 place-items-center rounded-full text-xs font-bold text-[#07080f]"
                style={{ background: profile.accent ?? "#7aa2ff" }}
              >
                {(profile.avatar ?? profile.name).slice(0, 1).toUpperCase()}
              </span>
              {editingProfile === profile.id ? (
                <>
                  <input
                    className="mf-input min-w-0 flex-1"
                    value={draftName}
                    onChange={(e) => setDraftName(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter") {
                        onRenameProfile(profile.id, draftName);
                        setEditingProfile(null);
                      }
                    }}
                  />
                  <button className="mf-btn-icon" onClick={() => { onRenameProfile(profile.id, draftName); setEditingProfile(null); }}>Save</button>
                </>
              ) : (
                <span className="min-w-0 flex-1 truncate text-xs text-[var(--mf-text)]">
                  {profile.name}{profile.active ? " · active" : ""}
                </span>
              )}
              <div className="flex flex-wrap gap-1">
                {["#7aa2ff", "#a78bfa", "#34d399", "#f59e0b", "#fb7185"].map((color) => (
                  <button
                    key={color}
                    title={`Profile colour ${color}`}
                    onClick={() => onStyleProfile(profile.id, color, profile.name.slice(0, 1).toUpperCase())}
                    className="h-6 w-6 rounded-full border-2 border-transparent hover:border-white/70"
                    style={{ background: color }}
                  />
                ))}
              </div>
              {!profile.active && (
                <button className="mf-btn-icon" onClick={() => onSwitchProfile(profile.id)}>Switch</button>
              )}
              <button
                className="mf-btn-icon"
                onClick={() => { setEditingProfile(profile.id); setDraftName(profile.name); }}
              >
                Rename
              </button>
              {profiles.length > 1 && !profile.active && (
                <button className="mf-btn-icon !border-red-400/50 !text-red-400" onClick={() => onDeleteProfile(profile.id)}>Delete</button>
              )}
            </div>
          ))}
        </div>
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
          <button
            onClick={() => void testKey()}
            disabled={keyBusy || !tmdbSet}
            className="mf-btn-icon"
            title="Check that TMDB accepts the saved key"
          >
            Test key
          </button>
        </div>
        <p className="mf-subtle mt-2">
          {keyMsg ?? (tmdbSet ? "A TMDB key is set. Anime uses AniList and needs no key." : "No TMDB key yet. Anime matching still works.")}
        </p>
      </section>

      <AutoFindPanel />
      <EnrichPanel />
      <HealthPanel />
      <UpdatePanel android={onAndroid()} />

      <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Storage</h3>
        <p className="mt-2 break-all font-mono text-[11px] text-[var(--mf-text-3)]">
          {dbError ? `database error: ${dbError}` : db ? `${db.path} · schema v${db.schema_version}` : "no database yet"}
        </p>
      </section>
    </div>
  );
}

/// A full page for movies or for TV shows, so each one is its own section
/// instead of a tab inside the library.
function CategoryPage({
  kind,
  profileId,
  version,
  initialGenre,
  onPlay,
  onOpenSeries,
  onInfo,
  onAddFolder,
  onDetails,
}: {
  kind: "movies" | "series";
  profileId: number | null;
  version: number;
  initialGenre?: string;
  onPlay: (path: string, start: number) => void;
  onOpenSeries: (title: string, focus: number | null) => void;
  onInfo: (path: string) => void;
  onAddFolder: () => void;
  onDetails: (path: string) => void;
}) {
  const [view, setView] = useState<LibraryOverview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState<"title" | "year" | "added">("title");
  const [genre, setGenre] = useState(initialGenre ?? "");

  useEffect(() => {
    setGenre(initialGenre ?? "");
  }, [initialGenre]);
  const [decade, setDecade] = useState(0);
  const [minRating, setMinRating] = useState(0);

  useEffect(() => {
    setError(null);
    invoke<LibraryOverview>("library_overview")
      .then(setView)
      .catch((e) => setError(String(e)));
  }, [profileId, version]);

  const entries = view?.entries ?? [];
  const needle = query.trim().toLowerCase();
  const matchesText = (text: string) => !needle || text.toLowerCase().includes(needle);
  const genres = [...new Set(entries.flatMap((e) => e.details?.genres ?? []))].sort((a, b) => a.localeCompare(b));
  const decades = [...new Set(
    entries
      .map((e) => e.meta_year ?? e.year)
      .filter((y): y is number => y != null)
      .map((y) => Math.floor(y / 10) * 10)
  )].sort((a, b) => b - a);
  const passFilters = (details: TitleDetails | null | undefined, year: number | null) => {
    if (genre && !(details?.genres ?? []).some((g) => g.toLowerCase() === genre.toLowerCase())) return false;
    if (decade && (year == null || Math.floor(year / 10) * 10 !== decade)) return false;
    if (minRating > 0 && (details?.rating ?? 0) < minRating) return false;
    return true;
  };
  const filtersOn = Boolean(genre) || decade > 0 || minRating > 0;
  const clearFilters = () => {
    setGenre("");
    setDecade(0);
    setMinRating(0);
  };

  const movies = entries
    .filter((e) => e.kind === "movie")
    .filter((e) => matchesText(entryText(e)))
    .filter((e) => passFilters(e.details, e.meta_year ?? e.year))
    .slice()
    .sort((a, b) => {
      if (sort === "year") return (b.meta_year ?? b.year ?? 0) - (a.meta_year ?? a.year ?? 0);
      if (sort === "added") return b.added_at.localeCompare(a.added_at);
      return (a.meta_title ?? a.title).localeCompare(b.meta_title ?? b.title, undefined, {
        sensitivity: "base",
      });
    });

  const shows = buildSeries(entries)
    .filter((g) => matchesText(g.title) || g.entries.some((e) => matchesText(entryText(e))))
    .filter((g) => passFilters(g.entries.find((e) => e.details)?.details, g.year))
    .slice()
    .sort((a, b) => {
      if (sort === "year") return (b.year ?? 0) - (a.year ?? 0);
      if (sort === "added") return b.addedAt.localeCompare(a.addedAt);
      return a.title.localeCompare(b.title, undefined, { sensitivity: "base" });
    });

  const count = kind === "movies" ? movies.length : shows.length;
  const heading = kind === "movies" ? "Movies" : "TV Shows";

  return (
    <div className="mf-page-inner space-y-4">
      <PageTitle
        title={heading}
        note={
          kind === "movies"
            ? "Every movie in your library, with its poster, year and progress."
            : "Every series in your library. Open one to see its seasons and episodes."
        }
      />
      <div className="flex flex-wrap items-center gap-2">
        <input
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          placeholder={`Search ${heading.toLowerCase()}`}
          className="min-w-0 flex-1 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-input)] px-3 py-2 text-xs text-[var(--mf-text-2)] outline-none focus:border-[var(--mf-accent)]"
        />
        <select
          value={sort}
          onChange={(e) => setSort(e.target.value as "title" | "year" | "added")}
          className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
          title="Sort"
        >
          <option value="title">Title</option>
          <option value="year">Year (newest)</option>
          <option value="added">Recently added</option>
        </select>
        <select
          value={genre}
          onChange={(e) => setGenre(e.target.value)}
          title="Filter by genre"
          className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
        >
          <option value="">All genres</option>
          {genres.map((g) => (
            <option key={g} value={g}>{g}</option>
          ))}
        </select>
        <select
          value={decade}
          onChange={(e) => setDecade(Number(e.target.value))}
          title="Filter by release decade"
          className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
        >
          <option value={0}>Any year</option>
          {decades.map((d) => (
            <option key={d} value={d}>{d}s</option>
          ))}
        </select>
        <select
          value={minRating}
          onChange={(e) => setMinRating(Number(e.target.value))}
          title="Filter by rating"
          className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-2 text-xs text-[var(--mf-text-2)] outline-none"
        >
          <option value={0}>Any rating</option>
          <option value={7}>7.0+</option>
          <option value={8}>8.0+</option>
        </select>
        {filtersOn && (
          <button className="mf-btn-icon" onClick={clearFilters}>Clear filters</button>
        )}
        <span className="text-[11px] text-[var(--mf-text-4)]">{count} shown</span>
      </div>
      {error && <p className="text-xs text-red-400">{error}</p>}
      {!view && !error && <p className="mf-subtle text-xs">Loading…</p>}
      {view && count === 0 && (
        <EmptyState
          title={
            needle || filtersOn
              ? `No ${heading.toLowerCase()} match these filters.`
              : `No ${heading.toLowerCase()} yet.`
          }
          note={
            needle || filtersOn
              ? "Try fewer words, clear a filter, or update title details in Settings so search covers genres, cast and crew."
              : "Add a folder with your video files, then scan it in Settings."
          }
          action={needle || filtersOn ? "Clear search and filters" : "Add a folder"}
          onAction={
            needle || filtersOn
              ? () => { setQuery(""); clearFilters(); }
              : onAddFolder
          }
        />
      )}
      {kind === "series" && shows.length > 0 && (
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-5">
          {shows.map((g) => (
            <SeriesCard
              key={g.key}
              group={g}
              onOpen={(group) => onOpenSeries(group.key, null)}
              onInfo={onInfo}
            />
          ))}
        </div>
      )}
      {kind === "movies" && movies.length > 0 && (
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 lg:grid-cols-4">
          {movies.map((e) => (
            <EntryCard key={e.id} entry={e} onPlay={onPlay} onInfo={onInfo} onDetails={(item) => onDetails(item.path)} />
          ))}
        </div>
      )}
    </div>
  );
}

/** One place the user can be: a top-level page, a series page or a movie page. */
type ShellView = {
  page: Page;
  libTab: LibraryTab;
  genre: string;
  series: { title: string; focus: number | null } | null;
  movie: string | null;
};

const HOME_VIEW: ShellView = { page: "home", libTab: "all", genre: "", series: null, movie: null };

function sameView(a: ShellView, b: ShellView): boolean {
  return (
    a.page === b.page &&
    a.libTab === b.libTab &&
    a.genre === b.genre &&
    a.movie === b.movie &&
    ((a.series === null && b.series === null) ||
      (a.series !== null &&
        b.series !== null &&
        a.series.title === b.series.title &&
        a.series.focus === b.series.focus))
  );
}

type NavEntry = { view: ShellView; search: { query: string; open: boolean }; key: number };

/** Everything the splash screen loads once, so the shell opens on Home fully drawn. */
type ShellInitial = {
  look: Appearance;
  db: DbStatus | null;
  dbError: string | null;
  profiles: Profile[];
  onboarding: boolean;
  library: LibraryOverview | null;
};

function Shell({ platform, initial }: { platform: "unknown" | "android" | "desktop"; initial: ShellInitial }) {
  // Every launch opens on Home, whatever page was open last time.
  const [nav, setNav] = useState<{ entries: NavEntry[]; index: number }>(() => ({
    entries: [{ view: HOME_VIEW, search: { query: "", open: false }, key: 1 }],
    index: 0,
  }));
  const navRef = useRef(nav);
  const navKey = useRef(1);
  const scrollPositions = useRef(new Map<number, number>());
  const current = nav.entries[nav.index]?.view ?? HOME_VIEW;
  const { page, series, movie: moviePath } = current;
  const libTab = current.libTab;
  const genreFilter = current.genre;
  const [searchQuery, setSearchQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const searchRef = useRef({ query: "", open: false });
  searchRef.current = { query: searchQuery, open: searchOpen };

  const [look, setLook] = useState<Appearance>(initial.look);
  const [profiles, setProfiles] = useState<Profile[]>(initial.profiles);
  const [activeId, setActiveId] = useState<number | null>(
    () => initial.profiles.find((p) => p.active)?.id ?? null
  );
  const db: DbStatus | null = initial.db;
  const [error, setError] = useState<string | null>(initial.dbError);
  const [play, setPlay] = useState<{ path: string; start: number } | null>(null);
  const [playCount, setPlayCount] = useState(0);
  const [refreshKey, setRefreshKey] = useState(0);
  const [pendingInfo, setPendingInfo] = useState<string | null>(null);
  const [onboarding, setOnboarding] = useState<boolean>(initial.onboarding);
  const [library, setLibrary] = useState<LibraryOverview | null>(initial.library);
  const [showKeys, setShowKeys] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [notice, setNotice] = useState<{ text: string; kind: "ok" | "warn" } | null>(null);
  // Android uses the phone shell and the native player.
  const isMobile = platform === "android";

  const scrollElement = useCallback(
    () => document.querySelector<HTMLElement>(isMobile ? ".mf-m-main" : ".mf-main"),
    [isMobile]
  );

  const captureScroll = useCallback(
    (key: number) => {
      const el = scrollElement();
      if (el) scrollPositions.current.set(key, el.scrollTop);
    },
    [scrollElement]
  );

  const commitNav = useCallback((next: { entries: NavEntry[]; index: number }) => {
    navRef.current = next;
    setNav(next);
  }, []);

  const writeHash = useCallback((view: ShellView) => {
    const hash = view.series || view.movie ? "#/library" : `#/${view.page}`;
    if (window.location.hash !== hash) window.history.replaceState(null, "", hash);
  }, []);

  const applySearch = useCallback((search: { query: string; open: boolean }) => {
    searchRef.current = { ...search };
    setSearchQuery(search.query);
    setSearchOpen(search.open);
  }, []);

  /** Goes to a new place, remembering where we came from. No duplicate entries. */
  const pushView = useCallback(
    (patch: Partial<ShellView>) => {
      const state = navRef.current;
      const cur = state.entries[state.index];
      if (!cur) return;
      const nextView: ShellView = { ...cur.view, ...patch };
      if (sameView(cur.view, nextView)) return;
      captureScroll(cur.key);
      const key = ++navKey.current;
      const saved: NavEntry = { ...cur, search: { ...searchRef.current } };
      const entries = [
        ...state.entries.slice(0, state.index),
        saved,
        { view: nextView, search: { query: "", open: false }, key },
      ];
      commitNav({ entries, index: state.index + 1 });
      applySearch({ query: "", open: false });
      writeHash(nextView);
    },
    [applySearch, captureScroll, commitNav, writeHash]
  );

  /** Changes the current entry without adding history (tabs, filters). */
  const replaceView = useCallback(
    (patch: Partial<ShellView>) => {
      const state = navRef.current;
      const cur = state.entries[state.index];
      if (!cur) return;
      const nextView: ShellView = { ...cur.view, ...patch };
      if (sameView(cur.view, nextView)) return;
      const entries = state.entries.slice();
      entries[state.index] = { ...cur, view: nextView };
      commitNav({ entries, index: state.index });
      writeHash(nextView);
    },
    [commitNav, writeHash]
  );

  const resetStack = useCallback(
    (patch: Partial<ShellView>) => {
      const state = navRef.current;
      const cur = state.entries[state.index];
      if (!cur) return;
      const nextView: ShellView = { ...cur.view, ...patch };
      scrollPositions.current.clear();
      const key = ++navKey.current;
      commitNav({ entries: [{ view: nextView, search: { query: "", open: false }, key }], index: 0 });
      applySearch({ query: "", open: false });
      writeHash(nextView);
    },
    [applySearch, commitNav, writeHash]
  );

  const backView = useCallback((): boolean => {
    const state = navRef.current;
    if (state.index <= 0) return false;
    const cur = state.entries[state.index];
    captureScroll(cur.key);
    // Remember the open search on the entry we leave, so going Back to a
    // search result reopens the same search.
    const entries = state.entries.slice();
    const index = state.index - 1;
    const target = entries[index];
    commitNav({ entries, index });
    applySearch(target.search);
    writeHash(target.view);
    return true;
  }, [applySearch, captureScroll, commitNav, writeHash]);

  const openPlayer = useCallback(
    (path: string, start: number) => {
      const state = navRef.current;
      const cur = state.entries[state.index];
      if (cur) captureScroll(cur.key);
      setPlay({ path, start });
    },
    [captureScroll]
  );

  // Videos that arrived while another one plays, oldest first.
  const [queue, setQueue] = useState<string[]>([]);
  const playRef = useRef(play);
  useEffect(() => { playRef.current = play; }, [play]);

  /// A video opened from Explorer, or from a second app launch. If something
  /// is already playing it waits in the queue.
  const openExternal = useCallback((file: string) => {
    const next = file.trim();
    if (!next) return;
    if (playRef.current) {
      setQueue((q) => (q.includes(next) ? q : [...q, next]));
      return;
    }
    setPlay({ path: next, start: 0 });
  }, []);

  useEffect(() => {
    let stop: (() => void) | undefined;
    void listen<string>("open-file", (event) => openExternal(event.payload)).then((un) => {
      stop = un;
    });
    void invoke<string | null>("opened_file")
      .then((file) => { if (file) openExternal(file); })
      .catch(() => {});
    return () => stop?.();
  }, [openExternal]);

  // Android Open With and Share: take the waiting content URI and play it.
  // The page history is not touched, so closing the player returns to the
  // screen that was open before (and the first screen when launched cold).
  useEffect(() => {
    if (!isMobile) return;
    const take = () => {
      void invoke<string | null>("media_take_external")
        .then((uri) => { if (uri) openExternal(uri); })
        .catch(() => {});
    };
    take();
    window.addEventListener("mf-external-open", take);
    return () => window.removeEventListener("mf-external-open", take);
  }, [isMobile, openExternal]);

  const loadProfiles = useCallback(async () => {
    try {
      const list = await invoke<Profile[]>("profiles_list");
      setProfiles(list);
      const active = list.find((p) => p.active);
      if (active) setActiveId(active.id);
    } catch (e) { setError(String(e)); }
  }, []);

  const loadLibrary = useCallback(async () => {
    try {
      setLibrary(await invoke<LibraryOverview>("library_overview"));
    } catch { /* the Library page shows its own errors */ }
  }, []);
  const loadLibraryRef = useRef(loadLibrary);
  loadLibraryRef.current = loadLibrary;

  // The library monitor announces folder changes, new content and missing
  // files; refresh what is on screen without interrupting anything.
  useEffect(() => {
    let stop: (() => void) | undefined;
    void listen("library-changed", () => {
      setRefreshKey((n) => n + 1);
      void loadLibraryRef.current();
    }).then((un) => { stop = un; });
    return () => stop?.();
  }, []);

  useEffect(() => {
    // Kept for deep links and UI tests: the hash always mirrors the top page.
    window.history.replaceState(null, "", "#/home");
    if (initial.dbError) setError(initial.dbError);
  }, [initial.dbError]);

  // Bring back the scroll position of the place we returned to (or the top
  // of a new place). Runs twice for layout that settles after data arrives.
  useEffect(() => {
    if (play || onboarding) return;
    const el = scrollElement();
    if (!el) return;
    const entry = navRef.current.entries[navRef.current.index];
    if (!entry) return;
    const saved = scrollPositions.current.get(entry.key) ?? 0;
    let second = 0;
    let later = 0;
    let latest = 0;
    const raf = requestAnimationFrame(() => {
      el.scrollTop = saved;
      second = requestAnimationFrame(() => { el.scrollTop = saved; });
      later = window.setTimeout(() => { el.scrollTop = saved; }, 160);
      latest = window.setTimeout(() => { el.scrollTop = saved; }, 520);
    });
    return () => {
      cancelAnimationFrame(raf);
      cancelAnimationFrame(second);
      window.clearTimeout(later);
      window.clearTimeout(latest);
    };
  }, [nav, play, onboarding, isMobile, scrollElement]);

  // Android system back and the desktop Back keys walk the history stack.
  useEffect(() => {
    const onBack = () => {
      if (showKeys) { setShowKeys(false); return; }
      if (pendingInfo) { setPendingInfo(null); return; }
      if (updateInfo) { setUpdateInfo(null); return; }
      if (searchRef.current.open) {
        applySearch({ ...searchRef.current, open: false });
        return;
      }
      if (backView()) return;
      if (isMobile) void invoke("app_exit").catch(() => {});
    };
    if (isMobile) {
      window.addEventListener("mf-back", onBack);
      return () => window.removeEventListener("mf-back", onBack);
    }
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || playRef.current) return;
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target?.isContentEditable) return;
      if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        onBack();
      } else if (e.key === "Backspace" && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (navRef.current.index > 0) {
          e.preventDefault();
          onBack();
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [isMobile, showKeys, pendingInfo, updateInfo, applySearch, backView]);

  useEffect(() => {
    if (look.theme !== "system") return;
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const onChange = () => paintLook(look);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, [look]);

  useEffect(() => { void loadLibrary(); }, [activeId, playCount, refreshKey, loadLibrary]);

  // Library notices name a real change once (a drive went away, a folder was
  // found again, files went missing). They fade by themselves.
  useEffect(() => {
    if (!notice) return;
    const timer = window.setTimeout(() => setNotice(null), 9000);
    return () => window.clearTimeout(timer);
  }, [notice]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    void listen<LibraryNotice>("library-notice", (event) => {
      const n = event.payload;
      if (!n?.message) return;
      setNotice({ text: n.message, kind: n.kind === "online" ? "ok" : "warn" });
    }).then((un) => { stop = un; });
    return () => stop?.();
  }, []);

  // One quiet metadata auto-find pass at start for titles that arrived without
  // metadata. Settings has the on-demand button; this only fills empty matches.
  useEffect(() => {
    const testMode = (window as unknown as { __MF_UITEST_MODE?: string }).__MF_UITEST_MODE;
    if (testMode) return;
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void invoke<{ matched: number }>("metadata_autofind", { limit: 8, force: false })
        .then((report) => {
          if (cancelled || !report || report.matched <= 0) return;
          setRefreshKey((n) => n + 1);
          void loadLibraryRef.current();
        })
        .catch(() => {});
    }, 7000);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  const onTitleRemoved = useCallback(() => {
    setRefreshKey((n) => n + 1);
    void loadLibraryRef.current();
    // Leave the page of the removed title; go back to the previous screen.
    if (!backView()) {
      replaceView({ series: null, movie: null, page: "library", libTab: "all", genre: "" });
    }
  }, [backView, replaceView]);

  function go(next: Page) {
    if (next === "library") {
      pushView({ page: "library", libTab: "all", genre: "", series: null, movie: null });
    } else {
      pushView({ page: next, libTab: "all", genre: "", series: null, movie: null });
    }
  }

  function goTab(tab: LibraryTab) {
    const state = navRef.current;
    const cur = state.entries[state.index];
    if (!cur) return;
    if (cur.view.page === "library" && !cur.view.series && !cur.view.movie) {
      if (cur.view.libTab !== tab || cur.view.genre) {
        captureScroll(cur.key);
        replaceView({ libTab: tab, genre: "" });
      }
      return;
    }
    pushView({ page: "library", libTab: tab, series: null, movie: null, genre: "" });
  }

  function openMovie(path: string) {
    pushView({ movie: path, series: null });
  }

  function goGenre(genre: string) {
    pushView({ page: "movies", genre, libTab: "all", series: null, movie: null });
  }

  function openSeries(title: string, focus: number | null) {
    const state = navRef.current;
    const cur = state.entries[state.index]?.view ?? HOME_VIEW;
    if (cur.series && cur.series.title === title && cur.series.focus === focus) return;
    const libTab = cur.page === "library" ? cur.libTab : "all";
    pushView({ page: "library", libTab, genre: "", series: { title, focus }, movie: null });
  }

  async function saveLook(next: Appearance) {
    setLook(next);
    paintLook(next);
    try {
      setLook(await invoke<Appearance>("appearance_set", { theme: next.theme, accent: next.accent }));
    } catch (e) { setError(String(e)); }
  }

  async function switchProfile(id: number) {
    try {
      await invoke("profile_set_active", { id });
      setActiveId(id);
      // Another profile sees other folders and ratings: start again from the
      // same page without the old profile's series/movie pages in history.
      resetStack({ series: null, movie: null, genre: "" });
      await loadProfiles();
    } catch (e) { setError(String(e)); }
  }

  async function newProfile() {
    try {
      await invoke<Profile>("profile_create", { name: `Profile ${profiles.length + 1}` });
      await loadProfiles();
    } catch (e) { setError(String(e)); }
  }

  async function renameProfile(id: number, name: string) {
    try {
      await invoke("profile_rename", { id, name });
      await loadProfiles();
    } catch (e) { setError(String(e)); }
  }

  async function deleteProfile(id: number) {
    try {
      await invoke("profile_delete", { id });
      await loadProfiles();
      void loadLibrary();
    } catch (e) { setError(String(e)); }
  }

  async function styleProfile(id: number, accent: string, avatar: string) {
    try {
      await invoke("profile_set_style", { id, accent, avatar });
      await loadProfiles();
    } catch (e) { setError(String(e)); }
  }

  async function addFolder() {
    try {
      if (isMobile) {
        // Phone: the system folder picker returns a folder URI.
        const uri = await invoke<string | null>("media_pick_folder");
        if (!uri) return;
        await invoke("library_scan", { path: uri });
        setRefreshKey((n) => n + 1);
        goTab("all");
        return;
      }
      const dir = await openDialog({ directory: true, multiple: false });
      if (typeof dir === "string" && dir) {
        await invoke("library_scan", { path: dir });
        setRefreshKey((n) => n + 1);
        goTab("all");
      }
    } catch (e) { setError(String(e)); }
  }

  const entries = library?.entries ?? [];
  const groups = buildSeries(entries);
  const searchItems: SearchItem[] = [
    ...groups.map((g) => ({
      key: `s:${g.key}`,
      title: g.title,
      subtitle: `${g.entries.length} episodes · series`,
      image: g.poster,
      onSelect: () => openSeries(g.key, null),
    })),
    ...entries.filter((e) => e.kind === "movie").map((e) => ({
      key: `m:${e.id}`,
      title: e.meta_title ?? e.title,
      subtitle: `Movie · ${e.meta_year ?? e.year ?? "?"}`,
      image: e.meta_poster,
      onSelect: () => openPlayer(e.path, resumeAt(e)),
    })),
    ...entries.filter((e) => e.kind === "episode").map((e) => ({
      key: `e:${e.id}`,
      title: `${e.meta_title ?? e.series_title ?? e.title} · ${episodeLabel(e)}`,
      subtitle: e.relative_path,
      image: e.meta_poster,
      onSelect: () => openSeries(e.series_key || e.title.toLowerCase(), e.id),
    })),
  ];

  const navItems: { id: string; label: string; icon: IconName }[] = [
    { id: "home", label: "Home", icon: "home" },
    { id: "series", label: "TV Shows", icon: "tv" },
    { id: "movies", label: "Movies", icon: "film" },
    { id: "list", label: "My List", icon: "heart" },
    { id: "history", label: "Recently Watched", icon: "clock" },
    { id: "recap", label: "Recap", icon: "star" },
    { id: "library", label: "Library", icon: "folder" },
    { id: "settings", label: "Settings", icon: "settings" },
  ];
  const activeNav =
    page === "library" ? (libTab === "series" ? "series" : libTab === "movies" ? "movies" : "library") : page;

  // Android shows a short bottom bar: five destinations, no desktop rail.
  const mobileNav: MobileNavItem[] = [
    { id: "home", label: "Home", icon: "home" },
    { id: "movies", label: "Movies", icon: "film" },
    { id: "series", label: "TV shows", icon: "tv" },
    { id: "library", label: "Library", icon: "folder" },
    { id: "settings", label: "Settings", icon: "settings" },
  ];
  const mobileTitles: Record<string, string> = {
    home: "Home",
    library: "Library",
    movies: "Movies",
    series: "TV shows",
    history: "Recently watched",
    list: "My list",
    recap: "Recap",
    settings: "Settings",
  };

  // Check GitHub at start and every few hours for a newer release. Network
  // hiccups are ignored here; Settings shows them when the user asks.
  useEffect(() => {
    const testMode = (window as unknown as { __MF_UITEST_MODE?: string }).__MF_UITEST_MODE;
    if (testMode) return;
    let cancelled = false;
    const check = () => {
      if (playRef.current) return; // never interrupt a video with a popup
      void invoke<UpdateInfo>("update_check")
        .then((info) => {
          if (cancelled) return;
          // "Later" remembers that version; a newer release asks again.
          if (info.available && !isUpdatePostponed(info)) setUpdateInfo(info);
        })
        .catch(() => {});
    };
    const first = window.setTimeout(check, 4200);
    const repeat = window.setInterval(check, 6 * 60 * 60 * 1000);
    return () => {
      cancelled = true;
      window.clearTimeout(first);
      window.clearInterval(repeat);
    };
  }, []);

  if (onboarding && !play) {
    return (
      <Wizard
        profiles={profiles}
        onRenamed={(renamed) => setProfiles((list) => list.map((p) => (p.id === renamed.id ? renamed : p)))}
        onDone={() => {
          void loadProfiles().then(() => {
            setOnboarding(false);
            resetStack(HOME_VIEW);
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
        queueCount={queue.length}
        mobile={isMobile}
        onClose={() => {
          setPlayCount((n) => n + 1);
          const nextUp = queue[0] ?? null;
          if (nextUp) {
            setQueue((q) => q.slice(1));
            setPlay({ path: nextUp, start: 0 });
          } else {
            setPlay(null);
            void loadLibrary();
          }
        }}
        onNext={(nextPath) => setPlay({ path: nextPath, start: 0 })}
        onPrev={(nextPath) => setPlay({ path: nextPath, start: 0 })}
        onGoSeries={(key, focus) => {
          setQueue([]);
          setPlay(null);
          openSeries(key, focus);
        }}
      />
    );
  }

  const body = (
    <>
      {error && <p className="mx-8 mt-3 text-xs text-red-400">{error}</p>}
      {notice && (
        <div
          role="status"
          className={`mx-4 mt-3 flex items-start gap-2 rounded-lg border px-3 py-2 text-xs ${
            notice.kind === "warn" ? "border-amber-400/50 text-amber-200" : "border-emerald-400/40 text-emerald-300"
          }`}
        >
          <span className="min-w-0 flex-1">{notice.text}</span>
          <button className="mf-btn-icon px-2 py-0.5 text-[10px]" onClick={() => setNotice(null)} aria-label="Dismiss notice">
            Close
          </button>
        </div>
      )}
      {series && (
        <SeriesPage
          title={series.title}
          focusEpisodeId={series.focus}
          onBack={() => { backView(); }}
          onPlay={openPlayer}
          onInfo={(path) => setPendingInfo(path)}
          onOpenSeries={(key) => openSeries(key, null)}
          onOpenMovie={(path) => openMovie(path)}
          onRemoved={onTitleRemoved}
        />
      )}
      {!series && moviePath && (
        <MovieDetail
          path={moviePath}
          profileId={activeId}
          version={playCount + refreshKey}
          onBack={() => { backView(); }}
          onPlay={openPlayer}
          onInfo={(path) => setPendingInfo(path)}
          onOpenSeries={(key) => openSeries(key, null)}
          onOpenMovie={(path) => openMovie(path)}
          onRemoved={onTitleRemoved}
        />
      )}
      {!series && !moviePath && page === "movies" && (
        <CategoryPage
          kind="movies"
          profileId={activeId}
          version={playCount + refreshKey}
          initialGenre={genreFilter}
          onPlay={openPlayer}
          onOpenSeries={openSeries}
          onInfo={(path) => setPendingInfo(path)}
          onAddFolder={() => void addFolder()}
          onDetails={openMovie}
        />
      )}
      {!series && !moviePath && page === "series" && (
        <CategoryPage
          kind="series"
          profileId={activeId}
          version={playCount + refreshKey}
          initialGenre=""
          onPlay={openPlayer}
          onOpenSeries={openSeries}
          onInfo={(path) => setPendingInfo(path)}
          onAddFolder={() => void addFolder()}
          onDetails={openMovie}
        />
      )}
      {!series && !moviePath && page === "library" && (isMobile ? (
        <MobileLibrary
          refreshKey={refreshKey}
          onPlay={openPlayer}
          onLibraryChanged={() => {
            void loadLibrary();
            setRefreshKey((n) => n + 1);
          }}
          onNotice={(text, kind) => setNotice({ text, kind: kind ?? "ok" })}
        />
      ) : (
        <Library
          db={db}
          dbError={error}
          profileId={activeId}
          onPlay={openPlayer}
          playVersion={playCount}
          refreshKey={refreshKey}
          tab={libTab}
          onTab={goTab}
          onInfo={(path) => setPendingInfo(path)}
          onGo={go}
          onOpenSeries={openSeries}
          onLibraryChanged={() => {
            void loadLibrary();
            setRefreshKey((n) => n + 1);
          }}
        />
      ))}
      {!series && !moviePath && page === "home" && (
        <HomePage
          profileId={activeId}
          onPlay={openPlayer}
          onInfo={(path) => { setPendingInfo(path); }}
          onGo={go}
          onGoTab={goTab}
          onOpenSeries={openSeries}
          onOpenMovie={openMovie}
          onGenre={goGenre}
        />
      )}
      {!series && !moviePath && page === "history" && <HistoryPage profileId={activeId} onPlay={openPlayer} onGo={go} />}
      {!series && !moviePath && page === "list" && <MyListPage profileId={activeId} onPlay={openPlayer} onGo={go} />}
      {!series && !moviePath && page === "recap" && <RecapPage profileId={activeId} onGo={go} />}
      {!series && !moviePath && page === "settings" && (
        <SettingsPage
          look={look}
          onLook={saveLook}
          db={db}
          dbError={error}
          profiles={profiles}
          onSwitchProfile={(id) => void switchProfile(id)}
          onNewProfile={() => void newProfile()}
          onRenameProfile={(id, name) => void renameProfile(id, name)}
          onDeleteProfile={(id) => void deleteProfile(id)}
          onStyleProfile={(id, accent, avatar) => void styleProfile(id, accent, avatar)}
        />
      )}

      {pendingInfo && (
        <MetadataDialog
          path={pendingInfo}
          onClose={() => setPendingInfo(null)}
          onChanged={() => {
            void loadLibrary();
            setRefreshKey((n) => n + 1);
          }}
        />
      )}
      {showKeys && (
        <div className="mf-modal-backdrop" onClick={() => setShowKeys(false)}>
          <div className="mf-modal max-w-xl p-5" onClick={(e) => e.stopPropagation()}>
            <div className="flex items-center justify-between">
              <h3 className="text-sm font-bold">Player shortcuts</h3>
              <button className="mf-round" onClick={() => setShowKeys(false)}><Icon name="close" size={15} /></button>
            </div>
            <p className="mf-subtle mt-2">Open any video to use these. The same list is available in the player with <kbd>?</kbd>.</p>
            <div className="mf-keys-grid mt-4 text-[11px] text-[var(--mf-text-2)]">
              {[
                ["Space / K", "Play or pause"], ["← / →", "Seek 10s (Shift/Ctrl 60s)"],
                ["J / L", "Seek 10s back / forward"], ["↑ / ↓", "Volume"],
                ["M", "Mute"], ["F", "Full screen"],
                ["C / A", "Subtitle / audio track"], ["V", "Subtitles on/off"],
                ["S", "Save screenshot"], ["T", "Cycle speed (0.5×–2×)"],
                ["[ / ]", "Slower / faster (0.25×)"], ["Z / Shift+Z", "Subtitle delay"],
                ["PgUp / PgDn", "Next / previous chapter"], ["0–9", "Jump to 0–90%"],
                ["N / P", "Next / previous episode"], ["E / I", "Episodes / media info"], ["Esc", "Close player"],
              ].map(([key, what]) => (
                <div key={key} className="flex items-center gap-2"><kbd>{key}</kbd><span>{what}</span></div>
              ))}
            </div>
          </div>
        </div>
      )}
      {updateInfo && <UpdatePopup info={updateInfo} android={isMobile} onClose={() => setUpdateInfo(null)} />}
    </>
  );

  const backFromDetail = series || moviePath ? () => { backView(); } : undefined;
  const searchProps = {
    searchQuery,
    searchOpen,
    onSearchQuery: setSearchQuery,
    onSearchOpen: setSearchOpen,
  };

  if (isMobile) {
    return (
      <MobileChrome
        items={mobileNav}
        active={activeNav}
        onNavigate={(id) => go(id as Page)}
        searchItems={searchItems}
        title={series ? series.title : (mobileTitles[page] ?? "Home")}
        onBack={backFromDetail}
        onProfile={() => go("settings")}
        {...searchProps}
      >
        {body}
      </MobileChrome>
    );
  }

  return (
    <AppChrome
      items={navItems}
      active={activeNav}
      onNavigate={(id) => go(id as Page)}
      searchItems={searchItems}
      profiles={profiles}
      activeProfile={activeId}
      onProfile={(id) => void switchProfile(id)}
      onNewProfile={() => void newProfile()}
      onAddFolder={() => void addFolder()}
      onOpenPlayerHelp={() => setShowKeys(true)}
      {...searchProps}
    >
      {body}
    </AppChrome>
  );
}

function Splash({ ready, onDone }: { ready: boolean; onDone: () => void }) {
  const skip = () => {
    if (ready) onDone();
  };
  return (
    <div
      className="mf-splash"
      role="button"
      tabIndex={0}
      aria-label={ready ? "MoonFros Player is ready. Tap anywhere to continue." : "MoonFros Player is opening."}
      onClick={skip}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " " || e.key === "Escape") skip();
      }}
    >
      <div className="mf-splash-glow" />
      <div className="mf-splash-mark">M</div>
      <div className="mf-splash-maker">{brand.maker.toUpperCase()}</div>
      <h1 className="mf-splash-title">MoonFros <span>Player</span></h1>
      <p className="mf-splash-slogan">{brand.slogan}</p>
      <p className="mf-splash-hint">{ready ? "Tap anywhere to skip" : "Getting your library ready…"}</p>
    </div>
  );
}

type Boot = {
  platform: "android" | "desktop";
  look: Appearance;
  db: DbStatus | null;
  dbError: string | null;
  profiles: Profile[];
  onboarding: boolean;
  library: LibraryOverview | null;
};

const DEFAULT_LOOK: Appearance = { theme: "dark", accent: "#7aa2ff" };
// Long enough to read the logo, short enough to never feel like a wait.
const MIN_SPLASH_MS = 1800;

/// Loads everything the first screen needs in one pass, while the splash is
/// the only thing on screen. A failed call never blocks startup: the shell
/// shows the error (or its own empty state) instead.
async function loadBoot(): Promise<Boot> {
  const [platform, look, db, testMode, onboarding, profiles, library] = await Promise.allSettled([
    invoke<string>("app_platform"),
    invoke<Appearance>("appearance_get"),
    invoke<DbStatus>("db_status"),
    invoke<string | null>("uitest_mode"),
    invoke<OnboardingStatus>("onboarding_status"),
    invoke<Profile[]>("profiles_list"),
    invoke<LibraryOverview>("library_overview"),
  ]);
  const platformValue = platform.status === "fulfilled" ? platform.value : "desktop";
  const mobile = platformValue === "android";
  ANDROID = mobile;
  const test = testMode.status === "fulfilled" ? testMode.value : null;
  // Only the onboarding tests see the wizard. Tour and upgrade tests start as
  // a returning user, so the app opens on Home.
  const wizardAllowed = !test || test === "p8" || test === "p8e";
  const complete = onboarding.status === "fulfilled" ? onboarding.value.complete : true;
  return {
    platform: mobile ? "android" : "desktop",
    look: look.status === "fulfilled" ? look.value : DEFAULT_LOOK,
    db: db.status === "fulfilled" ? db.value : null,
    dbError: db.status === "rejected" ? String(db.reason) : null,
    profiles: profiles.status === "fulfilled" ? profiles.value : [],
    onboarding: !complete && wizardAllowed,
    library: library.status === "fulfilled" ? library.value : null,
  };
}

export default function App() {
  const [boot, setBoot] = useState<Boot | null>(null);
  const [splash, setSplash] = useState(true);
  const startedAt = useRef(Date.now());

  // The shell is not mounted until the splash is gone, so pages never paint
  // behind it and the app lands straight on Home with its data already there.
  useEffect(() => {
    let cancelled = false;
    void loadBoot().then((result) => {
      if (cancelled) return;
      paintLook(result.look);
      setBoot(result);
    });
    return () => { cancelled = true; };
  }, []);

  useEffect(() => {
    if (!boot) return;
    // Android has its own native splash, so the HTML splash is skipped there.
    if (boot.platform !== "desktop") {
      setSplash(false);
      return;
    }
    const wait = Math.max(0, MIN_SPLASH_MS - (Date.now() - startedAt.current));
    const timer = window.setTimeout(() => setSplash(false), wait);
    return () => window.clearTimeout(timer);
  }, [boot]);

  if (!boot) return <div className="mf-boot" />;
  if (boot.platform === "desktop" && splash) {
    return <Splash ready onDone={() => setSplash(false)} />;
  }
  return <Shell platform={boot.platform} initial={boot} />;
}
