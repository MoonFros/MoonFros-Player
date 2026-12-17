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
  const poster = useArtwork(meta?.poster_url ?? null);
  const item = entries.find((e) => e.path === path);

  const load = async () => {
    try {
      setEntries((await invoke<{ entries: LibEntry[] }>("library_overview")).entries);
    } catch {
      /* keep whatever we already have */
    }
  };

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
      setMetaBusy(true);
      try {
        setMeta(
          await invoke<MetadataResult>("metadata_fetch", {
            path,
            query: null,
            year: null,
            provider: null,
          })
        );
      } catch (e) {
        setMetaError(String(e));
      } finally {
        setMetaBusy(false);
      }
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
      };
      await invoke(scope === "item" ? "metadata_apply_item" : "metadata_apply", { path, ...payload });
      setMeta(result);
      setMetaResults([]);
      setMetaError(null);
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

  return (
    <div className="mf-modal-backdrop" onClick={onClose}>
      <div className="mf-modal max-w-2xl p-5" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-start gap-2">
          <h2 className="text-base font-semibold text-[var(--mf-text)]">{meta?.title ?? "Metadata"}</h2>
          <button onClick={onClose} className="mf-btn-icon ml-auto">Close</button>
        </div>
        {metaBusy && <p className="mf-subtle mt-3">Fetching metadata…</p>}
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
                      {[r.year, r.provider, `${Math.round(r.score * 100)}% match`].filter(Boolean).join(" · ")}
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
        {metaError && <p className="mt-3 text-xs text-red-400">{metaError}</p>}
        {meta && (
          <div className="mt-3 flex gap-4">
            {poster && <img src={poster} alt="" className="h-56 w-40 shrink-0 rounded-lg object-cover" referrerPolicy="no-referrer" />}
            <div className="min-w-0 flex-1">
              <div className="font-mono text-[11px] text-[var(--mf-text-3)]">
                {meta.provider} · {meta.year ?? "?"} · score {(meta.score * 100).toFixed(0)}%
              </div>
              <p className="mt-2 whitespace-pre-line text-xs leading-relaxed text-[var(--mf-text-3)]">{meta.overview || "No overview."}</p>
              <p className="mt-3 truncate font-mono text-[10px] text-[var(--mf-text-4)]">{path}</p>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
