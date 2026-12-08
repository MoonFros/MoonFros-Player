import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { brand } from "./brand";

type SpikeReport = {
  ok: boolean;
  summary: string;
  lines: string[];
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

export default function App() {
  const [busy, setBusy] = useState(false);
  const [report, setReport] = useState<SpikeReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [db, setDb] = useState<DbStatus | null>(null);
  const [dbError, setDbError] = useState<string | null>(null);

  useEffect(() => {
    invoke<DbStatus>("db_status")
      .then(setDb)
      .catch((e) => setDbError(String(e)));
  }, []);

  async function runSpike() {
    setBusy(true);
    setError(null);
    setReport(null);
    try {
      const result = await invoke<SpikeReport>("spike_play");
      setReport(result);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="flex h-full flex-col bg-[#07080f]">
      <header className="flex items-baseline gap-3 border-b border-white/10 px-6 py-4">
        <h1 className="text-lg font-semibold tracking-tight text-[#dfeaff]">
          {brand.name}
        </h1>
        <span className="text-xs text-white/40">{brand.maker}</span>
        <span className="ml-auto text-xs italic text-white/30">
          {brand.slogan}
        </span>
      </header>

      <main className="flex-1 space-y-4 overflow-auto px-6 py-5">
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
                <span className="text-white/30">tables </span>
                {db.tables.join(", ")}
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

        <section className="rounded-xl border border-white/10 bg-[#0e1120] p-5">
          <h2 className="text-sm font-semibold text-white/80">
            Phase 0 — libmpv embedding spike
          </h2>
          <p className="mt-1 max-w-2xl text-xs leading-relaxed text-white/45">
            Creates a native child window inside this Tauri window, hands it to
            libmpv, and plays a local MKV with hardware decoding. If video
            appears above and the log reports codec, duration and hardware
            decode state, native playback is de-risked.
          </p>

          <button
            onClick={runSpike}
            disabled={busy}
            className="mt-4 rounded-lg bg-[#7aa2ff] px-4 py-2 text-sm font-medium text-[#07080f] transition hover:bg-[#a9c4ff] disabled:cursor-not-allowed disabled:opacity-50"
          >
            {busy ? "Playing sample MKV…" : "Run playback spike"}
          </button>

          {error && (
            <pre className="mt-4 whitespace-pre-wrap rounded-lg border border-red-500/30 bg-red-950/30 p-3 text-xs text-red-300">
              {error}
            </pre>
          )}

          {report && (
            <div className="mt-4 space-y-2">
              <div
                className={
                  "text-xs font-semibold " +
                  (report.ok ? "text-emerald-400" : "text-amber-400")
                }
              >
                {report.summary}
              </div>
              <pre className="max-h-72 overflow-auto whitespace-pre-wrap rounded-lg border border-white/10 bg-black/40 p-3 font-mono text-[11px] leading-relaxed text-white/60">
                {report.lines.join("\n")}
              </pre>
            </div>
          )}
        </section>

        <p className="text-[11px] text-white/25">
          Phase 0 of 7 — foundation only. No library scanning or browsing UI yet.
        </p>
      </main>
    </div>
  );
}
