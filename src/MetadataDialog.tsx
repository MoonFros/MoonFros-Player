import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { artwork, useArtwork } from "./artwork";
import { Icon } from "./ui";

type MetadataResult = {
  provider: string;
  provider_id: string;
  title: string;
  year: number | null;
  overview: string;
  poster_url: string | null;
  backdrop_url: string | null;
  score: number;
  query: string;
  media_type: string | null;
  details_status: "ok" | "partial" | "unavailable" | "skipped" | string;
  details_error: string | null;
  details: TitleDetails | null;
};

type CastMember = {
  name: string;
  character: string | null;
  photo: string | null;
};

type SeasonInfo = {
  season_number: number;
  name: string;
  episode_count: number;
  air_date: string | null;
  poster_path: string | null;
  overview: string | null;
};

type TitleDetails = {
  genres: string[];
  keywords: string[];
  cast: string[];
  cast_details: CastMember[];
  tagline: string | null;
  original_title: string | null;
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
  season_list: SeasonInfo[];
};

type LibEntry = {
  id: number;
  path: string;
  title: string;
  kind: string;
  meta_title: string | null;
  meta_year: number | null;
  meta_provider: string | null;
  rating: number | null;
  in_list: boolean;
  has_override: boolean;
  series_key: string;
};

function seasonLabel(s: SeasonInfo): string {
  if (s.season_number === 0) return s.name || "Specials";
  const named = s.name && !/^season\s+\d+$/i.test(s.name.trim());
  return named ? `${s.name}` : `Season ${s.season_number}`;
}

/** Rating, cast and crew, facts and season data fetched with the match. */
function DetailsBody({ details, provider }: { details: TitleDetails; provider: string }) {
  const facts: [string, string][] = [];
  const add = (label: string, value: string | number | null | undefined) => {
    if (value !== null && value !== undefined && String(value).trim() !== "") {
      facts.push([label, String(value)]);
    }
  };
  add("Status", details.status);
  add("Runtime", details.runtime ? `${details.runtime} min` : null);
  add("Rated", details.content_rating);
  add("Network", details.network);
  add("Studio", details.studios.slice(0, 2).join(", "));
  add("Country", details.country);
  add("Language", details.language);
  add("First aired", details.first_air_date);
  add("Seasons", details.seasons);
  add("Episodes", details.episodes);
  add("Format", details.anime_format);
  add("Original title", details.original_title);

  return (
    <div className="mt-3 space-y-3">
      {(details.rating !== null || details.genres.length > 0) && (
        <div className="flex flex-wrap items-center gap-1.5">
          {details.rating !== null && (
            <span
              className="rounded-md border border-amber-400/40 bg-amber-400/10 px-2 py-0.5 text-[11px] font-semibold text-amber-300"
              title={provider === "anilist" ? "AniList average score" : "TMDB user rating"}
            >
              ★ {details.rating.toFixed(1)} / 10
            </span>
          )}
          {details.genres.map((g) => (
            <span key={g} className="rounded-md border border-[var(--mf-line)] px-2 py-0.5 text-[10px] text-[var(--mf-text-2)]">
              {g}
            </span>
          ))}
        </div>
      )}

      {details.tagline && (
        <p className="text-[11px] italic text-[var(--mf-text-3)]">“{details.tagline}”</p>
      )}

      {facts.length > 0 && (
        <dl className="grid grid-cols-2 gap-x-4 gap-y-1 text-[11px] sm:grid-cols-3">
          {facts.map(([label, value]) => (
            <div key={label} className="min-w-0">
              <dt className="text-[9px] font-semibold uppercase tracking-wide text-[var(--mf-text-4)]">{label}</dt>
              <dd className="truncate text-[var(--mf-text-2)]" title={value}>{value}</dd>
            </div>
          ))}
        </dl>
      )}

      {(details.directors.length > 0 || details.writers.length > 0) && (
        <div className="grid gap-1 text-[11px] sm:grid-cols-2">
          {details.directors.length > 0 && (
            <div>
              <span className="text-[9px] font-semibold uppercase tracking-wide text-[var(--mf-text-4)]">Directed by </span>
              <span className="text-[var(--mf-text-2)]">{details.directors.join(", ")}</span>
            </div>
          )}
          {details.writers.length > 0 && (
            <div>
              <span className="text-[9px] font-semibold uppercase tracking-wide text-[var(--mf-text-4)]">Written by </span>
              <span className="text-[var(--mf-text-2)]">{details.writers.join(", ")}</span>
            </div>
          )}
        </div>
      )}

      {(details.cast_details.length > 0 || details.cast.length > 0) && (
        <div>
          <div className="mb-1.5 text-[9px] font-semibold uppercase tracking-wide text-[var(--mf-text-4)]">Cast</div>
          <div className="flex flex-wrap gap-1.5">
            {details.cast_details.length > 0
              ? details.cast_details.map((m) => {
                  const photo = m.photo ? artwork(m.photo) ?? m.photo : null;
                  return (
                    <span
                      key={m.name}
                      className="flex items-center gap-1.5 rounded-full border border-[var(--mf-line)] bg-[var(--mf-panel)] py-0.5 pl-0.5 pr-2.5 text-[11px]"
                    >
                      {photo ? (
                        <img src={photo} alt="" className="h-6 w-6 rounded-full object-cover" referrerPolicy="no-referrer" />
                      ) : (
                        <span className="flex h-6 w-6 items-center justify-center rounded-full bg-[var(--mf-hover)] text-[9px] font-semibold text-[var(--mf-text-3)]">
                          {m.name.slice(0, 1)}
                        </span>
                      )}
                      <span className="text-[var(--mf-text-2)]">{m.name}</span>
                      {m.character && <span className="text-[10px] text-[var(--mf-text-4)]">· {m.character}</span>}
                    </span>
                  );
                })
              : details.cast.map((name) => (
                  <span key={name} className="rounded-full border border-[var(--mf-line)] px-2 py-0.5 text-[11px] text-[var(--mf-text-2)]">
                    {name}
                  </span>
                ))}
          </div>
        </div>
      )}

      {details.season_list.length > 0 && (
        <div>
          <div className="mb-1.5 text-[9px] font-semibold uppercase tracking-wide text-[var(--mf-text-4)]">
            Seasons ({details.season_list.length})
          </div>
          <ul className="max-h-56 space-y-1 overflow-auto pr-1">
            {details.season_list.map((s) => {
              const poster = s.poster_path ? artwork(s.poster_path) ?? s.poster_path : null;
              return (
                <li
                  key={`${s.season_number}-${s.name}`}
                  className="flex items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] px-2 py-1.5"
                >
                  <div className="h-12 w-8 shrink-0 overflow-hidden rounded bg-[var(--mf-hover)]">
                    {poster && <img src={poster} alt="" className="h-full w-full object-cover" referrerPolicy="no-referrer" />}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-[11px] font-medium text-[var(--mf-text)]">{seasonLabel(s)}</div>
                    <div className="text-[10px] text-[var(--mf-text-4)]">
                      {[
                        s.episode_count > 0 ? `${s.episode_count} episode${s.episode_count === 1 ? "" : "s"}` : null,
                        s.air_date,
                      ]
                        .filter(Boolean)
                        .join(" · ") || "No episode data"}
                    </div>
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}

      {details.keywords.length > 0 && (
        <div className="flex flex-wrap gap-1">
          {details.keywords.slice(0, 8).map((k) => (
            <span key={k} className="rounded border border-[var(--mf-line)] px-1.5 py-0.5 text-[9px] text-[var(--mf-text-4)]">
              {k}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

/** The Info panel, available from every screen, not only the Library. */
export function MetadataDialog({
  path,
  onClose,
  onChanged,
}: {
  path: string;
  onClose: () => void;
  onChanged?: () => void;
}) {
  const [entries, setEntries] = useState<LibEntry[]>([]);
  const [metaQuery, setMetaQuery] = useState("");
  const [metaYear, setMetaYear] = useState("");
  const [metaProvider, setMetaProvider] = useState<"auto" | "tmdb" | "anilist">("auto");
  const [metaResults, setMetaResults] = useState<MetadataResult[]>([]);
  const [metaResultsError, setMetaResultsError] = useState<string | null>(null);
  const [metaSearchBusy, setMetaSearchBusy] = useState(false);
  const [meta, setMeta] = useState<MetadataResult | null>(null);
  const [metaError, setMetaError] = useState<string | null>(null);
  const [metaBusy, setMetaBusy] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const poster = useArtwork(meta?.poster_url ?? null);
  const item = entries.find((e) => e.path === path);

  const load = async () => {
    try {
      setEntries((await invoke<{ entries: LibEntry[] }>("library_overview")).entries);
    } catch {
      /* keep whatever we already have */
    }
  };

  async function fetchMeta(refresh: boolean) {
    if (refresh) setRefreshing(true);
    else setMetaBusy(true);
    setMetaError(null);
    try {
      const result = await invoke<MetadataResult>("metadata_fetch", {
        path,
        query: null,
        year: null,
        provider: null,
        refresh,
      });
      setMeta(result);
    } catch (e) {
      // Keep the copy already on screen when a refresh fails.
      setMetaError(String(e));
    } finally {
      setMetaBusy(false);
      setRefreshing(false);
    }
  }

  useEffect(() => {
    setMeta(null);
    setMetaError(null);
    setMetaResults([]);
    setMetaResultsError(null);
    setMetaProvider("auto");
    void (async () => {
      await load();
      try {
        const view = await invoke<{ entries: LibEntry[] }>("library_overview");
        const found = view.entries.find((e) => e.path === path);
        setMetaQuery(found?.meta_title ?? found?.series_key ?? found?.title ?? "");
        setMetaYear(String(found?.meta_year ?? ""));
      } catch {
        /* defaults stay */
      }
      await fetchMeta(false);
    })();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path]);

  async function searchMetadata() {
    if (!metaQuery.trim()) return;
    setMetaSearchBusy(true);
    setMetaResultsError(null);
    setMetaResults([]);
    try {
      setMetaResults(
        await invoke<MetadataResult[]>("metadata_search", {
          path,
          query: metaQuery.trim(),
          year: metaYear.trim() ? Number(metaYear.trim()) : null,
          provider: metaProvider === "auto" ? null : metaProvider,
        })
      );
    } catch (e) {
      setMetaResultsError(String(e));
    } finally {
      setMetaSearchBusy(false);
    }
  }

  async function applyMetadata(result: MetadataResult, scope: "series" | "item") {
    setMetaSearchBusy(true);
    setMetaResultsError(null);
    try {
      const payload = {
        provider: result.provider,
        providerId: result.provider_id,
        title: result.title,
        year: result.year,
        overview: result.overview,
        posterUrl: result.poster_url,
        mediaType: result.media_type ?? null,
        refresh: false,
      };
      const applied = await invoke<MetadataResult>(
        scope === "item" ? "metadata_apply_item" : "metadata_apply",
        { path, ...payload }
      );
      setMeta(applied);
      setMetaError(null);
      setMetaResults([]);
      await load();
      onChanged?.();
    } catch (e) {
      setMetaResultsError(String(e));
    } finally {
      setMetaSearchBusy(false);
    }
  }

  async function clearItemMeta() {
    try {
      await invoke("metadata_clear_item", { path });
      setMeta(null);
      setMetaResults([]);
      await load();
      onChanged?.();
    } catch (e) {
      setMetaResultsError(String(e));
    }
  }

  async function toggleList() {
    try {
      await invoke("my_list_toggle", { path });
      await load();
      onChanged?.();
    } catch (e) {
      setMetaResultsError(String(e));
    }
  }

  async function rate(value: number) {
    try {
      await invoke("rating_set", { path, value: item?.rating === value ? 0 : value });
      await load();
      onChanged?.();
    } catch (e) {
      setMetaResultsError(String(e));
    }
  }

  const status = meta?.details_status ?? "skipped";
  const details = meta?.details ?? null;
  const hasDetails = !!details && status !== "skipped";
  const partialNote =
    status === "unavailable"
      ? "Extra details (rating, cast and seasons) could not be loaded."
      : status === "partial"
        ? meta?.details_error
          ? `Showing saved details; the latest refresh failed: ${meta.details_error}`
          : "Some details are missing (rating, cast or genres). Refresh to try again."
        : null;

  return (
    <div className="mf-modal-backdrop" onClick={onClose}>
      <div className="mf-modal max-w-2xl p-5" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-start gap-2">
          <h2 className="text-base font-semibold text-[var(--mf-text)]">{meta?.title ?? "Metadata"}</h2>
          <button onClick={onClose} className="mf-btn-icon ml-auto">Close</button>
        </div>
        {metaBusy && !meta && (
          <div className="mt-3 space-y-2" role="status" aria-live="polite">
            <p className="mf-subtle">Fetching metadata, rating, cast and episode data…</p>
            <div className="mf-skeleton h-3 w-2/3 rounded" />
            <div className="mf-skeleton h-3 w-1/2 rounded" />
          </div>
        )}
        <div className="mf-panel mt-3 !p-3">
          <div className="mf-subtle">
            <strong className="text-[var(--mf-text-2)]">Nothing found?</strong> Edit the search words —
            remove episode codes like <em>S02E04</em>, release groups and quality tags, then search again.
          </div>
          <div className="mt-2 flex flex-wrap gap-2">
            <input
              value={metaQuery}
              onChange={(e) => setMetaQuery(e.target.value)}
              onKeyDown={(e) => { if (e.key === "Enter") void searchMetadata(); }}
              title="Editable search title"
              placeholder="Search title, e.g. The Matrix"
              className="mf-input min-w-0 flex-1"
            />
            <input
              value={metaYear}
              onChange={(e) => setMetaYear(e.target.value.replace(/\D/g, "").slice(0, 4))}
              onKeyDown={(e) => { if (e.key === "Enter") void searchMetadata(); }}
              title="Release year (optional)"
              placeholder="Year"
              className="mf-input w-20"
            />
            <select
              value={metaProvider}
              onChange={(e) => setMetaProvider(e.target.value as "auto" | "tmdb" | "anilist")}
              title="Metadata source"
              className="mf-select"
            >
              <option value="auto">Auto source</option>
              <option value="tmdb">TMDB</option>
              <option value="anilist">AniList</option>
            </select>
            <button onClick={() => void searchMetadata()} disabled={metaSearchBusy || !metaQuery.trim()} className="mf-btn-primary">
              <Icon name="search" size={14} /> {metaSearchBusy ? "Searching…" : "Search"}
            </button>
          </div>
          {metaResultsError && <p className="mt-2 text-[11px] text-red-400">{metaResultsError}</p>}
          {metaResults.length > 0 && (
            <ul className="mt-2 max-h-64 space-y-1 overflow-auto">
              {metaResults.map((r) => (
                <li key={`${r.provider}-${r.provider_id}`} className="flex items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel)] p-2">
                  <div className="h-14 w-10 shrink-0 overflow-hidden rounded bg-[var(--mf-hover)]">
                    {r.poster_url && <img src={artwork(r.poster_url) ?? undefined} alt="" className="h-full w-full object-cover" referrerPolicy="no-referrer" />}
                  </div>
                  <div className="min-w-0 flex-1">
                    <div className="truncate text-xs text-[var(--mf-text)]">{r.title}</div>
                    <div className="text-[10px] text-[var(--mf-text-4)]">
                      {[r.year, r.provider, r.media_type === "tv" ? "series" : r.media_type, `${Math.round(r.score * 100)}% match`].filter(Boolean).join(" · ")}
                    </div>
                  </div>
                  <div className="flex shrink-0 flex-col gap-1">
                    <button onClick={() => void applyMetadata(r, "series")} title="Apply to the whole series folder" className="rounded-md border border-[var(--mf-accent)]/60 px-2 py-1 text-[11px] text-[var(--mf-accent)]">Use for series</button>
                    <button onClick={() => void applyMetadata(r, "item")} title="Change only this file and treat it as its own movie" className="rounded-md border border-[var(--mf-line-2)] px-2 py-1 text-[11px] text-[var(--mf-text-2)]">This file only</button>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
        {item && (
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <button onClick={() => void toggleList()} className="mf-btn-icon">{item.in_list ? "In my list ✓" : "Add to my list"}</button>
            <button onClick={() => void rate(1)} title="Thumbs up" className="mf-btn-icon">{item.rating === 1 ? "👍✓" : "👍"}</button>
            <button onClick={() => void rate(-1)} title="Thumbs down" className="mf-btn-icon">{item.rating === -1 ? "👎✓" : "👎"}</button>
            {item.has_override && (
              <button onClick={() => void clearItemMeta()} className="mf-btn-icon !border-[var(--mf-accent)]/60 !text-[var(--mf-accent)]">Clear item metadata</button>
            )}
          </div>
        )}

        {metaError && (
          <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-red-400/35 bg-red-400/10 px-3 py-2 text-[11px] text-red-300" role="alert">
            <span className="min-w-0 flex-1">
              Could not fetch metadata. {metaError}
              {meta ? " The saved copy is shown below." : ""}
            </span>
            <button onClick={() => void fetchMeta(false)} disabled={metaBusy} className="mf-btn-icon px-2 py-1 text-[10px]">
              {metaBusy ? "Trying…" : "Try again"}
            </button>
          </div>
        )}

        {meta && (
          <div className="mt-3">
            <div className="flex gap-4">
              {poster && <img src={poster} alt="" className="h-56 w-40 shrink-0 rounded-lg object-cover" referrerPolicy="no-referrer" />}
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-2 font-mono text-[11px] text-[var(--mf-text-3)]">
                  <span>
                    {meta.provider} · {meta.year ?? "?"} · {meta.media_type === "tv" || meta.media_type === "anime" ? `${meta.media_type} · ` : ""}score {(meta.score * 100).toFixed(0)}%
                  </span>
                  <button
                    onClick={() => void fetchMeta(true)}
                    disabled={refreshing}
                    title="Ask the provider for the full set again (basic info, rating, cast and episodes)"
                    className="mf-btn-icon ml-auto px-2 py-0.5 text-[10px]"
                  >
                    {refreshing ? "Refreshing…" : "Refresh details"}
                  </button>
                </div>
                <p className="mt-2 whitespace-pre-line text-xs leading-relaxed text-[var(--mf-text-3)]">{meta.overview || "No overview."}</p>
                <p className="mt-3 truncate font-mono text-[10px] text-[var(--mf-text-4)]">{path}</p>
              </div>
            </div>

            {refreshing && (
              <p className="mt-2 text-[10px] text-[var(--mf-text-4)]" role="status">Refreshing the full set…</p>
            )}

            {metaBusy && !details && !partialNote && (
              <div className="mt-3 space-y-2" role="status" aria-live="polite">
                <p className="mf-subtle">Fetching rating, cast and episode data…</p>
                <div className="mf-skeleton h-3 w-1/2 rounded" />
                <div className="mf-skeleton h-3 w-2/5 rounded" />
              </div>
            )}

            {partialNote && (
              <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-amber-400/35 bg-amber-400/10 px-3 py-2 text-[11px] text-amber-200" role="status">
                <span className="min-w-0 flex-1">
                  {partialNote}
                  {status === "unavailable" && meta.details_error ? ` ${meta.details_error}` : ""}
                </span>
                <button
                  onClick={() => void fetchMeta(true)}
                  disabled={refreshing}
                  className="mf-btn-icon px-2 py-1 text-[10px]"
                >
                  {refreshing ? "Refreshing…" : "Refresh"}
                </button>
              </div>
            )}

            {hasDetails && details && !metaBusy && <DetailsBody details={details} provider={meta.provider} />}
          </div>
        )}
      </div>
    </div>
  );
}
