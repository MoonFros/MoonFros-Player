/// Player chrome: top context bar, bottom transport/timeline, gesture HUD,
/// end-of-episode prompt, toasts and loading/error gates. Purely presentational;
/// Player.tsx owns all state and native calls. The overlay sits above the
/// full-bleed video surface and never changes its size or position.

import { Icon, WindowControls, type IconName } from "../ui";
import { Scrubber } from "./Scrubber";
import type { PanelTab, SeriesContext } from "./Panels";
import type { PlayerSettings } from "./settings";
import {
  ASPECT_LABELS,
  speedLabel,
  type AspectMode,
  type NextEpisode,
  type OrientationInfo,
  type PlayerStatus,
} from "./types";
import { clamp, clock, episodeCode } from "./util";

export type HudState = {
  kind: "seek" | "volume" | "brightness" | "speed" | "double" | "info";
  title: string;
  detail?: string;
  value?: number;
} | null;

const HUD_ICONS: Record<string, IconName> = {
  seek: "forward",
  volume: "volume",
  brightness: "spark",
  speed: "clock",
  double: "forward",
  info: "info",
};

export type ControlsOverlayProps = {
  mobile: boolean;
  status: PlayerStatus | null;
  series: SeriesContext | null;
  queueCount: number;
  settings: PlayerSettings;
  aspect: AspectMode;
  chrome: boolean;
  fullscreen: boolean;
  pipped: boolean;
  locked: boolean;
  orientation: OrientationInfo | null;
  hud: HudState;
  note: string | null;
  error: string | null;
  trouble: string | null;
  buffering: boolean;
  next: NextEpisode | null;
  countdown: number;
  ended: boolean;
  showEndPrompt: boolean;
  position: number;
  duration: number;
  path: string;
  canPrev: boolean;
  canNext: boolean;
  onChromeActivity: () => void;
  onPreview: (position: number | null) => void;
  onCommitSeek: (position: number) => void;
  onScrubbingChange: (scrubbing: boolean) => void;
  onTogglePause: () => void;
  onSeekBy: (delta: number) => void;
  onPrevEpisode: () => void;
  onNextEpisode: () => void;
  onSetVolume: (value: number) => void;
  onSetVolumeCommit: (value: number) => void;
  onToggleMute: () => void;
  onOpenPanel: (tab: PanelTab) => void;
  onToggleFullscreen: () => void;
  onTogglePip: () => void;
  onToggleLock: () => void;
  onRotate: () => void;
  onClose: () => void;
  onPlayPath: (path: string) => void;
  onDismissEnd: () => void;
  onReplay: () => void;
  onFixVideo: () => void;
  onShowDetails: () => void;
  onRetryOpen: () => void;
};

function fileName(path: string): string {
  const clean = path.replace(/[\\/]+$/, "");
  const cut = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
  return cut >= 0 ? clean.slice(cut + 1) : clean;
}

function IconButton({
  icon,
  label,
  onClick,
  active = false,
  large = false,
  className = "",
}: {
  icon: IconName;
  label: string;
  onClick: () => void;
  active?: boolean;
  large?: boolean;
  className?: string;
}) {
  return (
    <button
      type="button"
      className={"mfp-ibtn" + (large ? " is-large" : "") + (active ? " is-active" : "") + (className ? ` ${className}` : "")}
      aria-label={label}
      title={label}
      onClick={onClick}
    >
      <Icon name={icon} size={large ? 22 : 18} />
    </button>
  );
}

export function ControlsOverlay(props: ControlsOverlayProps) {
  const {
    mobile,
    status,
    series,
    queueCount,
    settings,
    aspect,
    chrome,
    fullscreen,
    pipped,
    locked,
    orientation,
    hud,
    note,
    error,
    trouble,
    buffering,
    next,
    countdown,
    ended,
    showEndPrompt,
    position,
    duration,
    path,
    canPrev,
    canNext,
  } = props;

  const title = status?.title || fileName(path) || "Video";
  const code = status?.season != null && status.episode != null ? episodeCode(status.season, status.episode) : "";
  const quality = status?.quality ?? [];
  const tags = status ? [...new Set(status.tags)] : [];
  const badges = [...quality, ...tags].slice(0, 4);
  const speed = status?.speed ?? settings.speed;
  const muted = !!status?.muted;
  const volume = Math.round(status?.volume ?? settings.volume);
  const hasVideo = !!status && status.open;
  const paused = !!status?.paused && !ended;
  const aspectLabel = ASPECT_LABELS[aspect] ?? "Fit";
  const seriesLine = series
    ? `${series.name}${code ? ` · ${code}` : ""}${series.members.length > 1 ? ` · Episode ${series.index + 1} of ${series.members.length}` : ""}`
    : code;
  const subsOn = (status?.subtitle ?? []).some((t) => t.selected);
  const lockMode = orientation?.mode ?? (settings.mobileOrientation === "auto" ? "auto" : settings.mobileOrientation);

  return (
    <>
      {/* Loading / fatal error gate. Opaque so no page shows through the video hole. */}
      {!hasVideo && (
        <div className="mfp-gate" role="status" aria-live="polite">
          <div className="mfp-gate-card">
            {error ? (
              <>
                <span className="mfp-gate-icon is-error"><Icon name="close" size={22} /></span>
                <h2>Could not play this video</h2>
                <p className="mfp-gate-file" title={path}>{fileName(path) || path}</p>
                <p className="mfp-gate-error">{error}</p>
                <div className="mfp-gate-actions">
                  <button type="button" className="mfp-btn mfp-btn-ghost" onClick={props.onClose}>
                    Back to library
                  </button>
                  <button type="button" className="mfp-btn mfp-btn-primary" onClick={props.onRetryOpen}>
                    Try again
                  </button>
                </div>
              </>
            ) : (
              <>
                <span className="mfp-spinner is-large" aria-hidden="true" />
                <h2>Opening video…</h2>
                <p className="mfp-gate-file" title={path}>{fileName(path) || path}</p>
              </>
            )}
          </div>
        </div>
      )}

      {/* Small buffering spinner once a file is open but has no duration yet. */}
      {hasVideo && buffering && !locked && (
        <div className="mfp-buffering" role="status" aria-live="polite">
          <span className="mfp-spinner" aria-hidden="true" />
          <span>Buffering…</span>
        </div>
      )}

      {/* Subtle paused mark while the chrome is hidden. */}
      {hasVideo && paused && !chrome && !locked && !showEndPrompt && (
        <div className="mfp-paused-mark" aria-hidden="true">
          <Icon name="play" size={34} />
        </div>
      )}

      {/* Top + bottom chrome. Fades out in fullscreen / on phones when idle. */}
      {hasVideo && !locked && (
        <div
          className={"mfp-chrome" + (chrome ? " is-visible" : "")}
          onPointerDownCapture={props.onChromeActivity}
          onMouseMove={props.onChromeActivity}
        >
          <header className={"mfp-top" + (mobile ? " is-mobile" : "")} data-tauri-drag-region={!mobile && !fullscreen && !pipped ? "" : undefined}>
            <div className="mfp-top-left">
              <button
                type="button"
                className="mfp-ibtn is-large"
                aria-label="Close player"
                title="Back to library (Esc)"
                onClick={props.onClose}
              >
                <Icon name="back" size={20} />
              </button>
              <div className="mfp-titles" data-tauri-drag-region={!mobile && !fullscreen && !pipped ? "" : undefined}>
                <div className="mfp-title-row">
                  <span className="mfp-title" title={title}>{title}</span>
                  {code && <span className="mfp-code">{code}</span>}
                  {queueCount > 0 && <span className="mfp-queued">{queueCount} queued</span>}
                </div>
                <div className="mfp-sub-row">
                  {seriesLine && seriesLine !== code && <span className="mfp-series-line" title={seriesLine}>{seriesLine}</span>}
                  {badges.map((badge) => (
                    <span key={badge} className="mfp-chip">{badge}</span>
                  ))}
                </div>
              </div>
            </div>

            <div className="mfp-top-right">
              {mobile ? (
                <>
                  <IconButton
                    icon="rotate"
                    label={`Rotate (now: ${lockMode === "auto" ? "auto rotate" : lockMode})`}
                    onClick={props.onRotate}
                  />
                  <IconButton icon="lock" label="Lock screen (block accidental touches)" onClick={props.onToggleLock} />
                  <span className="mfp-speed-pill" aria-label={`Playback speed ${speedLabel(speed)}`}>{speedLabel(speed)}</span>
                </>
              ) : (
                <>
                  <div className="mfp-playback-tools" role="group" aria-label="Playback controls">
                    <IconButton
                      icon="pip"
                      label={pipped ? "Leave picture-in-picture (Esc)" : "Picture-in-picture"}
                      active={pipped}
                      onClick={props.onTogglePip}
                    />
                    <IconButton
                      icon={fullscreen ? "exitfullscreen" : "fullscreen"}
                      label={fullscreen ? "Exit full screen (F)" : "Full screen (F)"}
                      active={fullscreen}
                      onClick={props.onToggleFullscreen}
                    />
                    <span className="mfp-speed-pill" aria-label={`Playback speed ${speedLabel(speed)}`}>{speedLabel(speed)}</span>
                    {fullscreen && (
                      <IconButton
                        icon="close"
                        label="Close player (Esc)"
                        onClick={props.onClose}
                      />
                    )}
                  </div>
                  {!fullscreen && !pipped && (
                    <div className="mfp-app-controls" role="group" aria-label="Application window controls">
                      <WindowControls />
                    </div>
                  )}
                </>
              )}
            </div>
          </header>

          <div className="mfp-bottom">
            <div className="mfp-timeline">
              <span className="mfp-time" aria-label="Current time">{clock(position)}</span>
              <Scrubber
                position={position}
                duration={duration}
                buffered={status?.buffered ?? 0}
                chapters={status?.chapters ?? []}
                intro={status?.intro ?? null}
                credits={status?.credits ?? null}
                onPreview={props.onPreview}
                onCommit={props.onCommitSeek}
                onScrubbingChange={props.onScrubbingChange}
                disabled={!hasVideo || duration <= 0}
                compact={mobile}
              />
              <span className="mfp-time is-end" aria-label="Duration">{clock(duration)}</span>
            </div>

            <div className={"mfp-controls" + (mobile ? " is-mobile" : "")}>
              <div className="mfp-group mfp-group-main">
                <IconButton
                  icon="prev"
                  label={canPrev ? "Previous episode" : "No previous episode"}
                  onClick={props.onPrevEpisode}
                  className={canPrev ? "" : "is-dim"}
                />
                <IconButton icon="rewind" label="Back 10 seconds (Left / J)" onClick={() => props.onSeekBy(-10)} />
                <button
                  type="button"
                  className="mfp-play"
                  aria-label={paused ? "Play" : "Pause"}
                  title={paused ? "Play (Space)" : "Pause (Space)"}
                  onClick={props.onTogglePause}
                >
                  <Icon name={paused ? "play" : "pause"} size={mobile ? 26 : 24} />
                </button>
                <IconButton icon="forward" label="Forward 10 seconds (Right / L)" onClick={() => props.onSeekBy(10)} />
                <IconButton
                  icon="next"
                  label={canNext ? "Next episode" : "No next episode"}
                  onClick={props.onNextEpisode}
                  className={canNext ? "" : "is-dim"}
                />
              </div>

              <div className="mfp-group mfp-group-volume">
                <IconButton
                  icon={muted ? "mute" : "volume"}
                  label={muted ? "Unmute (M)" : "Mute (M)"}
                  active={muted}
                  onClick={props.onToggleMute}
                />
                {!mobile && (
                  <input
                    type="range"
                    className="mfp-range"
                    min={0}
                    max={100}
                    step={1}
                    value={clamp(volume, 0, 100)}
                    onChange={(e) => props.onSetVolume(Number(e.target.value))}
                    onPointerUp={(e) => props.onSetVolumeCommit(Number((e.target as HTMLInputElement).value))}
                    onKeyUp={(e) => props.onSetVolumeCommit(Number((e.currentTarget as HTMLInputElement).value))}
                    aria-label="Volume"
                    title={`Volume ${volume}%`}
                  />
                )}
              </div>

              <div className="mfp-group mfp-group-extra">
                <button
                  type="button"
                  className="mfp-pill"
                  title={`Playback speed ${speedLabel(speed)} — open speed menu (T cycles)`}
                  aria-label={`Playback speed ${speedLabel(speed)}`}
                  onClick={() => props.onOpenPanel("speed")}
                >
                  {speedLabel(speed)}
                </button>
                <button
                  type="button"
                  className="mfp-pill"
                  title={`Aspect ratio: ${aspectLabel} — open aspect menu`}
                  aria-label={`Aspect ratio: ${aspectLabel}`}
                  onClick={() => props.onOpenPanel("aspect")}
                >
                  {aspectLabel}
                </button>
                <IconButton
                  icon="subs"
                  label={subsOn ? "Subtitles (on) — open subtitle menu" : "Subtitles — open subtitle menu"}
                  active={subsOn}
                  onClick={() => props.onOpenPanel("subtitles")}
                />
                <IconButton icon="audio" label="Audio tracks — open audio menu" onClick={() => props.onOpenPanel("audio")} />
                <IconButton icon="episodes" label="Episodes — open episodes menu (E)" onClick={() => props.onOpenPanel("episodes")} />
                <IconButton icon="more" label="Settings and more (info, video, bookmarks)" onClick={() => props.onOpenPanel(mobile ? "info" : "advanced")} />
              </div>
            </div>
          </div>
        </div>
      )}

      {/* Screen lock: one small, obvious unlock control; system Back still works. */}
      {hasVideo && locked && (
        <button
          type="button"
          className="mfp-lock-badge"
          aria-label="Screen locked — tap to unlock"
          title="Screen locked — tap to unlock"
          onClick={props.onToggleLock}
        >
          <span className="mfp-lock-icon"><Icon name="unlock" size={17} /></span>
          <span className="mfp-lock-text">
            <strong>Screen locked</strong>
            <em>Tap to unlock</em>
          </span>
        </button>
      )}

      {/* Gesture / speed / double-tap HUD */}
      {hud && !locked && (
        <div className={`mfp-hud is-${hud.kind}`} role="status" aria-live="polite">
          <span className="mfp-hud-icon">
            <Icon name={HUD_ICONS[hud.kind] ?? "info"} size={22} />
          </span>
          <span className="mfp-hud-body">
            <span className="mfp-hud-title">{hud.title}</span>
            {hud.detail && <span className="mfp-hud-detail">{hud.detail}</span>}
            {hud.value != null && (
              <span className="mfp-hud-bar" aria-hidden="true">
                <span style={{ width: `${Math.round(clamp(hud.value, 0, 1) * 100)}%` }} />
              </span>
            )}
          </span>
        </div>
      )}

      {note && !hud && (
        <div className="mfp-toast" role="status" aria-live="polite">{note}</div>
      )}

      {error && hasVideo && (
        <div className="mfp-toast is-error" role="alert">{error}</div>
      )}

      {trouble && !mobile && hasVideo && !locked && (
        <div className="mfp-trouble" role="status">
          <span className="mfp-trouble-text">{trouble}</span>
          <span className="mfp-trouble-actions">
            <button type="button" className="mfp-btn mfp-btn-primary" onClick={props.onFixVideo}>Fix video</button>
            <button type="button" className="mfp-btn mfp-btn-ghost" onClick={props.onShowDetails}>Details</button>
          </span>
        </div>
      )}

      {/* End of file: next episode or finished */}
      {hasVideo && ended && showEndPrompt && !locked && (
        <div className="mfp-end-layer">
          <div className="mfp-end-card" role="dialog" aria-label={next ? "Up next" : "Video finished"}>
            {next ? (
              <>
                <span className="mfp-end-kicker">Up next</span>
                <h3 className="mfp-end-title">{next.title}</h3>
                <p className="mfp-end-sub">
                  {episodeCode(next.season, next.episode)}
                  {settings.autoPlayNext
                    ? ` · starts in ${Math.max(0, countdown)}s`
                    : " · autoplay is off"}
                </p>
                {settings.autoPlayNext && (
                  <span className="mfp-end-bar" aria-hidden="true">
                    <span style={{ width: `${clamp(countdown / 10, 0, 1) * 100}%` }} />
                  </span>
                )}
                <div className="mfp-end-actions">
                  <button type="button" className="mfp-btn mfp-btn-primary" onClick={() => props.onPlayPath(next.path)}>
                    <Icon name="play" size={15} /> Play now
                  </button>
                  <button type="button" className="mfp-btn mfp-btn-ghost" onClick={props.onDismissEnd}>
                    Cancel
                  </button>
                </div>
              </>
            ) : (
              <>
                <span className="mfp-end-kicker">Finished</span>
                <h3 className="mfp-end-title">{title}</h3>
                <p className="mfp-end-sub">You reached the end of this video.</p>
                <div className="mfp-end-actions">
                  <button type="button" className="mfp-btn mfp-btn-primary" onClick={props.onReplay}>
                    <Icon name="rewind" size={15} /> Replay
                  </button>
                  <button type="button" className="mfp-btn mfp-btn-ghost" onClick={props.onClose}>
                    Back to library
                  </button>
                  {showEndPrompt && (
                    <button type="button" className="mfp-btn mfp-btn-ghost" onClick={props.onDismissEnd}>
                      Stay here
                    </button>
                  )}
                </div>
              </>
            )}
          </div>
        </div>
      )}
    </>
  );
}
