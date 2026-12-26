import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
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

type AutoFindItem = {
  title: string;
  series_key: string;
  ok: boolean;
  provider: string | null;
  matched_title: string | null;
  message: string | null;
};
type AutoFindReport = {
  remaining: number;
  attempted: number;
  matched: number;
  failed: number;
  skipped: number;
  message: string | null;
  results: AutoFindItem[];
};
type AutoFindProgress = { title: string; done: number; total: number; ok: boolean; message: string | null };

/// Automatic metadata search for titles that have no match yet. Anime uses
/// AniList (no key). Movies and live-action series use the saved TMDB key.
/// Existing matches and files are never changed; only missing metadata is filled.
export function AutoFindPanel() {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);
  const [progress, setProgress] = useState<AutoFindProgress | null>(null);
  const [results, setResults] = useState<AutoFindItem[]>([]);

  useEffect(() => {
    let stop: (() => void) | undefined;
    void listen<AutoFindProgress>("autofind-progress", (event) => setProgress(event.payload)).then((un) => {
      stop = un;
    });
    return () => stop?.();
  }, []);

  async function run() {
    setBusy(true);
    setMessage(null);
    setProgress(null);
    setResults([]);
    try {
      const report = await invoke<AutoFindReport>("metadata_autofind", { limit: 12, force: true });
      setResults(report.results);
      setMessage(
        report.message ??
          `Auto-find finished: ${report.matched} matched, ${report.failed} not found, ${report.remaining} titles still need metadata.`
      );
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <h3 className="text-sm font-semibold text-[var(--mf-text)]">Auto-find metadata</h3>
      <p className="mt-1 text-xs leading-relaxed text-[var(--mf-text-3)]">
        Searches for matches for every movie and series that still has no poster or title.
        Anime uses AniList and needs no key. Movies and live-action series use your TMDB key.
        The app also tries this by itself in the background when a title is added. If a title
        is not found, search for it by hand from its Info panel.
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={() => void run()}
          disabled={busy}
          title="Search for matches for titles that have no metadata yet"
          className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
        >
          {busy ? "Finding metadata…" : "Auto-find metadata"}
        </button>
        {progress && busy && (
          <span className="font-mono text-[11px] text-[var(--mf-text-3)]">
            {progress.done} of {progress.total} · {progress.title}
          </span>
        )}
      </div>
      {message && <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{message}</p>}
      {results.length > 0 && (
        <ul className="mt-2 max-h-56 space-y-1 overflow-auto">
          {results.map((r) => (
            <li
              key={r.series_key}
              className="flex items-center gap-2 rounded-lg border border-[var(--mf-line)] bg-[var(--mf-panel-2)] px-3 py-1.5 text-[11px]"
            >
              <span className={r.ok ? "text-emerald-400" : "text-amber-300"}>{r.ok ? "✓" : "—"}</span>
              <span className="min-w-0 flex-1 truncate text-[var(--mf-text-2)]">{r.title}</span>
              <span className="min-w-0 max-w-[55%] truncate text-right text-[var(--mf-text-4)]" title={r.message ?? r.matched_title ?? ""}>
                {r.ok ? (r.matched_title ?? "Matched") : (r.message ?? "Not found")}
              </span>
            </li>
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
  sha256: string | null;
  size: number | null;
  checksums_url: string | null;
  android_url: string | null;
  android_name: string | null;
  android_sha256: string | null;
};

export type StagedUpdate = {
  version: string;
  archive: string;
  sha256: string;
  bytes: number;
  root: string;
  exe: string;
  files: number;
  install_dir: string;
};

/// Version the user chose to be reminded about later ("Later" in the popup).
const LATER_KEY = "mf.updateLater";

export function rememberUpdateLater(info: UpdateInfo) {
  try {
    window.localStorage.setItem(LATER_KEY, info.latest);
  } catch { /* storage may be unavailable */ }
}

export function isUpdatePostponed(info: UpdateInfo): boolean {
  try {
    return window.localStorage.getItem(LATER_KEY) === info.latest;
  } catch {
    return false;
  }
}

/// Opens a release link in the default browser.
function openRelease(url: string) {
  return invoke("update_open_url", { url }).catch(() => {});
}

type UpdateStage = "idle" | "downloading" | "installing" | "opening";

/// Runs the update: on Windows the zip is downloaded, verified and staged,
/// then a helper swaps it in after the app closes. On Android the APK link is
/// opened in the browser so the system installer asks the user.
function useUpdateRunner(android: boolean) {
  const [stage, setStage] = useState<UpdateStage>("idle");
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const busy = stage !== "idle";

  async function updateNow(info: UpdateInfo) {
    if (busy) return;
    setError(null);
    setMessage(null);
    if (android) {
      const link = info.android_url ?? info.url;
      if (!link) {
        setError("This release has no Android download. Use View Changes to open the release page.");
        return;
      }
      setStage("opening");
      try {
        await invoke("update_open_url", { url: link });
        setMessage(
          "Opened the download in your browser. When the APK finishes downloading, tap it and confirm the install. Your library and settings stay on this device."
        );
      } catch (e) {
        setError(String(e));
      } finally {
        setStage("idle");
      }
      return;
    }
    if (!info.download_url || !info.download_name) {
      setError("This release has no Windows download. Use View Changes to open the release page.");
      return;
    }
    try {
      setStage("downloading");
      setMessage("Downloading the update from GitHub…");
      const staged = await invoke<StagedUpdate>("update_download", {
        request: {
          version: info.latest,
          url: info.download_url,
          name: info.download_name,
          sha256: info.sha256,
          checksums_url: info.checksums_url,
        },
      });
      setMessage(
        `Downloaded ${(staged.bytes / (1024 * 1024)).toFixed(1)} MB and verified its SHA-256. Installing and restarting…`
      );
      setStage("installing");
      await invoke("update_install", {
        request: { version: info.latest, root: staged.root, exe: staged.exe },
      });
      setMessage("Closing to finish the update. MoonFros Player will open again on the new version.");
    } catch (e) {
      setError(String(e));
      setStage("idle");
    }
  }

  return { stage, busy, message, error, updateNow, setMessage };
}

/// App update check in Settings. All checks are manual here; the app also
/// checks quietly at start and every few hours and shows a popup.
export function UpdatePanel({ android = false }: { android?: boolean }) {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [checking, setChecking] = useState(false);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [result, setResult] = useState<UpdateInfo | null>(null);
  const runner = useUpdateRunner(android);

  useEffect(() => {
    invoke<UpdateStatus>("update_status").then(setStatus).catch(() => {});
  }, []);

  async function checkNow() {
    setChecking(true);
    setCheckError(null);
    setResult(null);
    try {
      const info = await invoke<UpdateInfo>("update_check");
      setResult(info);
      setStatus({ current: info.current, repo: status?.repo ?? "MoonFros/MoonFros-Player" });
    } catch (e) {
      setCheckError(String(e));
    } finally {
      setChecking(false);
    }
  }

  const version = status?.current ?? "…";
  const repo = status?.repo ?? "MoonFros/MoonFros-Player";
  const link = result ? result.url ?? result.download_url : null;
  return (
    <section className="rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel)] p-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <h3 className="text-sm font-semibold text-[var(--mf-text)]">App updates</h3>
        <span className="rounded-md border border-[var(--mf-line-2)] px-2 py-0.5 font-mono text-[11px] text-[var(--mf-text-2)]">
          version {version}
        </span>
      </div>
      <p className="mt-1 text-xs leading-relaxed text-[var(--mf-text-3)]">
        Checks GitHub (<span className="font-mono">{repo}</span>) for a newer release, including at
        start and every few hours. {android
          ? "Updates open the APK download in your browser so Android can install it with your confirmation."
          : "Updates are downloaded from GitHub, checked against the published SHA-256, and installed after the app restarts. Your library, watch progress and settings are kept."}
      </p>
      <div className="mt-3 flex flex-wrap items-center gap-2">
        <button
          onClick={() => void checkNow()}
          disabled={checking || runner.busy}
          title="Ask GitHub for a newer release"
          className="rounded-lg bg-[var(--mf-accent)] px-3 py-2 text-xs font-medium text-[var(--mf-accent-ink)] transition hover:bg-[var(--mf-accent-2)] disabled:cursor-not-allowed disabled:opacity-40"
        >
          {checking ? "Checking…" : "Check for updates"}
        </button>
        {result?.available && (
          <button
            onClick={() => void runner.updateNow(result)}
            disabled={runner.busy}
            title={android ? "Open the APK download in the browser" : "Download, verify and install this update"}
            className="rounded-lg border border-[var(--mf-accent)]/60 px-3 py-2 text-xs text-[var(--mf-accent)] transition hover:bg-[var(--mf-hover)] disabled:cursor-not-allowed disabled:opacity-40"
          >
            {runner.stage === "downloading"
              ? "Downloading…"
              : runner.stage === "installing" || runner.stage === "opening"
                ? "Preparing…"
                : "Update Now"}
          </button>
        )}
        {link && result?.available && (
          <button
            onClick={() => void openRelease(link)}
            className="rounded-lg border border-[var(--mf-line-2)] px-3 py-2 text-xs text-[var(--mf-text-2)] transition hover:bg-[var(--mf-hover)]"
          >
            View Changes
          </button>
        )}
      </div>
      {checkError && <p className="mt-2 break-all text-xs text-amber-300">{checkError}</p>}
      {runner.error && <p className="mt-2 break-all text-xs text-amber-300">{runner.error}</p>}
      {runner.message && <p className="mt-2 break-all text-xs text-[var(--mf-text-3)]">{runner.message}</p>}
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
          {result.available && (result.download_name || result.android_name) && (
            <p className="font-mono text-[10px] text-[var(--mf-text-4)]">
              {[result.download_name, result.android_name].filter(Boolean).join(" · ")}
              {result.sha256 ? ` · SHA-256 ${result.sha256.slice(0, 16)}…` : ""}
            </p>
          )}
        </div>
      )}
    </section>
  );
}

/// Popup shown when a newer release is on GitHub. Lists the real release notes
/// and offers Update Now, Later (remembers this version) and View Changes.
export function UpdatePopup({
  info,
  android = false,
  onClose,
}: {
  info: UpdateInfo;
  android?: boolean;
  onClose: () => void;
}) {
  const runner = useUpdateRunner(android);
  const viewChanges = info.url ?? info.download_url;
  return (
    <div className="mf-modal-backdrop" onClick={() => { if (!runner.busy) onClose(); }}>
      <div className="mf-modal mf-update-popup" role="dialog" aria-label="App update" onClick={(e) => e.stopPropagation()}>
        <div className="flex items-start justify-between gap-3">
          <div>
            <div className="mf-eyebrow"><Icon name="spark" size={13} /> App update</div>
            <h3 className="mt-1.5 text-lg font-bold text-[var(--mf-text)]">MoonFros Player {info.latest} is out</h3>
            <p className="mt-1 text-xs text-[var(--mf-text-3)]">You have version {info.current}.</p>
          </div>
          <button className="mf-round" title="Close" disabled={runner.busy} onClick={onClose}><Icon name="close" size={15} /></button>
        </div>
        <div className="mt-4 rounded-xl border border-[var(--mf-line)] bg-[var(--mf-panel-2)] p-3">
          <div className="text-[10px] font-semibold uppercase tracking-[0.14em] text-[var(--mf-text-4)]">What is new</div>
          {info.changes.length > 0 ? (
            <ul className="mf-update-changes mt-2">
              {info.changes.map((c) => <li key={c}>{c}</li>)}
            </ul>
          ) : (
            <p className="mt-2 text-xs text-[var(--mf-text-3)]">
              {info.notes || "This release has no written notes. Open View Changes to read it on GitHub."}
            </p>
          )}
        </div>
        {runner.error && (
          <p className="mt-3 break-words rounded-lg border border-amber-400/50 bg-amber-500/10 px-3 py-2 text-xs text-amber-200">
            {runner.error}
          </p>
        )}
        {runner.message && (
          <p role="status" className="mt-3 break-words rounded-lg border border-[var(--mf-line)] px-3 py-2 text-xs text-[var(--mf-text-2)]">
            {runner.message}
          </p>
        )}
        <div className="mt-4 flex flex-wrap items-center justify-end gap-2">
          {viewChanges && (
            <button
              className="mf-btn-icon"
              disabled={runner.busy}
              onClick={() => void openRelease(viewChanges)}
              title="Read the full release notes on GitHub"
            >
              View Changes
            </button>
          )}
          <button
            className="mf-btn-icon"
            disabled={runner.busy}
            onClick={() => { rememberUpdateLater(info); onClose(); }}
            title="Skip this version until the next release"
          >
            Later
          </button>
          <button
            className="mf-btn-primary"
            disabled={runner.busy}
            onClick={() => void runner.updateNow(info)}
            title={android ? "Open the APK download in the browser" : "Download, verify and install this update"}
          >
            {runner.stage === "downloading"
              ? "Downloading…"
              : runner.stage === "installing" || runner.stage === "opening"
                ? "Preparing…"
                : "Update Now"}
          </button>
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
