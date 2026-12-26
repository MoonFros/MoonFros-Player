/// Player side drawer (desktop) / bottom sheet (Android). Every tab is a real
/// control backed by a player command — nothing here is decorative.

import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Icon } from "../ui";
import { FIXED_KEYS, SHORTCUT_ACTIONS, formatBindings, resolveBindings } from "./keys";
import type { PlayerSettings } from "./settings";
import {
  ASPECT_MODES,
  SPEED_PRESETS,
  speedLabel,
  type AspectMode,
  type Bookmark,
  type Diagnosis,
  type PlayerStatus,
} from "./types";
import { bitrateLabel, channelsLabel, clamp, clock, episodeCode, joinArgb, splitArgb, trackName } from "./util";

export type PanelTab =
  | "episodes"
  | "audio"
  | "subtitles"
  | "speed"
  | "aspect"
  | "video"
  | "info"
  | "advanced"
  | "help";

export type SeriesMember = {
  id: number;
  path: string;
  title: string;
  season: number | null;
  episode: number | null;
  absolute: number | null;
  meta_title: string | null;
  watched: boolean;
  position_ms: number;
  duration_ms: number;
};

export type SeriesContext = {
  key: string;
  name: string;
  members: SeriesMember[];
  index: number;
};

export const PANEL_TITLES: Record<PanelTab, string> = {
  episodes: "Episodes",
  audio: "Audio",
  subtitles: "Subtitles",
  speed: "Playback speed",
  aspect: "Aspect ratio",
  video: "Video adjustments",
  info: "Playback info",
  advanced: "Advanced",
  help: "Keyboard shortcuts",
};

const TAB_LABELS: Record<PanelTab, string> = {
  episodes: "Episodes",
  audio: "Audio",
  subtitles: "Subtitles",
  speed: "Speed",
  aspect: "Aspect",
  video: "Video",
  info: "Info",
  advanced: "Advanced",
  help: "Keys",
};

function tabsFor(mobile: boolean): PanelTab[] {
  return mobile
    ? ["episodes", "audio", "subtitles", "speed", "aspect", "info", "advanced"]
    : ["episodes", "audio", "subtitles", "speed", "aspect", "video", "info", "advanced", "help"];
}

export type PanelsProps = {
  tab: PanelTab;
  onTab: (tab: PanelTab) => void;
  onClose: () => void;
  mobile: boolean;
  path: string;
  status: PlayerStatus | null;
  aspect: AspectMode;
  speed: number;
  settings: PlayerSettings;
  series: SeriesContext | null;
  queueCount: number;
  onPlayPath: (path: string) => void;
  onGoSeries: (key: string, focusId: number | null) => void;
  onSeek: (seconds: number) => void;
  onSetAspect: (mode: AspectMode) => void;
  onSetSpeed: (value: number) => void;
  onTogglePause: () => void;
  onToggleMute: () => void;
  onCycleTrack: (kind: "audio" | "sub") => void;
  onToggleSubtitles: () => void;
  onSelectTrack: (kind: "audio" | "sub", id: number) => void;
  onAdjust: (kind: string, delta: number) => void;
  onFixVideo: () => void;
  onReload: () => void;
  onScreenshot: () => void;
  onShare: () => void;
  onAbLoop: () => void;
  onSkipCredits: () => void;
  onUpdateSubStyle: (patch: Partial<PlayerSettings>) => void;
  onRefreshStatus: () => void;
  onFlash: (text: string) => void;
  onError: (message: string) => void;
};

export function Panels(props: PanelsProps) {
  const { tab, onTab, onClose, mobile, series, settings } = props;
  const tabs = tabsFor(mobile);
  const panelRef = useRef<HTMLElement>(null);

  // Close on Escape at the panel level too (the player handler covers it, this
  // keeps the sheet usable if focus moved inside).
  useEffect(() => {
    const el = panelRef.current;
    if (el) el.focus({ preventScroll: true });
  }, [tab]);

  return (
    <div
      className={"mfp-panel-layer" + (mobile ? " on-mobile" : "")}
      onPointerDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <aside
        ref={panelRef}
        className={"mfp-panel" + (mobile ? " mfp-sheet" : "")}
        role="dialog"
        aria-modal="false"
        aria-label={PANEL_TITLES[tab]}
        tabIndex={-1}
      >
        {mobile && <span className="mfp-sheet-grip" aria-hidden="true" />}
        <header className="mfp-panel-head">
          <div className="min-w-0">
            <h3>{PANEL_TITLES[tab]}</h3>
            {series && tab === "episodes" && (
              <p className="mfp-panel-sub">{series.name}</p>
            )}
          </div>
          <button className="mfp-icon-btn" type="button" aria-label="Close panel" title="Close panel (Esc)" onClick={onClose}>
            <Icon name="close" size={16} />
          </button>
        </header>
        <nav className="mfp-panel-tabs" role="tablist" aria-label="Player panels">
          {tabs.map((id) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className={"mfp-tab" + (tab === id ? " is-active" : "")}
              onClick={() => onTab(id)}
            >
              {TAB_LABELS[id]}
            </button>
          ))}
        </nav>
        <div className="mfp-panel-body" role="tabpanel">
          {tab === "episodes" && <EpisodesTab {...props} />}
          {tab === "audio" && <AudioTab {...props} />}
          {tab === "subtitles" && <SubtitlesTab {...props} />}
          {tab === "speed" && <SpeedTab {...props} />}
          {tab === "aspect" && <AspectTab {...props} />}
          {tab === "video" && <VideoTab {...props} />}
          {tab === "info" && <InfoTab {...props} />}
          {tab === "advanced" && <AdvancedTab {...props} />}
          {tab === "help" && <HelpTab settings={settings} />}
        </div>
      </aside>
    </div>
  );
}

function memberLabel(member: SeriesMember, index: number): string {
  if (member.season != null && member.episode != null) return episodeCode(member.season, member.episode);
  if (member.absolute != null) return `Ep ${member.absolute}`;
  return `#${index + 1}`;
}

function memberTitle(member: SeriesMember): string {
  return member.meta_title ?? member.title;
}

/* -------------------------------------------------------------------------- */
/* Episodes                                                                   */
/* -------------------------------------------------------------------------- */

function EpisodesTab({ series, path, queueCount, onPlayPath, onGoSeries, onClose }: PanelsProps) {
  if (!series) {
    return (
      <div className="mfp-empty">
        <p>This file is not part of a series in your library.</p>
        {queueCount > 0 && <p>{queueCount} more {queueCount === 1 ? "video is" : "videos are"} queued to play next.</p>}
        {path.startsWith("content://") && (
          <p>Files opened straight from a device folder play on their own; scan the folder into your library to get episodes, resume points and next-episode prompts.</p>
        )}
      </div>
    );
  }
  const { members, index, key } = series;
  return (
    <div className="mfp-stack">
      <div className="mfp-row mfp-row-between">
        <span className="mfp-muted">
          {members.length} {members.length === 1 ? "episode" : "episodes"} · {index + 1} of {members.length}
        </span>
        <button
          type="button"
          className="mfp-btn mfp-btn-ghost"
          onClick={() => {
            const current = members[index];
            onClose();
            onGoSeries(key, current?.id ?? null);
          }}
        >
          <Icon name="tv" size={13} /> Series page
        </button>
      </div>
      <ul className="mfp-list">
        {members.map((member, i) => {
          const current = i === index;
          const progress = member.duration_ms > 0 ? clamp(member.position_ms / member.duration_ms, 0, 1) : 0;
          const state = current
            ? "Now playing"
            : member.watched
              ? "Watched"
              : progress > 0.01 && progress < 0.98
                ? `${Math.round(progress * 100)}% watched`
                : "Unwatched";
          return (
            <li key={member.id} className={"mfp-episode" + (current ? " is-current" : "")}>
              <button
                type="button"
                className="mfp-episode-main"
                disabled={current}
                aria-current={current ? "true" : undefined}
                onClick={() => onPlayPath(member.path)}
                title={current ? "Now playing" : `Play ${memberTitle(member)}`}
              >
                <span className="mfp-episode-code">{memberLabel(member, i)}</span>
                <span className="mfp-episode-text">
                  <span className="mfp-episode-title">{memberTitle(member)}</span>
                  <span className="mfp-episode-meta">{state}</span>
                </span>
                {progress > 0 && progress < 0.98 && !member.watched && (
                  <span className="mfp-episode-progress" aria-hidden="true">
                    <span style={{ width: `${progress * 100}%` }} />
                  </span>
                )}
              </button>
              {current ? (
                <span className="mfp-on-air" aria-hidden="true">
                  <span />
                  <span />
                  <span />
                </span>
              ) : (
                <Icon name="play" size={14} />
              )}
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Audio                                                                      */
/* -------------------------------------------------------------------------- */

function AudioTab({ status, mobile, settings, onCycleTrack, onSelectTrack, onAdjust, onToggleMute }: PanelsProps) {
  const tracks = status?.audio ?? [];
  const selected = tracks.find((t) => t.selected);
  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <h4>Audio tracks</h4>
        {tracks.length === 0 ? (
          <p className="mfp-muted">No audio tracks reported yet. They appear once playback starts.</p>
        ) : (
          <div className="mfp-choice-list" role="listbox" aria-label="Audio tracks">
            {tracks.map((track) => (
              <button
                key={track.id}
                type="button"
                role="option"
                aria-selected={track.selected}
                className={"mfp-choice" + (track.selected ? " is-active" : "")}
                onClick={() => onSelectTrack("audio", track.id)}
              >
                <span className="mfp-choice-main">
                  <span className="mfp-choice-title">{trackName(track)}</span>
                  <span className="mfp-choice-sub">
                    {track.lang ? `Language ${track.lang.toUpperCase()}` : "Language not tagged"}
                    {track.title ? ` · ${track.title}` : ""}
                  </span>
                </span>
                {track.selected && <Icon name="check" size={15} />}
              </button>
            ))}
          </div>
        )}
        {tracks.length > 0 && (
          <button type="button" className="mfp-btn mfp-btn-ghost mfp-mt" onClick={() => onCycleTrack("audio")}>
            <Icon name="audio" size={13} /> Next audio track
          </button>
        )}
      </section>

      <section className="mfp-card">
        <h4>Volume</h4>
        <div className="mfp-row mfp-row-between">
          <span className="mfp-muted">
            {status?.muted ? "Muted" : `Volume ${Math.round(settings.volume)}%`} · {status?.muted ? "tap unmute" : "mute"}
          </span>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onToggleMute} title="Mute or unmute">
            <Icon name={status?.muted ? "mute" : "volume"} size={13} />
            {status?.muted ? "Unmute" : "Mute"}
          </button>
        </div>
        <p className="mfp-note">Sound details: {status?.audio_codec || "codec unknown"} · {channelsLabel(status?.channels ?? 0)}.</p>
      </section>

      {!mobile && (
        <section className="mfp-card">
          <h4>Audio delay</h4>
          <div className="mfp-stepper-row">
            <span className="mfp-muted">Sync sound to the picture in 0.1 s steps</span>
            <span className="mfp-stepper">
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label="Audio delay minus 0.1 seconds" onClick={() => onAdjust("audio-delay", -0.1)}>
                −0.1 s
              </button>
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label="Audio delay plus 0.1 seconds" onClick={() => onAdjust("audio-delay", 0.1)}>
                +0.1 s
              </button>
            </span>
          </div>
          <p className="mfp-note">Current selection: {selected ? trackName(selected) : "default track"}.</p>
        </section>
      )}
      {mobile && (
        <p className="mfp-note">
          Output volume follows your device media volume. The in-app volume slider and right-side swipe adjust playback level; subtitles & audio gestures can be changed in Settings → Playback.
        </p>
      )}
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Subtitles                                                                  */
/* -------------------------------------------------------------------------- */

function SubtitlesTab({
  status,
  mobile,
  settings,
  path,
  onSelectTrack,
  onCycleTrack,
  onToggleSubtitles,
  onAdjust,
  onUpdateSubStyle,
  onRefreshStatus,
  onFlash,
  onError,
}: PanelsProps) {
  const tracks = status?.subtitle ?? [];
  const selectedId = tracks.find((t) => t.selected)?.id ?? 0;
  const [loading, setLoading] = useState(false);

  async function loadSubtitle() {
    if (loading) return;
    setLoading(true);
    try {
      if (mobile) {
        const picked = await invoke<string | null>("player_pick_subtitle");
        if (!picked) return;
        await invoke("player_add_subtitle", { path: picked });
        onFlash("Subtitle loaded");
        onRefreshStatus();
      } else {
        const file = await openDialog({
          multiple: false,
          filters: [{ name: "Subtitles", extensions: ["srt", "ass", "ssa", "vtt", "sub"] }],
        });
        if (typeof file !== "string" || !file) return;
        await invoke("player_add_subtitle", { path: file });
        onFlash("Subtitle loaded");
        onRefreshStatus();
      }
    } catch (e) {
      onError(String(e));
    } finally {
      setLoading(false);
    }
  }

  const bg = splitArgb(settings.subBackground);
  const bgOpacity = Math.round(bg.alpha * 100);

  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <div className="mfp-row mfp-row-between">
          <h4>Subtitle tracks</h4>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onToggleSubtitles} title="Toggle subtitles (V)">
            <Icon name="subs" size={13} /> {selectedId ? "Hide" : "Show"}
          </button>
        </div>
        <div className="mfp-choice-list" role="listbox" aria-label="Subtitle tracks">
          <button
            type="button"
            role="option"
            aria-selected={selectedId === 0}
            className={"mfp-choice" + (selectedId === 0 ? " is-active" : "")}
            onClick={() => onSelectTrack("sub", 0)}
          >
            <span className="mfp-choice-main">
              <span className="mfp-choice-title">Off</span>
              <span className="mfp-choice-sub">No subtitles shown</span>
            </span>
            {selectedId === 0 && <Icon name="check" size={15} />}
          </button>
          {tracks.map((track) => (
            <button
              key={track.id}
              type="button"
              role="option"
              aria-selected={track.selected}
              className={"mfp-choice" + (track.selected ? " is-active" : "")}
              onClick={() => onSelectTrack("sub", track.id)}
            >
              <span className="mfp-choice-main">
                <span className="mfp-choice-title">{trackName(track)}</span>
                <span className="mfp-choice-sub">
                  {track.lang ? `Language ${track.lang.toUpperCase()}` : "Language not tagged"}
                  {track.title ? ` · ${track.title}` : ""}
                </span>
              </span>
              {track.selected && <Icon name="check" size={15} />}
            </button>
          ))}
        </div>
        {tracks.length === 0 && (
          <p className="mfp-muted mfp-mt-sm">No embedded subtitles were found. You can load an external file below.</p>
        )}
        <div className="mfp-btn-row mfp-mt">
          <button type="button" className="mfp-btn mfp-btn-ghost" disabled={loading} onClick={() => void loadSubtitle()}>
            <Icon name="plus" size={13} /> {loading ? "Opening picker…" : "Load subtitle file…"}
          </button>
          {tracks.length > 1 && (
            <button type="button" className="mfp-btn mfp-btn-ghost" onClick={() => onCycleTrack("sub")}>
              Next track
            </button>
          )}
        </div>
        <p className="mfp-note" title={path}>
          External files: .srt, .ass, .ssa, .vtt. Subtitles are matched automatically for library files and remembered per title.
        </p>
      </section>

      <section className="mfp-card">
        <h4>Subtitle look</h4>
        <label className="mfp-field">
          <span>Size <em>{settings.subSize}</em></span>
          <input
            type="range"
            min={20}
            max={120}
            step={1}
            value={settings.subSize}
            onChange={(e) => onUpdateSubStyle({ subSize: Number(e.target.value) })}
            aria-label="Subtitle size"
          />
        </label>
        <label className="mfp-field">
          <span>Position <em>{settings.subPos}%</em></span>
          <input
            type="range"
            min={0}
            max={100}
            step={1}
            value={settings.subPos}
            onChange={(e) => onUpdateSubStyle({ subPos: Number(e.target.value) })}
            aria-label="Subtitle position from the top"
          />
        </label>
        <div className="mfp-color-grid">
          <label className="mfp-color-field">
            <span>Text</span>
            <input
              type="color"
              value={settings.subColor}
              onChange={(e) => onUpdateSubStyle({ subColor: e.target.value })}
              aria-label="Subtitle text colour"
            />
          </label>
          <label className="mfp-color-field">
            <span>Outline</span>
            <input
              type="color"
              value={settings.subOutline}
              onChange={(e) => onUpdateSubStyle({ subOutline: e.target.value })}
              aria-label="Subtitle outline colour"
            />
          </label>
          <label className="mfp-color-field">
            <span>Box</span>
            <input
              type="color"
              value={bg.hex}
              onChange={(e) => onUpdateSubStyle({ subBackground: joinArgb(e.target.value, Math.max(0.35, bg.alpha || 0.6)) })}
              aria-label="Subtitle background colour"
            />
          </label>
        </div>
        <label className="mfp-field">
          <span>Box opacity <em>{bgOpacity}%</em></span>
          <input
            type="range"
            min={0}
            max={100}
            step={5}
            value={bgOpacity}
            onChange={(e) => onUpdateSubStyle({ subBackground: joinArgb(bg.hex, Number(e.target.value) / 100) })}
            aria-label="Subtitle background opacity"
          />
        </label>
        <label className="mfp-check">
          <input
            type="checkbox"
            checked={settings.subBold}
            onChange={(e) => onUpdateSubStyle({ subBold: e.target.checked })}
          />
          <span>Bold subtitle text</span>
        </label>
      </section>

      {!mobile && (
        <section className="mfp-card">
          <h4>Subtitle delay</h4>
          <div className="mfp-stepper-row">
            <span className="mfp-muted">Shift timings in 0.1 s steps (Z / Shift+Z)</span>
            <span className="mfp-stepper">
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label="Subtitle delay minus 0.1 seconds" onClick={() => onAdjust("sub-delay", -0.1)}>
                −0.1 s
              </button>
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label="Subtitle delay plus 0.1 seconds" onClick={() => onAdjust("sub-delay", 0.1)}>
                +0.1 s
              </button>
            </span>
          </div>
        </section>
      )}
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Speed                                                                      */
/* -------------------------------------------------------------------------- */

function SpeedTab({ speed, mobile, onSetSpeed }: PanelsProps) {
  const [custom, setCustom] = useState(String(speed));
  useEffect(() => {
    setCustom(String(speed));
  }, [speed]);
  const parsed = Number(custom);
  const valid = Number.isFinite(parsed) && parsed >= 0.25 && parsed <= 4;
  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <div className="mfp-speed-now">
          <span className="mfp-speed-big">{speedLabel(speed)}</span>
          <span className="mfp-muted">Current playback speed</span>
        </div>
        <div className="mfp-chip-grid" role="group" aria-label="Speed presets">
          {SPEED_PRESETS.map((preset) => (
            <button
              key={preset}
              type="button"
              className={"mfp-chip" + (Math.abs(speed - preset) < 0.005 ? " is-active" : "")}
              aria-pressed={Math.abs(speed - preset) < 0.005}
              onClick={() => onSetSpeed(preset)}
            >
              {speedLabel(preset)}
            </button>
          ))}
        </div>
        <div className="mfp-inline-form">
          <label className="mfp-inline-label" htmlFor="mfp-custom-speed">Custom (0.25–4×)</label>
          <input
            id="mfp-custom-speed"
            className="mfp-input"
            type="number"
            inputMode="decimal"
            min={0.25}
            max={4}
            step={0.05}
            value={custom}
            onChange={(e) => setCustom(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && valid) onSetSpeed(Math.round(parsed * 100) / 100);
            }}
          />
          <button
            type="button"
            className="mfp-btn mfp-btn-primary"
            disabled={!valid || Math.abs(parsed - speed) < 0.005}
            onClick={() => onSetSpeed(Math.round(parsed * 100) / 100)}
          >
            Apply
          </button>
        </div>
        <div className="mfp-btn-row mfp-mt">
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={() => onSetSpeed(1)} disabled={Math.abs(speed - 1) < 0.005}>
            Reset to 1×
          </button>
        </div>
        {!mobile && (
          <p className="mfp-note">
            Keys: T cycles presets, [ and ] step 0.25×. Temporary 2× while holding on mobile is a touch gesture.
          </p>
        )}
        {mobile && <p className="mfp-note">Tip: hold a finger on the video to play at 2× for as long as you hold (adjustable in Settings → Playback).</p>}
      </section>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Aspect                                                                     */
/* -------------------------------------------------------------------------- */

function AspectTab({ aspect, onSetAspect }: PanelsProps) {
  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <h4>How the picture fits</h4>
        <div className="mfp-choice-list" role="radiogroup" aria-label="Aspect ratio">
          {ASPECT_MODES.map((mode) => (
            <button
              key={mode.id}
              type="button"
              role="radio"
              aria-checked={aspect === mode.id}
              className={"mfp-choice" + (aspect === mode.id ? " is-active" : "")}
              onClick={() => onSetAspect(mode.id)}
            >
              <span className="mfp-aspect-glyph" data-mode={mode.id} aria-hidden="true">
                <span />
              </span>
              <span className="mfp-choice-main">
                <span className="mfp-choice-title">{mode.label}</span>
                <span className="mfp-choice-sub">{mode.hint}</span>
              </span>
              {aspect === mode.id && <Icon name="check" size={15} />}
            </button>
          ))}
        </div>
        <p className="mfp-note">Changing the aspect never resizes the player or moves the controls. Your choice is remembered for the next video.</p>
      </section>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Video adjustments (desktop)                                                */
/* -------------------------------------------------------------------------- */

const ADJUSTMENTS: { kind: string; label: string; hint: string }[] = [
  { kind: "brightness", label: "Brightness", hint: "Lift or lower dark scenes" },
  { kind: "contrast", label: "Contrast", hint: "Separate tones more or less" },
  { kind: "gamma", label: "Gamma", hint: "Mid-tone brightness" },
  { kind: "saturation", label: "Saturation", hint: "Colour intensity" },
];

function VideoTab({ status, onAdjust, onFixVideo, onReload, onScreenshot, onFlash, onError }: PanelsProps) {
  async function abLoop() {
    try {
      const text = await invoke<string>("player_ab_loop");
      onFlash(text);
    } catch (e) {
      onError(String(e));
    }
  }
  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <h4>Picture adjustments</h4>
        {ADJUSTMENTS.map((item) => (
          <div key={item.kind} className="mfp-stepper-row">
            <span>
              <span className="mfp-stepper-label">{item.label}</span>
              <span className="mfp-stepper-hint">{item.hint}</span>
            </span>
            <span className="mfp-stepper">
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label={`${item.label} down`} onClick={() => onAdjust(item.kind, -0.1)}>
                −
              </button>
              <button type="button" className="mfp-btn mfp-btn-ghost" aria-label={`${item.label} up`} onClick={() => onAdjust(item.kind, 0.1)}>
                +
              </button>
            </span>
          </div>
        ))}
        <p className="mfp-note">Adjustments apply to this file immediately and reset when it closes.</p>
      </section>
      <section className="mfp-card">
        <h4>Output & recovery</h4>
        <dl className="mfp-kv">
          <div><dt>Decoder</dt><dd>{status?.hwdec || "automatic"}</dd></div>
          <div><dt>Renderer</dt><dd>{[status?.renderer, status?.output_label].filter(Boolean).join(" · ") || "—"}</dd></div>
        </dl>
        <div className="mfp-btn-row mfp-mt">
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onFixVideo} title="Rebuild the video output (black, frozen or glitchy picture)">
            <Icon name="fix" size={13} /> Fix video
          </button>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onReload}>
            <Icon name="clock" size={13} /> Reload file
          </button>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={abLoop} title="Loop the stretch between two points">
            A–B loop
          </button>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onScreenshot} title="Save a PNG to Pictures\MoonFros (S)">
            Screenshot
          </button>
        </div>
      </section>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Playback info                                                              */
/* -------------------------------------------------------------------------- */

function InfoTab({ status, aspect, settings, path, mobile }: PanelsProps) {
  const [diag, setDiag] = useState<Diagnosis | null>(null);
  const [diagError, setDiagError] = useState<string | null>(null);
  const [mediaInfo, setMediaInfo] = useState<string>("");
  const [loading, setLoading] = useState(false);

  async function load() {
    setLoading(true);
    try {
      const d = await invoke<Diagnosis>("player_diagnose");
      setDiag(d);
      setDiagError(null);
    } catch (e) {
      setDiag(null);
      setDiagError(String(e));
    }
    try {
      const text = await invoke<string>("player_media_info");
      setMediaInfo(text);
    } catch (e) {
      setMediaInfo(String(e));
    }
    setLoading(false);
  }

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const ahead = status && status.buffered > status.position ? status.buffered - status.position : 0;
  const stats: [string, string, boolean?][] = status
    ? [
        ["Resolution", status.width > 0 && status.height > 0 ? `${status.width} × ${status.height}` : "Unknown"],
        ["Frame rate", status.fps > 0 ? `${status.fps.toFixed(status.fps % 1 > 0.01 ? 2 : 0)} fps` : "—"],
        ["Video codec", status.video_codec || "—"],
        ["Audio codec", status.audio_codec || "—"],
        ["Channels", channelsLabel(status.channels)],
        ["Bitrate", bitrateLabel(status.bitrate)],
        ["Playback speed", speedLabel(status.speed || 1)],
        ["Buffered", ahead > 0.05 ? `${clock(ahead)} ahead` : status.buffered > 0 ? "Up to date" : "—"],
        ["Decoder / hwdec", status.hwdec || (status.software_video ? "Software (backup output)" : "—")],
        ["Renderer", [status.renderer, status.output_label].filter(Boolean).join(" · ") || "—"],
        ["Dropped frames", String(status.dropped), status.dropped > 0],
        ["Aspect", ASPECT_MODES.find((m) => m.id === aspect)?.label ?? aspect],
        ["Volume", `${status.muted ? "Muted" : `${Math.round(settings.volume)}%`}`],
        ["Duration", status.duration > 0 ? clock(status.duration) : "—"],
        ["File", path],
      ]
    : [];

  const diagRows: [string, string][] = diag
    ? [
        ["Engine", diag.version ? `${diag.engine} · ${diag.version}` : diag.engine],
        ["Output", `${diag.output}${diag.vo ? ` · vo ${diag.vo}` : ""}`],
        ["GPU", [diag.gpu_api, diag.gpu_context].filter(Boolean).join(" / ") || "—"],
        ["Decoding", diag.hwdec || (diag.software_video ? "software (backup)" : "—")],
        ["Video format", diag.video_format || status?.video_codec || "—"],
        ["Picture size", diag.width > 0 ? `${diag.width}×${diag.height}` : "unknown"],
        ["Picture live", diag.video_live ? "yes" : "no"],
        ["Sound live", diag.audio_live ? `yes${diag.audio_codec ? ` · ${diag.audio_codec}` : ""}` : "no"],
        ["Dropped frames", String(diag.dropped)],
        ["Clock", `${clock(diag.position)} / ${clock(diag.duration)}${diag.paused ? " · paused" : ""}`],
        ["Aspect", `${ASPECT_MODES.find((m) => m.id === diag.aspect)?.label ?? diag.aspect}${diag.software_video ? " · backup output" : ""}`],
      ]
    : [];

  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <div className="mfp-row mfp-row-between">
          <h4>Playback statistics</h4>
          <button type="button" className="mfp-btn mfp-btn-ghost" disabled={loading} onClick={() => void load()}>
            {loading ? "Reading…" : "Refresh"}
          </button>
        </div>
        {status ? (
          <dl className="mfp-kv">
            {stats.map(([label, value, warn]) => (
              <div key={label} className={warn ? "is-warn" : undefined}>
                <dt>{label}</dt>
                <dd title={value}>{value}</dd>
              </div>
            ))}
          </dl>
        ) : (
          <p className="mfp-muted">Reading player state…</p>
        )}
      </section>

      <section className="mfp-card">
        <h4>{mobile ? "Device decoder diagnostics" : "Player diagnostics"}</h4>
        {diagError && <p className="mfp-warn-text">{diagError}</p>}
        {!diag && !diagError && <p className="mfp-muted">{loading ? "Reading…" : "No diagnostics yet."}</p>}
        {diag && (
          <dl className="mfp-kv">
            {diagRows.map(([label, value]) => (
              <div key={label}>
                <dt>{label}</dt>
                <dd title={value}>{value}</dd>
              </div>
            ))}
          </dl>
        )}
        <p className="mfp-note">Everything here stays on this device.</p>
      </section>

      <section className="mfp-card">
        <h4>Media details</h4>
        <pre className="mfp-pre">{mediaInfo || "Reading…"}</pre>
      </section>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Advanced (bookmarks & actions)                                             */
/* -------------------------------------------------------------------------- */

function AdvancedTab({
  path,
  mobile,
  status,
  onSeek,
  onReload,
  onFixVideo,
  onScreenshot,
  onShare,
  onSkipCredits,
  onFlash,
  onError,
}: PanelsProps) {
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let cancelled = false;
    invoke<Bookmark[]>("bookmarks_list", { path })
      .then((list) => {
        if (!cancelled) {
          setBookmarks(Array.isArray(list) ? list : []);
          setLoaded(true);
        }
      })
      .catch(() => {
        if (!cancelled) setLoaded(true);
      });
    return () => {
      cancelled = true;
    };
  }, [path]);

  async function addBookmark() {
    const position = Math.round((status?.position ?? 0) * 1000);
    try {
      const saved = await invoke<Bookmark>("bookmark_add", { path, position, note: "" });
      setBookmarks((list) => [...list.filter((b) => b.id !== saved.id), saved].sort((a, b) => a.position_ms - b.position_ms));
      onFlash(`Bookmark saved at ${clock(saved.position_ms / 1000)}`);
    } catch (e) {
      onError(String(e));
    }
  }

  async function removeBookmark(id: number) {
    try {
      await invoke("bookmark_remove", { id });
      setBookmarks((list) => list.filter((b) => b.id !== id));
    } catch (e) {
      onError(String(e));
    }
  }

  return (
    <div className="mfp-stack">
      <section className="mfp-card">
        <div className="mfp-row mfp-row-between">
          <h4>Bookmarks</h4>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={() => void addBookmark()}>
            <Icon name="plus" size={13} /> Bookmark here
          </button>
        </div>
        {!loaded ? (
          <p className="mfp-muted">Reading bookmarks…</p>
        ) : bookmarks.length === 0 ? (
          <p className="mfp-muted">No bookmarks for this file yet. Save the current moment to jump back to it later.</p>
        ) : (
          <ul className="mfp-bookmarks">
            {bookmarks.map((b) => (
              <li key={b.id}>
                <button type="button" className="mfp-btn mfp-btn-ghost" onClick={() => onSeek(b.position_ms / 1000)} title="Jump to this bookmark">
                  {clock(b.position_ms / 1000)}
                </button>
                <span className="mfp-muted mfp-grow">{b.note || "Bookmark"}</span>
                <button type="button" className="mfp-btn mfp-btn-ghost" aria-label="Remove bookmark" onClick={() => void removeBookmark(b.id)}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
      </section>

      <section className="mfp-card">
        <h4>Actions</h4>
        <div className="mfp-btn-grid">
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onReload}>
            Reload file
          </button>
          <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onScreenshot} title={mobile ? "Save a frame from the current video" : "Save a frame to Pictures\\MoonFros (S)"}>
            Save screenshot
          </button>
          {!mobile && (
            <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onFixVideo} title="Switch video output if the picture is black, frozen or glitchy">
              Fix video
            </button>
          )}
          {mobile && (
            <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onShare} title="Open the system share sheet">
              Share video…
            </button>
          )}
          {status?.credits && (
            <button type="button" className="mfp-btn mfp-btn-ghost" onClick={onSkipCredits}>
              Skip credits
            </button>
          )}
        </div>
        <p className="mfp-note">Reloading rebuilds the video pipeline and resumes where you are. Bookmarks and progress stay saved on this device.</p>
      </section>
    </div>
  );
}

/* -------------------------------------------------------------------------- */
/* Keyboard help (desktop)                                                    */
/* -------------------------------------------------------------------------- */

function HelpTab({ settings }: { settings: PlayerSettings }) {
  const bindings = resolveBindings(settings.shortcuts);
  return (
    <div className="mfp-stack">
      <p className="mfp-note">
        These keys work while the player is open and not typing in a text field. Change any binding in Settings → Playback.
      </p>
      <div className="mfp-key-grid">
        {SHORTCUT_ACTIONS.filter((action) => (bindings[action.id] ?? []).length > 0).map((action) => (
          <div key={action.id} className="mfp-key-row">
            <span>{action.label}</span>
            <kbd>{formatBindings(bindings[action.id] ?? [])}</kbd>
          </div>
        ))}
        {FIXED_KEYS.map((row) => (
          <div key={row.keys} className="mfp-key-row">
            <span>{row.what}</span>
            <kbd>{row.keys}</kbd>
          </div>
        ))}
      </div>
    </div>
  );
}
