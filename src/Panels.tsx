import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Icon } from "./ui";

type EnrichStatus = { total: number; enriched: number; pending: number };
type EnrichReport = {
  processed: number;
  succeeded: number;
  failed: string[];
  remaining: number;
  total: number;
};

/// Metadata enrichment for Settings: fills genres, cast, crew, studios,
/// keywords, ratings and episode counts for titles that already have a match.
/// It never changes provider ids, titles, posters or watch data.
export function EnrichPanel() {
  const [status, setStatus] = useState<EnrichStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [failures, setFailures] = useState<string[]>([]);

  const refreshStatus = async () => {
    try {
      setStatus(await invoke<EnrichStatus>("metadata_enrich_status"));
    } catch {
      /* the panel keeps its last numbers */
    }
  };

  useEffect(() => {
    void refreshStatus();
  }, []);

  async function run(all: boolean) {
    setBusy(true);
    setMessage(null);
    setFailures([]);
    let updated = 0;
    let lastProblem: string | null = null;
    try {
      if (all) {
        await invoke<number>("metadata_enrich_reset");
      }
      // Batch loop: stop when nothing is left or a whole batch changed nothing,
      // so a dead network or missing key cannot spin forever.
      for (let round = 0; round < 150; round++) {
        const report = await invoke<EnrichReport>("metadata_enrich_batch", { limit: 8 });
        updated += report.succeeded;
        if (report.failed.length > 0) {
          lastProblem = report.failed[0];
          setFailures((list) => [...list, ...report.failed].slice(0, 8));
        }
        setMessage(`Updating metadata… ${updated} titles updated, ${report.remaining} still pending.`);
        await refreshStatus();
        if (report.processed === 0 || report.succeeded === 0 || report.remaining === 0) break;
      }
      await refreshStatus();
      const final = await invoke<EnrichStatus>("metadata_enrich_status");
      setStatus(final);
      setMessage(
        `Metadata updated: ${final.enriched} of ${final.total} matched titles now have genres, cast and more.` +
          (lastProblem ? ` Last problem: ${lastProblem}` : "")
      );
    } catch (e) {
      setMessage(String(e));
      await refreshStatus();
    } finally {
      setBusy(false);
    }
  }

  const pending = status?.pending ?? 0;
  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <h3 className="text-sm font-semibold text-[var(--mf-text)]">Details and recommendations</h3>
      <p className="mt-1 text-xs leading-relaxed text-[var(--mf-text-3)]">
        Adds genres, cast, crew, studios, themes and ratings to titles that already have a match.
        This powers “Because you watched”, similar titles, advanced filters and deeper Recap
        numbers. It never changes your matches, posters or watch history. Everything it brings
        is saved on this PC, so it keeps working offline.
      </p>
      <p className="mt-2 font-mono text-[11px] text-[var(--mf-text-4)]">
        {status
          ? `details saved: ${status.enriched} of ${status.total} matched titles · ${pending} pending`
          : "details saved: reading…"}
      </p>
      <div className="mt-3 flex flex-wrap gap-2">
        <button
          onClick={() => void run(false)}
          disabled={busy || pending === 0}
          title="Fetch details only for matched titles that are missing them"
          className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
        >
          {busy ? "Updating…" : pending > 0 ? `Update missing details (${pending})` : "Details are up to date"}
        </button>
        <button
          onClick={() => void run(true)}
          disabled={busy || !status || status.total === 0}
          title="Fetch fresh details for every matched title"
          className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
        >
          Refresh all details
        </button>
      </div>
      {message && <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{message}</p>}
      {failures.length > 0 && (
        <ul className="mt-2 space-y-0.5">
          {failures.map((f, i) => (
            <li key={i} className="font-mono text-[10px] text-amber-400/90">{f}</li>
          ))}
        </ul>
      )}
    </section>
  );
}

type HealthReport = {
  total_files: number;
  titles: number;
  missing: { path: string; title: string }[];
  missing_count: number;
  duplicates: { label: string; paths: string[] }[];
  duplicate_groups: number;
  unmatched: { title: string; kind: string; path: string }[];
  unmatched_count: number;
  enriched_titles: number;
  pending_enrichment: number;
};

/// Library health: missing files, duplicate episodes or movies, and titles
/// with no metadata yet. Read-only: it never deletes anything.
export function HealthPanel() {
  const [health, setHealth] = useState<HealthReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [show, setShow] = useState<"duplicates" | "unmatched" | "missing" | null>(null);

  async function load() {
    setBusy(true);
    setError(null);
    try {
      setHealth(await invoke<HealthReport>("library_health"));
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  useEffect(() => {
    void load();
  }, []);

  const pill = (value: number, label: string) => (
    <span className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-1.5 text-[11px] text-[var(--mf-text-3)]">
      <span className="text-[var(--mf-text)]">{value}</span> {label}
    </span>
  );

  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <div className="flex items-center justify-between gap-3">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">Library health</h3>
        <button className="mf-btn-icon" onClick={() => void load()} disabled={busy}>
          {busy ? "Checking…" : "Check again"}
        </button>
      </div>
      <p className="mt-1 text-xs text-[var(--mf-text-3)]">
        Finds missing files, duplicate episodes or movies, and titles that still need a match.
        It only looks; nothing is changed or deleted.
      </p>
      {error && <p className="mt-2 text-xs text-red-400">{error}</p>}
      {health && (
        <>
          <div className="mt-3 flex flex-wrap gap-2">
            {pill(health.total_files, "files")}
            {pill(health.titles, "titles")}
            {pill(health.missing_count, "missing")}
            {pill(health.duplicate_groups, "duplicate groups")}
            {pill(health.unmatched_count, "need metadata")}
            {pill(health.enriched_titles, "with details")}
          </div>
          <div className="mt-3 flex flex-wrap gap-2">
            {health.duplicate_groups > 0 && (
              <button className={`mf-chip ${show === "duplicates" ? "on" : ""}`} onClick={() => setShow(show === "duplicates" ? null : "duplicates")}>
                Duplicates ({health.duplicate_groups})
              </button>
            )}
            {health.unmatched_count > 0 && (
              <button className={`mf-chip ${show === "unmatched" ? "on" : ""}`} onClick={() => setShow(show === "unmatched" ? null : "unmatched")}>
                Needs metadata ({health.unmatched_count})
              </button>
            )}
            {health.missing_count > 0 && (
              <button className={`mf-chip ${show === "missing" ? "on" : ""}`} onClick={() => setShow(show === "missing" ? null : "missing")}>
                Missing files ({health.missing_count})
              </button>
            )}
          </div>
          {show === "duplicates" && (
            <ul className="mt-2 space-y-1.5">
              {health.duplicates.slice(0, 40).map((d) => (
                <li key={d.label} className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-2">
                  <div className="text-xs text-[var(--mf-text-2)]">{d.label}</div>
                  {d.paths.map((p) => (
                    <div key={p} className="truncate font-mono text-[10px] text-[var(--mf-text-4)]" title={p}>{p}</div>
                  ))}
                </li>
              ))}
              {health.duplicate_groups > 40 && (
                <li className="text-[11px] text-[var(--mf-text-4)]">… and {health.duplicate_groups - 40} more groups.</li>
              )}
            </ul>
          )}
          {show === "unmatched" && (
            <ul className="mt-2 space-y-1">
              {health.unmatched.slice(0, 80).map((u) => (
                <li key={`${u.kind}:${u.path}`} className="flex items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-1.5">
                  <span className="rounded border border-[var(--mf-line-2)] px-1.5 py-0.5 text-[9px] uppercase text-[var(--mf-text-4)]">{u.kind}</span>
                  <span className="min-w-0 flex-1 truncate text-xs text-[var(--mf-text-2)]">{u.title}</span>
                </li>
              ))}
              {health.unmatched_count > 80 && (
                <li className="text-[11px] text-[var(--mf-text-4)]">… and {health.unmatched_count - 80} more titles.</li>
              )}
            </ul>
          )}
          {show === "missing" && (
            <ul className="mt-2 space-y-1">
              {health.missing.slice(0, 60).map((m) => (
                <li key={m.path} className="rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-1.5">
                  <div className="text-xs text-[var(--mf-text-2)]">{m.title}</div>
                  <div className="truncate font-mono text-[10px] text-[var(--mf-text-4)]" title={m.path}>{m.path}</div>
                </li>
              ))}
              {health.missing_count > 60 && (
                <li className="text-[11px] text-[var(--mf-text-4)]">… and {health.missing_count - 60} more files.</li>
              )}
            </ul>
          )}
          {health.duplicate_groups === 0 && health.unmatched_count === 0 && health.missing_count === 0 && (
            <p className="mt-2 flex items-center gap-1.5 text-xs text-[var(--mf-text-3)]">
              <Icon name="check" size={13} /> No missing files, duplicates or unmatched titles.
            </p>
          )}
        </>
      )}
    </section>
  );
}
