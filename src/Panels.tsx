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

export type UpdateStatus = { current: string; repo: string };
export type UpdateInfo = {
  current: string;
  latest: string;
  available: boolean;
  url: string | null;
  notes: string | null;
  changes: string[];
  download_url: string | null;
  download_name: string | null;
};

/// Opens a release link in the default browser.
function openRelease(url: string) {
  return invoke("update_open_url", { url }).catch(() => {});
}

/// App update check. The app asks GitHub for the newest release of
/// MoonFros/MoonFros-Player. The check only reports; it opens the zip link.
export function UpdatePanel() {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [result, setResult] = useState<UpdateInfo | null>(null);

  useEffect(() => {
    invoke<UpdateStatus>("update_status").then(setStatus).catch(() => {});
  }, []);

  async function checkNow() {
    setBusy(true);
    setMessage(null);
    setResult(null);
    try {
      const info = await invoke<UpdateInfo>("update_check");
      setResult(info);
      setStatus({ current: info.current, repo: status?.repo ?? "MoonFros/MoonFros-Player" });
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  }

  const version = status?.current ?? "…";
  const repo = status?.repo ?? "MoonFros/MoonFros-Player";
  const link = result ? result.download_url ?? result.url : null;
  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">App updates</h3>
        <span className="rounded-md border border-[var(--mf-line-2)] px-2 py-0.5 font-mono text-[11px] text-[var(--mf-text-2)]">
          version {version}
        </span>
      </div>
      <p className="mt-1 text-xs leading-relaxed text-[var(--mf-text-3)]">
        Checks GitHub (<span className="font-mono">{repo}</span>) for a newer release.
        The app opens the download page in your browser; it does not install anything by itself.
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={() => void checkNow()}
          disabled={busy}
          title="Ask GitHub for a newer release"
          className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
        >
          {busy ? "Checking…" : "Check for updates"}
        </button>
        {link && result?.available && (
          <button
            onClick={() => void openRelease(link)}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
          >
            {result.download_url ? "Download ZIP" : "Open release page"}
          </button>
        )}
      </div>
      {message && <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{message}</p>}
      {result && (
        <div className="mt-2 space-y-1 text-xs text-[var(--mf-text-2)]">
          {result.available ? (
            <p>
              A newer version is available: <span className="font-semibold text-[var(--mf-text)]">{result.latest}</span>. You have {result.current}.
            </p>
          ) : (
            <p>You are up to date. The newest version is {result.latest}; you have {result.current}.</p>
          )}
          {result.available && result.changes.length > 0 && (
            <ul className="mf-update-changes">
              {result.changes.map((c) => <li key={c}>{c}</li>)}
            </ul>
          )}
          {result.available && result.changes.length === 0 && result.notes && (
            <p className="text-[11px] text-[var(--mf-text-3)]">{result.notes}</p>
          )}
          {result.available && result.download_name && (
            <p className="font-mono text-[10px] text-[var(--mf-text-4)]">{result.download_name}</p>
          )}
        </div>
      )}
    </section>
  );
}

/// Popup shown at start when a newer release is on GitHub. It lists the changes
/// in that release and offers the zip download.
export function UpdatePopup({ info, onClose }: { info: UpdateInfo; onClose: () => void }) {
  const link = info.download_url ?? info.url;
  return (
    <div className="mf-modal-backdrop" onClick={onClose}>
      <div className="mf-modal mf-update-popup" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-start justify-between gap-3">
          <div>
            <div className="mf-eyebrow"><Icon name="spark" size={13} /> App update</div>
            <h3 className="mt-1.5 text-lg font-bold text-[var(--mf-text)]">MoonFros Player {info.latest} is out</h3>
            <p className="mt-1 text-xs text-[var(--mf-text-3)]">You have version {info.current}.</p>
          </div>
          <button className="mf-round" title="Close" onClick={onClose}><Icon name="close" size={15} /></button>
        </div>
        <div className="mt-4 rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel-2)] p-3">
          <div className="text-[10px] font-semibold uppercase tracking-[0.14em] text-[var(--mf-text-4)]">What is new</div>
          {info.changes.length > 0 ? (
            <ul className="mf-update-changes mt-2">
              {info.changes.map((c) => <li key={c}>{c}</li>)}
            </ul>
          ) : (
            <p className="mt-2 text-xs text-[var(--mf-text-3)]">
              {info.notes || "Bug fixes and small improvements."}
            </p>
          )}
        </div>
        <div className="mt-4 flex flex-wrap items-center justify-end gap-2">
          {link && (
            <button
              className="mf-btn-primary"
              onClick={() => void openRelease(link)}
            >
              {info.download_url ? "Download zip" : "Open release page"}
            </button>
          )}
          <button className="mf-btn-icon" onClick={onClose}>Later</button>
        </div>
      </div>
    </div>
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
