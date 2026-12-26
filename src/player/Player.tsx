/// Full-screen player shell shared by the desktop (libmpv + native child
/// surface) and Android (Media3 ExoPlayer underlay) builds.
///
/// Layout contract: `.mfp-surface` is a fixed, full-bleed video hole that never
/// changes while controls, drawers, gestures or menus are used. Chrome, HUDs
/// and panels draw above it in the webview (transparent over the native video
/// plane), so nothing can resize, clip or move the picture.

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
import { LogicalSize, PhysicalPosition, PhysicalSize } from "@tauri-apps/api/dpi";
import { ControlsOverlay, type HudState } from "./ControlsOverlay";
import { Panels, type PanelTab, type SeriesContext, type SeriesMember } from "./Panels";
import { actionForCombo, comboFromEvent, isControlActivation, isEditableTarget, resolveBindings } from "./keys";
import {
  loadPlayerSettings,
  normalizePlayerSettings,
  persistPlayerSettings,
  type PlayerSettings,
} from "./settings";
import {
  ASPECT_MODES,
  SPEED_PRESETS,
  speedLabel,
  type AspectMode,
  type Bookmark,
  type LibraryOverviewLite,
  type NextEpisode,
  type OrientationInfo,
  type PlayerStatus,
} from "./types";
import { clamp, clock } from "./util";
import "./player.css";

export type PlayerProps = {
  path: string;
  start: number;
  queueCount: number;
  onClose: () => void;
  onNext: (path: string) => void;
  onPrev: (path: string) => void;
  onGoSeries: (seriesKey: string, focusId: number | null) => void;
  mobile: boolean;
};

type PipSaved = { x: number; y: number; w: number; h: number; full: boolean };

type TouchState = {
  id: number;
  x: number;
  y: number;
  mode: "none" | "seek" | "volume" | "brightness" | "speed";
  startPos: number;
  startVol: number;
  startBright: number;
  startSpeed: number;
  target: number;
  rect: DOMRect;
  decided: boolean;
  moved: boolean;
  longFired: boolean;
  longTimer: number | null;
  wasChrome: boolean;
  lastCall: number;
};

type TapState = { timer: number | null; last: number; x: number; y: number };

type PlayerApi = {
  togglePause: () => void;
  seekBy: (delta: number) => void;
  seekPercent: (fraction: number) => void;
  stepVolume: (delta: number) => void;
  toggleMute: () => void;
  toggleFullscreen: () => void;
  cycleSpeed: () => void;
  stepSpeed: (delta: number) => void;
  reload: () => void;
  addBookmark: () => void;
  frameStep: (back: boolean) => void;
  chapter: (delta: number) => void;
  skip: (kind: "intro" | "credits") => void;
  adjust: (kind: string, delta: number) => void;
  cycleAspect: () => void;
  togglePip: () => void;
  exitPip: () => void;
  screenshot: () => void;
  cycleTrack: (kind: "audio" | "sub") => void;
  toggleSubtitles: () => void;
  openPanel: (tab: PanelTab | null) => void;
  togglePanel: (tab: PanelTab) => void;
  nextEpisode: () => void;
  prevEpisode: () => void;
  closePlayer: () => void;
  playPath: (path: string) => void;
  poke: () => void;
};

const delay = (ms: number) => new Promise<void>((resolve) => window.setTimeout(resolve, ms));

function fileName(path: string): string {
  const clean = path.replace(/[\\/]+$/, "");
  const cut = Math.max(clean.lastIndexOf("/"), clean.lastIndexOf("\\"));
  return cut >= 0 ? clean.slice(cut + 1) : clean;
}

function orientationLabel(mode: string): string {
  return mode === "auto"
    ? "Auto rotate"
    : mode === "landscape"
      ? "Landscape"
      : mode === "portrait"
        ? "Portrait"
        : "Rotation locked";
}

function buildSeries(entries: LibraryOverviewLite["entries"], path: string): SeriesContext | null {
  const current = entries.find((entry) => entry.path === path);
  const key = current?.series_key;
  if (!current || !key) return null;
  const members: SeriesMember[] = entries
    .filter((entry) => entry.series_key === key && entry.kind === "episode")
    .sort((a, b) => {
      const sa = a.season ?? 0;
      const sb = b.season ?? 0;
      if (sa !== sb) return sa - sb;
      const ea = a.episode ?? a.absolute ?? 0;
      const eb = b.episode ?? b.absolute ?? 0;
      if (ea !== eb) return ea - eb;
      return a.title.localeCompare(b.title);
    })
    .map((entry) => ({
      id: entry.id,
      path: entry.path,
      title: entry.title,
      season: entry.season,
      episode: entry.episode,
      absolute: entry.absolute ?? null,
      meta_title: entry.meta_title,
      watched: entry.watched,
      position_ms: entry.position_ms,
      duration_ms: entry.duration_ms,
    }));
  const index = members.findIndex((member) => member.path === path);
  if (index < 0) return null;
  const name =
    current.series_title ||
    members.find((m) => m.meta_title)?.meta_title ||
    members[0]?.title ||
    current.title;
  return { key, name, members, index };
}

export function Player({
  path,
  start,
  queueCount,
  onClose,
  onNext,
  onGoSeries,
  mobile,
}: PlayerProps) {
  /* ---------------------------------------------------------------------- */
  /* State                                                                  */
  /* ---------------------------------------------------------------------- */

  const [status, setStatus] = useState<PlayerStatus | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const [settings, setSettings] = useState<PlayerSettings>(() => loadPlayerSettings());
  const [chrome, setChrome] = useState(true);
  const [panel, setPanel] = useState<PanelTab | null>(null);
  const [locked, setLocked] = useState(false);
  const [fullscreen, setFullscreen] = useState(false);
  const [pipped, setPipped] = useState(false);
  const [orientation, setOrientation] = useState<OrientationInfo | null>(null);
  const [hud, setHud] = useState<HudState>(null);
  const [note, setNote] = useState<string | null>(null);
  const [trouble, setTrouble] = useState<string | null>(null);
  const [series, setSeries] = useState<SeriesContext | null>(null);
  const [nextEpisode, setNextEpisode] = useState<NextEpisode | null>(null);
  const [countdown, setCountdown] = useState(10);
  const [promptDismissed, setPromptDismissed] = useState(false);
  const promptDismissedRef = useRef(false);
  const [preview, setPreview] = useState<number | null>(null);
  const [, setScrubbing] = useState(false);

  /* ---------------------------------------------------------------------- */
  /* Refs                                                                   */
  /* ---------------------------------------------------------------------- */

  const rootRef = useRef<HTMLDivElement>(null);
  const surfaceRef = useRef<HTMLDivElement>(null);
  const cbRef = useRef({ onClose, onNext, onGoSeries });
  cbRef.current = { onClose, onNext, onGoSeries };

  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const statusRef = useRef<PlayerStatus | null>(null);
  const seriesRef = useRef<SeriesContext | null>(null);
  seriesRef.current = series;
  const nextRef = useRef<NextEpisode | null>(null);
  nextRef.current = nextEpisode;
  const orientationRef = useRef<OrientationInfo | null>(null);
  orientationRef.current = orientation;

  const openRef = useRef(false);
  const finalizedRef = useRef(true);
  const activePathRef = useRef(path);
  const sessionRef = useRef<number | null>(null);
  const resumedRef = useRef(false);
  const endedHandledRef = useRef(false);
  const endedSavedRef = useRef(false);
  const lastSaveRef = useRef(0);
  const lastActivityRef = useRef(Date.now());
  const closingRef = useRef(false);
  const switchingRef = useRef(false);
  const fixingRef = useRef(false);
  const seqRef = useRef(0);
  const appliedSeqRef = useRef(0);

  const chromeRef = useRef(true);
  const panelRef = useRef<PanelTab | null>(null);
  const lockedRef = useRef(false);
  const fullscreenRef = useRef(false);
  const pippedRef = useRef(false);
  const pipSavedRef = useRef<PipSaved | null>(null);
  const previewRef = useRef<number | null>(null);
  const scrubbingRef = useRef(false);
  const gestureRef = useRef(false);
  const brightnessRef = useRef(100);

  const noteTimerRef = useRef<number | null>(null);
  const hudTimerRef = useRef<number | null>(null);
  const styleTimerRef = useRef<number | null>(null);
  const clickTimerRef = useRef<number | null>(null);
  const dblRef = useRef({ base: 0, dir: 0, total: 0, expires: 0 });
  const touchRef = useRef<TouchState | null>(null);
  const tapRef = useRef<TapState>({ timer: null, last: 0, x: 0, y: 0 });
  const apiRef = useRef<PlayerApi | null>(null);

  /* ---------------------------------------------------------------------- */
  /* Stable primitives                                                      */
  /* ---------------------------------------------------------------------- */

  const applyStatus = useCallback((next: PlayerStatus, seq?: number): boolean => {
    const mine = seq ?? ++seqRef.current;
    if (mine < appliedSeqRef.current) return false;
    appliedSeqRef.current = mine;
    statusRef.current = next;
    setStatus(next);
    return true;
  }, []);

  const callStatus = useCallback(
    async (command: string, args: Record<string, unknown> = {}): Promise<PlayerStatus | null> => {
      const seq = ++seqRef.current;
      try {
        const next = await invoke<PlayerStatus>(command, args);
        if (!next || typeof next !== "object") throw new Error("The player returned an unexpected answer.");
        applyStatus(next, seq);
        setError((prev) => (prev ? null : prev));
        return next;
      } catch (e) {
        setError(String(e));
        return null;
      }
    },
    [applyStatus],
  );

  const updateSettings = useCallback((patch: Partial<PlayerSettings>) => {
    setSettings((prev) => {
      const merged = normalizePlayerSettings({ ...prev, ...patch });
      persistPlayerSettings(merged);
      settingsRef.current = merged;
      return merged;
    });
  }, []);

  const flash = useCallback((text: string, ms = 2300) => {
    setNote(text);
    if (noteTimerRef.current) window.clearTimeout(noteTimerRef.current);
    noteTimerRef.current = window.setTimeout(() => setNote(null), ms);
  }, []);

  const clearHud = useCallback(() => {
    if (hudTimerRef.current) {
      window.clearTimeout(hudTimerRef.current);
      hudTimerRef.current = null;
    }
    setHud(null);
  }, []);

  const showHud = useCallback(
    (nextHud: NonNullable<HudState>, ms = 1000) => {
      if (hudTimerRef.current) {
        window.clearTimeout(hudTimerRef.current);
        hudTimerRef.current = null;
      }
      setHud(nextHud);
      if (ms > 0) {
        hudTimerRef.current = window.setTimeout(() => {
          hudTimerRef.current = null;
          setHud(null);
        }, ms);
      }
    },
    [],
  );

  const poke = useCallback(() => {
    lastActivityRef.current = Date.now();
    if (!lockedRef.current && !chromeRef.current) {
      chromeRef.current = true;
      setChrome(true);
    }
  }, []);

  const clearTap = useCallback(() => {
    const tap = tapRef.current;
    if (tap.timer != null) {
      window.clearTimeout(tap.timer);
      tap.timer = null;
    }
    tap.last = 0;
  }, []);

  const syncRect = useCallback(() => {
    const el = surfaceRef.current;
    if (!el || !openRef.current) return;
    const r = el.getBoundingClientRect();
    void invoke("player_set_rect", { x: r.left, y: r.top, w: r.width, h: r.height }).catch(() => {});
  }, []);

  const scheduleSync = useCallback(
    (base = 260) => {
      for (const extra of [0, 320, 900]) {
        window.setTimeout(syncRect, base + extra);
      }
    },
    [syncRect],
  );

  const finalize = useCallback(async () => {
    if (finalizedRef.current) return;
    finalizedRef.current = true;
    openRef.current = false;
    const last = statusRef.current;
    const seconds = last ? (last.ended ? last.duration : last.position) : 0;
    if (last && last.duration > 1) {
      await invoke("progress_save", {
        path: activePathRef.current,
        position: Math.round(seconds * 1000),
        duration: Math.round(last.duration * 1000),
      }).catch(() => {});
    }
    if (sessionRef.current != null) {
      const id = sessionRef.current;
      sessionRef.current = null;
      await invoke("history_end", { sessionId: id, position: Math.round(seconds * 1000) }).catch(() => {});
    }
    await invoke("player_close", { path: activePathRef.current }).catch(() => {});
  }, []);

  const leavePip = useCallback(async (restore: "full" | "window") => {
    const win = getCurrentWindow();
    try {
      await win.setAlwaysOnTop(false);
      await win.setDecorations(true);
    } catch {
      /* the window may already be closing */
    }
    const saved = pipSavedRef.current;
    pipSavedRef.current = null;
    pippedRef.current = false;
    setPipped(false);
    if (saved) {
      try {
        await win.setSize(new PhysicalSize(saved.w, saved.h));
        await win.setPosition(new PhysicalPosition(saved.x, saved.y));
        if (restore === "full" && saved.full) {
          await win.setFullscreen(true);
          fullscreenRef.current = true;
          setFullscreen(true);
        }
      } catch {
        /* ignore restore failures */
      }
    }
  }, []);

  /* ---------------------------------------------------------------------- */
  /* Keep <html> transparent while the player is mounted                    */
  /* ---------------------------------------------------------------------- */

  useLayoutEffect(() => {
    document.documentElement.classList.add("mfp-underlay");
    return () => document.documentElement.classList.remove("mfp-underlay");
  }, []);

  /* ---------------------------------------------------------------------- */
  /* Open / close lifecycle for one file                                    */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    let cancelled = false;
    activePathRef.current = path;
    finalizedRef.current = false;
    openRef.current = false;
    closingRef.current = false;
    switchingRef.current = false;
    sessionRef.current = null;
    resumedRef.current = false;
    endedHandledRef.current = false;
    endedSavedRef.current = false;
    lastSaveRef.current = 0;
    lastActivityRef.current = Date.now();
    appliedSeqRef.current = ++seqRef.current;

    statusRef.current = null;
    setStatus(null);
    setError(null);
    setPanel(null);
    panelRef.current = null;
    setHud(null);
    setTrouble(null);
    setNextEpisode(null);
    setSeries(null);
    setPromptDismissed(false);
    setPreview(null);
    previewRef.current = null;
    scrubbingRef.current = false;
    setScrubbing(false);
    gestureRef.current = false;
    touchRef.current = null;
    clearTap();
    lockedRef.current = false;
    setLocked(false);
    chromeRef.current = true;
    setChrome(true);
    dblRef.current = { base: 0, dir: 0, total: 0, expires: 0 };

    /* Series context + next episode (independent of playback). */
    invoke<LibraryOverviewLite>("library_overview")
      .then((view) => {
        if (!cancelled) setSeries(buildSeries(Array.isArray(view?.entries) ? view.entries : [], path));
      })
      .catch(() => {
        if (!cancelled) setSeries(null);
      });
    invoke<NextEpisode | null>("next_episode_get", { path })
      .then((next) => {
        if (!cancelled) setNextEpisode(next ?? null);
      })
      .catch(() => {});

    /* Open the native player with the current surface rectangle. */
    const surface = surfaceRef.current;
    const rect = surface
      ? surface.getBoundingClientRect()
      : { left: 0, top: 0, width: window.innerWidth, height: window.innerHeight };
    const openSeq = ++seqRef.current;
    invoke<PlayerStatus>("player_open", {
      path,
      x: rect.left,
      y: rect.top,
      w: rect.width,
      h: rect.height,
    })
      .then((first) => {
        if (cancelled) return;
        openRef.current = true;
        applyStatus(first, openSeq);
        const st = settingsRef.current;
        // Restore this device's preferences before the first frames settle.
        void callStatus("player_set_aspect", { mode: st.aspect });
        void callStatus("player_set_speed", { speed: st.speed });
        void callStatus("player_set_volume", { volume: st.volume });
        void callStatus("player_subtitle_style", {
          size: st.subSize,
          position: st.subPos,
          color: st.subColor,
          outline: st.subOutline,
          background: st.subBackground,
          bold: st.subBold,
        });
        void callStatus("player_track_memory");
        // Remembered audio/subtitle picks land once tracks are parsed.
        void (async () => {
          for (let i = 0; i < 16; i++) {
            await delay(250);
            if (cancelled || !openRef.current) return;
            const current = statusRef.current;
            if (current && (current.audio.length > 0 || current.subtitle.length > 0)) {
              await callStatus("player_track_memory");
              return;
            }
            if (i === 3 || i === 8) void callStatus("player_track_memory");
          }
        })();
        void invoke<number | null>("history_start", { path })
          .then((id) => {
            if (!cancelled) sessionRef.current = id;
          })
          .catch(() => {});
      })
      .catch((e) => {
        if (!cancelled) setError(String(e));
      });

    if (mobile) {
      const st = settingsRef.current;
      void invoke("player_fullscreen", { on: true }).catch(() => {});
      void invoke("player_keep_awake", { on: st.keepAwake }).catch(() => {});
      if (st.lockOnStart) {
        lockedRef.current = true;
        setLocked(true);
        chromeRef.current = false;
        setChrome(false);
        void invoke("player_set_screen_lock", { on: true }).catch(() => {});
      }
      const mode = st.mobileOrientation === "auto" ? (st.autoRotate ? "auto" : "locked") : st.mobileOrientation;
      void invoke<OrientationInfo>("player_set_orientation", { mode })
        .then((info) => {
          if (!cancelled) setOrientation(info);
        })
        .catch(() => {
          void invoke<OrientationInfo>("player_orientation")
            .then((info) => {
              if (!cancelled) setOrientation(info);
            })
            .catch(() => {});
        });
    } else {
      const win = getCurrentWindow();
      void win
        .isFullscreen()
        .then((on) => {
          if (cancelled) return;
          if (!on && settingsRef.current.desktopFullscreen) {
            void win
              .setFullscreen(true)
              .then(() => {
                if (cancelled) return;
                fullscreenRef.current = true;
                setFullscreen(true);
                scheduleSync(300);
              })
              .catch(() => {});
          } else {
            fullscreenRef.current = on;
            setFullscreen(on);
          }
        })
        .catch(() => {});
    }

    /* Status poll: authoritative playback clock; skipped while dragging. */
    const poll = window.setInterval(() => {
      if (cancelled || !openRef.current || switchingRef.current || closingRef.current) return;
      if (previewRef.current != null || scrubbingRef.current) return;
      const seq = ++seqRef.current;
      invoke<PlayerStatus>("player_status")
        .then((s) => {
          if (cancelled || !s.open) return;
          if (!applyStatus(s, seq)) return;
          if (!resumedRef.current && start > 1 && s.duration > 1) {
            resumedRef.current = true;
            const target = start < s.duration - 0.5 ? start : 0;
            if (target > 0) void callStatus("player_seek", { position: target });
          }
          const now = Date.now();
          if (s.duration > 1 && (now - lastSaveRef.current > 5000 || (s.ended && !endedSavedRef.current))) {
            lastSaveRef.current = now;
            if (s.ended) endedSavedRef.current = true;
            const position = s.ended ? s.duration : s.position;
            void invoke("progress_save", {
              path,
              position: Math.round(position * 1000),
              duration: Math.round(s.duration * 1000),
            }).catch(() => {});
          }
        })
        .catch(() => {});
    }, 300);

    /* Surface rectangle tracking: window resize, fullscreen, PiP, rotation. */
    const observer = new ResizeObserver(() => syncRect());
    if (surface) observer.observe(surface);
    const onResize = () => {
      syncRect();
      scheduleSync(160);
    };
    window.addEventListener("resize", onResize);
    window.addEventListener("orientationchange", onResize);

    const onOrientationEvent = (event: Event) => {
      if (!mobile) return;
      const detail = (event as CustomEvent<{ orientation?: string }>).detail;
      if (detail?.orientation) {
        setOrientation((prev) => ({
          orientation: detail.orientation || "portrait",
          rotation: prev?.rotation ?? 0,
          mode: prev?.mode ?? "auto",
        }));
      }
      scheduleSync(80);
    };
    window.addEventListener("mf-orientation", onOrientationEvent as EventListener);

    const onBack = () => {
      if (panelRef.current) {
        apiRef.current?.openPanel(null);
        return;
      }
      void apiRef.current?.closePlayer();
    };
    window.addEventListener("mf-back", onBack);

    return () => {
      cancelled = true;
      window.clearInterval(poll);
      observer.disconnect();
      window.removeEventListener("resize", onResize);
      window.removeEventListener("orientationchange", onResize);
      window.removeEventListener("mf-orientation", onOrientationEvent as EventListener);
      window.removeEventListener("mf-back", onBack);
      void finalize();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, start, attempt]);

  /* ---------------------------------------------------------------------- */
  /* Derived helpers                                                        */
  /* ---------------------------------------------------------------------- */

  const ended = !!status?.ended;
  const showEndPrompt = ended && !promptDismissed;
  const buffering = !!status && status.open && !status.paused && !status.ended && status.duration <= 0;
  const next = nextEpisode;
  const position = preview ?? status?.position ?? 0;
  const duration = status?.duration ?? 0;
  const prevMember = series && series.index > 0 ? series.members[series.index - 1] : null;
  const canNext = !!next;
  const canPrev = !!prevMember;

  /* ---------------------------------------------------------------------- */
  /* Playback commands                                                      */
  /* ---------------------------------------------------------------------- */

  const applySpeed = async (value: number, announce = true) => {
    const speed = Math.round(clamp(value, 0.25, 4) * 100) / 100;
    updateSettings({ speed });
    const s = await callStatus("player_set_speed", { speed });
    if (s && announce) flash(`Speed ${speedLabel(s.speed)}`);
    return s;
  };

  const applyVolume = async (value: number) => {
    const volume = Math.round(clamp(value, 0, 100));
    updateSettings({ volume });
    return callStatus("player_set_volume", { volume });
  };

  const applyAspect = async (mode: AspectMode) => {
    updateSettings({ aspect: mode });
    const s = await callStatus("player_set_aspect", { mode });
    flash(`Aspect: ${ASPECT_MODES.find((m) => m.id === mode)?.label ?? mode}`);
    return s;
  };

  const cycleAspect = () => {
    const current = settingsRef.current.aspect;
    const i = ASPECT_MODES.findIndex((m) => m.id === current);
    const nextMode = ASPECT_MODES[(i + 1) % ASPECT_MODES.length].id;
    void applyAspect(nextMode);
  };

  const cycleSpeed = () => {
    const current = statusRef.current?.speed ?? 1;
    const exact = SPEED_PRESETS.findIndex((p) => Math.abs(p - current) < 0.005);
    const nextSpeed =
      exact >= 0
        ? SPEED_PRESETS[(exact + 1) % SPEED_PRESETS.length]
        : (SPEED_PRESETS.find((p) => p > current + 0.005) ?? SPEED_PRESETS[0]);
    void applySpeed(nextSpeed);
  };

  const stepSpeed = (delta: number) => {
    void applySpeed((statusRef.current?.speed ?? 1) + delta);
  };

  const togglePause = async () => {
    // At the end of a file the play button / Space starts it again.
    if (statusRef.current?.ended) {
      await replay();
      return;
    }
    const s = await callStatus("player_toggle_pause");
    if (s) showHud({ kind: "info", title: s.paused ? "Paused" : "Playing" }, 700);
    lastActivityRef.current = Date.now();
  };

  const seekBy = async (delta: number) => {
    const s = await callStatus("player_seek_relative", { delta });
    if (s) flash(`${delta > 0 ? "+" : "−"}${Math.abs(delta)} s · ${clock(s.position)}`, 1400);
    lastActivityRef.current = Date.now();
  };

  const seekTo = async (target: number) => {
    const dur = statusRef.current?.duration ?? 0;
    const pos = clamp(target, 0, dur > 0 ? dur : Math.max(0, target));
    await callStatus("player_seek", { position: pos });
  };

  const seekPercent = (fraction: number) => {
    const dur = statusRef.current?.duration ?? 0;
    if (dur > 0) void seekTo(dur * fraction);
  };

  const stepVolume = (delta: number) => {
    const cur = statusRef.current;
    const nextVol = clamp((cur?.volume ?? settingsRef.current.volume) + delta, 0, 100);
    void applyVolume(nextVol).then((s) => {
      if (s) flash(`Volume ${Math.round(s.volume)}%`, 1200);
    });
  };

  const toggleMute = async () => {
    const s = await callStatus("player_set_mute", { mute: !(statusRef.current?.muted ?? false) });
    if (s) flash(s.muted ? "Muted" : "Sound on", 1200);
  };

  const cycleTrack = async (kind: "audio" | "sub") => {
    const s = await callStatus("player_cycle_track", { kind });
    if (!s) return;
    if (kind === "sub") {
      const selected = s.subtitle.find((t) => t.selected);
      flash(selected ? `Subtitles: ${selected.lang ? selected.lang.toUpperCase() : selected.title || `track ${selected.id}`}` : "Subtitles off", 1500);
    } else {
      const selected = s.audio.find((t) => t.selected);
      if (selected) flash(`Audio: ${selected.lang ? selected.lang.toUpperCase() : selected.title || `track ${selected.id}`}`, 1500);
    }
  };

  const selectTrack = async (kind: "audio" | "sub", id: number) => {
    const s = await callStatus("player_track_select", { kind, id });
    if (kind === "sub") {
      const selected = s?.subtitle.find((t) => t.selected);
      flash(selected ? `Subtitles: ${selected.lang ? selected.lang.toUpperCase() : selected.title || `track ${selected.id}`}` : "Subtitles off", 1500);
    }
  };

  const toggleSubtitles = async () => {
    const s = await callStatus("player_toggle_subtitles");
    if (s) flash(s.subtitle.some((t) => t.selected) ? "Subtitles on" : "Subtitles off", 1400);
  };

  const adjust = async (kind: string, delta: number) => {
    await callStatus("player_adjust", { kind, delta });
    const sign = delta > 0 ? "+" : "−";
    const labels: Record<string, string> = {
      "sub-delay": "Subtitle delay",
      "audio-delay": "Audio delay",
      brightness: "Brightness",
      contrast: "Contrast",
      gamma: "Gamma",
      saturation: "Saturation",
    };
    const label = labels[kind] ?? kind;
    flash(kind.endsWith("delay") ? `${label} ${sign}${Math.abs(delta).toFixed(1)} s` : `${label} ${sign}${Math.abs(delta).toFixed(1)}`, 1300);
  };

  const frameStep = async (back: boolean) => {
    await callStatus("player_frame_step", { back });
    flash(back ? "Frame back" : "Frame forward", 900);
  };

  const chapter = async (delta: number) => {
    const s = await callStatus("player_chapter", { delta });
    if (s) flash(`${delta > 0 ? "Next" : "Previous"} chapter`, 1100);
  };

  const skip = async (kind: "intro" | "credits") => {
    await callStatus("player_skip", { kind });
    flash(kind === "intro" ? "Skipped intro" : "Skipped credits", 1200);
  };

  const reload = async () => {
    // Rebuilds the pipeline and resumes at the current position.
    const s = await callStatus("player_reload");
    if (s) {
      endedHandledRef.current = false;
      endedSavedRef.current = false;
      flash("Video pipeline reloaded");
    }
  };

  const addBookmark = async () => {
    const pos = Math.round((statusRef.current?.position ?? 0) * 1000);
    try {
      const saved = await invoke<Bookmark>("bookmark_add", { path, position: pos, note: "" });
      flash(`Bookmark saved at ${clock(saved.position_ms / 1000)}`);
    } catch (e) {
      setError(String(e));
    }
  };

  const abLoop = async () => {
    try {
      const text = await invoke<string>("player_ab_loop");
      flash(text, 2600);
    } catch (e) {
      setError(String(e));
    }
  };

  const screenshot = async () => {
    try {
      const file = await invoke<string>("player_screenshot");
      flash(`Screenshot saved · ${fileName(file)}`, 2800);
    } catch (e) {
      setError(String(e));
    }
  };

  const shareVideo = async () => {
    try {
      await invoke("media_share_file", { path });
    } catch (e) {
      flash(`Could not share: ${String(e)}`, 2600);
    }
  };

  const pushSubStyle = useCallback(() => {
    if (styleTimerRef.current) window.clearTimeout(styleTimerRef.current);
    styleTimerRef.current = window.setTimeout(() => {
      const st = settingsRef.current;
      void callStatus("player_subtitle_style", {
        size: st.subSize,
        position: st.subPos,
        color: st.subColor,
        outline: st.subOutline,
        background: st.subBackground,
        bold: st.subBold,
      });
    }, 90);
  }, [callStatus]);

  const updateSubStyle = useCallback(
    (patch: Partial<PlayerSettings>) => {
      updateSettings(patch);
      pushSubStyle();
    },
    [updateSettings, pushSubStyle],
  );

  const fixVideo = async (auto = false) => {
    if (mobile || fixingRef.current) return;
    fixingRef.current = true;
    if (auto) flash("Picture trouble — trying another video output…", 1800);
    try {
      const seq = ++seqRef.current;
      const s = await invoke<PlayerStatus>("player_fix_video");
      applyStatus(s, seq);
      setTrouble(null);
      setError(null);
      flash(`Video output: ${s.output_label || s.renderer || "fallback"}`, 2600);
    } catch (e) {
      setTrouble("Fix video could not start another output. Try Reload, or open another file.");
      setError(String(e));
    } finally {
      fixingRef.current = false;
    }
  };

  const openPanel = (tab: PanelTab | null) => {
    setPanel(tab);
    panelRef.current = tab;
    lastActivityRef.current = Date.now();
    if (tab && !chromeRef.current && !lockedRef.current) {
      chromeRef.current = true;
      setChrome(true);
    }
  };

  const togglePanel = (tab: PanelTab) => {
    openPanel(panelRef.current === tab ? null : tab);
  };

  /* ---------------------------------------------------------------------- */
  /* Fullscreen / PiP / orientation / lock                                  */
  /* ---------------------------------------------------------------------- */

  const toggleFullscreen = async () => {
    if (mobile) return;
    if (pippedRef.current) await leavePip("window");
    try {
      const win = getCurrentWindow();
      const nextOn = !fullscreenRef.current;
      await win.setFullscreen(nextOn);
      fullscreenRef.current = nextOn;
      setFullscreen(nextOn);
      updateSettings({ desktopFullscreen: nextOn });
      lastActivityRef.current = Date.now();
      if (!nextOn && !chromeRef.current) {
        chromeRef.current = true;
        setChrome(true);
      }
      flash(nextOn ? "Full screen" : "Windowed", 1200);
      scheduleSync(300);
    } catch (e) {
      setError(String(e));
    }
  };

  const togglePip = async () => {
    if (mobile) return;
    const win = getCurrentWindow();
    try {
      if (pippedRef.current) {
        await leavePip("full");
        poke();
        scheduleSync(300);
        return;
      }
      const wasFull = fullscreenRef.current || (await win.isFullscreen().catch(() => false));
      if (wasFull) {
        await win.setFullscreen(false);
        fullscreenRef.current = false;
        setFullscreen(false);
      }
      const pos = await win.outerPosition();
      const size = await win.outerSize();
      pipSavedRef.current = { x: pos.x, y: pos.y, w: size.width, h: size.height, full: wasFull };
      // The little window matches the picture's shape and the video fills it
      // edge to edge, like the phone player. Controls only sit on top; showing
      // or hiding them never resizes or moves the picture.
      const info = statusRef.current;
      const aspect = info && info.width > 0 && info.height > 0 ? info.width / info.height : 16 / 9;
      const pipW = aspect >= 1 ? 420 : Math.max(200, Math.round(420 * aspect));
      const pipH = aspect >= 1 ? Math.max(160, Math.round(420 / aspect)) : 420;
      await win.setAlwaysOnTop(true);
      await win.setDecorations(false);
      await win.setSize(new LogicalSize(pipW, pipH));
      try {
        const monitor = await currentMonitor();
        if (monitor) {
          const scale = monitor.scaleFactor || 1;
          const right = monitor.position.x + monitor.size.width;
          const bottom = monitor.position.y + monitor.size.height;
          await win.setPosition(
            new PhysicalPosition(
              Math.round(right - pipW * scale - 18 * scale),
              Math.round(bottom - pipH * scale - 60 * scale),
            ),
          );
        }
      } catch {
        /* keep the current position if the monitor is unknown */
      }
      pippedRef.current = true;
      setPipped(true);
      lastActivityRef.current = Date.now();
      flash("Picture-in-picture · press Esc or PiP to return", 2600);
      scheduleSync(300);
    } catch (e) {
      setError(String(e));
    }
  };

  const applyOrientationMode = async (mode: string, announce = true) => {
    try {
      const info = await invoke<OrientationInfo>("player_set_orientation", { mode });
      setOrientation(info);
      if (announce) flash(orientationLabel(info.mode), 1400);
      scheduleSync(80);
      return info;
    } catch (e) {
      setError(String(e));
      return null;
    }
  };

  const rotate = () => {
    const current =
      orientationRef.current?.mode ??
      (settingsRef.current.mobileOrientation === "auto"
        ? settingsRef.current.autoRotate
          ? "auto"
          : "locked"
        : settingsRef.current.mobileOrientation);
    const nextMode =
      current === "auto" ? "landscape" : current === "landscape" ? "portrait" : current === "portrait" ? "locked" : "auto";
    void applyOrientationMode(nextMode);
    lastActivityRef.current = Date.now();
  };

  const setLock = useCallback(
    (on: boolean) => {
      lockedRef.current = on;
      setLocked(on);
      if (mobile) void invoke("player_set_screen_lock", { on }).catch(() => {});
      if (on) {
        setPanel(null);
        panelRef.current = null;
        clearHud();
        clearTap();
        const cur = touchRef.current;
        if (cur?.longTimer) window.clearTimeout(cur.longTimer);
        if (cur?.longFired) void invoke("player_set_speed", { speed: cur.startSpeed }).catch(() => {});
        touchRef.current = null;
        previewRef.current = null;
        setPreview(null);
        scrubbingRef.current = false;
        setScrubbing(false);
        gestureRef.current = false;
      } else {
        lastActivityRef.current = Date.now();
        chromeRef.current = true;
        setChrome(true);
      }
    },
    [mobile, clearHud, clearTap],
  );

  /* ---------------------------------------------------------------------- */
  /* Navigation between files                                               */
  /* ---------------------------------------------------------------------- */

  const switchTo = async (nextPath: string) => {
    if (!nextPath || switchingRef.current) return;
    if (nextPath === activePathRef.current) return;
    switchingRef.current = true;
    openPanel(null);
    try {
      await finalize();
    } finally {
      switchingRef.current = false;
      cbRef.current.onNext(nextPath);
    }
  };

  const goSeries = async (key: string, focusId: number | null) => {
    openPanel(null);
    await finalize();
    if (mobile) {
      await invoke("player_fullscreen", { on: false }).catch(() => {});
    } else {
      if (pippedRef.current) await leavePip("window");
      try {
        const win = getCurrentWindow();
        if (await win.isFullscreen()) await win.setFullscreen(false);
      } catch {
        /* ignore */
      }
    }
    cbRef.current.onGoSeries(key, focusId);
  };

  const closePlayer = useCallback(async () => {
    if (closingRef.current) return;
    closingRef.current = true;
    try {
      await finalize();
      if (mobile) {
        await invoke("player_fullscreen", { on: false }).catch(() => {});
        await invoke("player_set_screen_lock", { on: false }).catch(() => {});
      } else {
        if (pippedRef.current) await leavePip("window");
        try {
          const win = getCurrentWindow();
          if (await win.isFullscreen()) await win.setFullscreen(false);
        } catch {
          /* the window may already be gone */
        }
      }
    } finally {
      cbRef.current.onClose();
    }
  }, [mobile, finalize, leavePip]);

  const replay = async () => {
    setPromptDismissed(false);
    promptDismissedRef.current = false;
    endedHandledRef.current = false;
    endedSavedRef.current = false;
    // Reload rebuilds the pipeline in place, then jump back to the start and
    // make sure playback is running again.
    await callStatus("player_reload");
    const s = await callStatus("player_seek", { position: 0 });
    if (s && s.paused) await callStatus("player_toggle_pause");
    flash("Replaying from the beginning");
    poke();
  };

  /* ---------------------------------------------------------------------- */
  /* End-of-episode prompt + auto advance                                   */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    if (!status) return;
    if (!status.ended) {
      endedHandledRef.current = false;
      if (promptDismissedRef.current) {
        promptDismissedRef.current = false;
        setPromptDismissed(false);
      }
      return;
    }
    lastActivityRef.current = Date.now();
    if (!chromeRef.current && !lockedRef.current) {
      chromeRef.current = true;
      setChrome(true);
    }
    if (!endedHandledRef.current) {
      endedHandledRef.current = true;
      setCountdown(10);
    }
  }, [status?.ended]);

  useEffect(() => {
    if (showEndPrompt && next) setCountdown(10);
  }, [showEndPrompt, next?.path]);

  useEffect(() => {
    if (!showEndPrompt || !next || !settings.autoPlayNext || panel) return;
    if (countdown <= 0) {
      void switchTo(next.path);
      return;
    }
    const id = window.setTimeout(() => setCountdown((c) => c - 1), 1000);
    return () => window.clearTimeout(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [showEndPrompt, next, settings.autoPlayNext, countdown, panel]);

  /* ---------------------------------------------------------------------- */
  /* Auto-hide timers                                                       */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    const tick = () => {
      if (switchingRef.current || closingRef.current || !openRef.current) return;
      const st = statusRef.current;
      const now = Date.now();
      if (!chromeRef.current) return;
      if (panelRef.current || gestureRef.current || scrubbingRef.current || lockedRef.current || previewRef.current != null) {
        lastActivityRef.current = now;
        return;
      }
      if (!st || st.paused || st.ended) return;
      if (mobile) {
        if (now - lastActivityRef.current > settingsRef.current.autoHideMs) {
          chromeRef.current = false;
          setChrome(false);
        }
      } else {
        // Desktop hides the controls in windowed, fullscreen and PiP alike;
        // a mouse move or key brings them back without touching fullscreen.
        if (now - lastActivityRef.current > settingsRef.current.inactivityMs) {
          chromeRef.current = false;
          setChrome(false);
        }
      }
    };
    const id = window.setInterval(tick, 180);
    return () => window.clearInterval(id);
  }, [mobile]);

  /* Pausing shows the controls again so they are never hidden while parked. */
  useEffect(() => {
    if (!status) return;
    if (status.paused || status.ended) {
      lastActivityRef.current = Date.now();
      if (!chromeRef.current && !lockedRef.current) {
        chromeRef.current = true;
        setChrome(true);
      }
    }
  }, [status?.paused, status?.ended]);

  /* ---------------------------------------------------------------------- */
  /* Desktop picture watchdog (black or frozen output → Fix video)          */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    if (mobile) return;
    let blackSince = 0;
    let stall = { pos: -1, since: Date.now() };
    let autoFixes = 0;
    let reporting = false;
    const id = window.setInterval(() => {
      const s = statusRef.current;
      if (
        !s ||
        !openRef.current ||
        !s.open ||
        s.paused ||
        s.ended ||
        s.duration < 1 ||
        s.position < 0.3 ||
        switchingRef.current ||
        fixingRef.current
      ) {
        blackSince = 0;
        stall = { pos: -1, since: Date.now() };
        return;
      }
      const now = Date.now();
      const isBlack = s.audio_live && !s.video_live;
      if (isBlack) {
        if (!blackSince) blackSince = now;
      } else {
        blackSince = 0;
      }
      if (stall.pos < 0 || Math.abs(s.position - stall.pos) > 0.2) {
        stall.pos = s.position;
        stall.since = now;
      }
      if (!isBlack && s.video_live && now - stall.since < 1500) reporting = false;
      const blackFor = blackSince ? now - blackSince : 0;
      const stalledFor = now - stall.since;
      const bad = blackFor > 3000 || (s.width > 0 && stalledFor > 4000);
      if (!bad) return;
      if (autoFixes < 2) {
        autoFixes += 1;
        void fixVideo(true);
      } else if (!reporting) {
        reporting = true;
        setTrouble(
          isBlack
            ? "Sound is playing but the picture is black. The player already tried another output — press Fix video to try again."
            : "The picture is frozen. The player already tried another output — press Fix video to try again.",
        );
      }
    }, 1000);
    return () => window.clearInterval(id);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [path, mobile]);

  /* ---------------------------------------------------------------------- */
  /* Mobile gestures: tap / double tap / swipe / long-press speed           */
  /* ---------------------------------------------------------------------- */

  const commitPreview = (target: number) => {
    previewRef.current = null;
    setPreview(null);
    scrubbingRef.current = false;
    setScrubbing(false);
    void callStatus("player_seek", { position: target });
  };

  const doubleTapSeek = (dir: -1 | 1) => {
    const st = statusRef.current;
    const step = settingsRef.current.doubleTapSeekSec;
    const dur = st?.duration ?? 0;
    const now = Date.now();
    const acc = dblRef.current;
    if (acc.dir === dir && now < acc.expires) {
      acc.total += step;
    } else {
      acc.dir = dir;
      acc.total = step;
      acc.base = st?.position ?? 0;
    }
    acc.expires = now + Math.max(700, settingsRef.current.doubleTapMs * 2);
    const raw = acc.base + dir * acc.total;
    const predicted = clamp(raw, 0, dur > 0 ? dur : Math.max(0, raw));
    showHud(
      {
        kind: "double",
        title: `${dir > 0 ? "+" : "−"}${acc.total} seconds`,
        detail: `${dir > 0 ? "Forward to" : "Back to"} ${clock(predicted)}`,
        value: dur > 0 ? predicted / dur : undefined,
      },
      1500,
    );
    void callStatus("player_seek_relative", { delta: dir * step }).then((s) => {
      if (s) acc.base = s.position - dir * acc.total;
    });
  };

  function onSurfacePointerDown(e: ReactPointerEvent<HTMLDivElement>) {
    if (!mobile || lockedRef.current) return;
    if (e.pointerType === "mouse" && e.button !== 0) return;
    if (touchRef.current) return;
    const rect = surfaceRef.current?.getBoundingClientRect();
    if (!rect) return;
    const st = statusRef.current;
    const cur: TouchState = {
      id: e.pointerId,
      x: e.clientX,
      y: e.clientY,
      mode: "none",
      startPos: st?.position ?? 0,
      startVol: st?.volume ?? settingsRef.current.volume,
      startBright: brightnessRef.current,
      startSpeed: st?.speed ?? 1,
      target: st?.position ?? 0,
      rect,
      decided: false,
      moved: false,
      longFired: false,
      longTimer: null,
      wasChrome: chromeRef.current,
      lastCall: 0,
    };
    cur.longTimer = window.setTimeout(() => {
      const live = touchRef.current;
      if (!live || live.id !== cur.id || live.moved || live.mode !== "none") return;
      const current = statusRef.current;
      if (!current || current.ended || lockedRef.current) return;
      live.longFired = true;
      live.mode = "speed";
      clearTap();
      gestureRef.current = true;
      const target = clamp(settingsRef.current.longPressSpeed, 1, 4);
      showHud(
        {
          kind: "speed",
          title: `${speedLabel(target)} speed`,
          detail: target > 1 ? "Release to go back to normal" : "Hold to keep this speed",
        },
        0,
      );
      void callStatus("player_set_speed", { speed: target });
    }, 420);
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      /* older webviews */
    }
    touchRef.current = cur;
  }

  function onSurfacePointerMove(e: ReactPointerEvent<HTMLDivElement>) {
    if (!mobile) return;
    const cur = touchRef.current;
    if (!cur || cur.id !== e.pointerId) return;
    const dx = e.clientX - cur.x;
    const dy = e.clientY - cur.y;
    const dist = Math.hypot(dx, dy);
    const st = settingsRef.current;
    if (cur.mode === "speed") return;
    if (cur.decided && cur.mode === "none") return;
    if (cur.mode === "none") {
      const threshold = 12 / clamp(st.gestureSensitivity || 1, 0.4, 2.5);
      if (dist < threshold) return;
      if (cur.longTimer) {
        window.clearTimeout(cur.longTimer);
        cur.longTimer = null;
      }
      if (cur.longFired) return;
      cur.moved = true;
      cur.decided = true;
      clearTap();
      const leftSide = cur.x - cur.rect.left < cur.rect.width / 2;
      if (Math.abs(dx) > Math.abs(dy)) {
        cur.mode = st.swipeSeek ? "seek" : "none";
      } else if (leftSide) {
        cur.mode = st.brightnessGesture ? "brightness" : "none";
      } else {
        cur.mode = st.volumeGesture ? "volume" : "none";
      }
      if (cur.mode === "none") return;
      gestureRef.current = true;
    }
    const now = Date.now();
    const sens = clamp(st.gestureSensitivity || 1, 0.4, 2.5);
    const width = Math.max(cur.rect.width, 1);
    const height = Math.max(cur.rect.height, 1);
    if (cur.mode === "seek") {
      const dur = statusRef.current?.duration ?? 0;
      if (dur <= 0) return;
      const span = Math.min(dur, 300);
      const target = clamp(cur.startPos + (dx / width) * span * sens, 0, dur);
      cur.target = target;
      previewRef.current = target;
      scrubbingRef.current = true;
      setScrubbing(true);
      setPreview(target);
      showHud(
        {
          kind: "seek",
          title: `${target >= cur.startPos ? "+" : "−"}${clock(Math.abs(target - cur.startPos))}`,
          detail: `${clock(target)} / ${clock(dur)}`,
          value: dur > 0 ? target / dur : 0,
        },
        0,
      );
    } else if (cur.mode === "volume") {
      const value = clamp(cur.startVol + (-dy / height) * 100 * sens, 0, 100);
      cur.target = value;
      showHud({ kind: "volume", title: `Volume ${Math.round(value)}%`, value: value / 100 }, 0);
      if (now - cur.lastCall > 90) {
        cur.lastCall = now;
        void callStatus("player_set_volume", { volume: Math.round(value) });
      }
    } else if (cur.mode === "brightness") {
      const value = clamp(cur.startBright + (-dy / height) * 100 * sens, 5, 100);
      cur.target = value;
      brightnessRef.current = value;
      showHud({ kind: "brightness", title: `Brightness ${Math.round(value)}%`, value: value / 100 }, 0);
      if (now - cur.lastCall > 90) {
        cur.lastCall = now;
        void invoke("player_set_brightness", { value }).catch(() => {});
      }
    }
  }

  function onSurfacePointerUp(e: ReactPointerEvent<HTMLDivElement>) {
    const cur = touchRef.current;
    if (!cur || cur.id !== e.pointerId) return;
    touchRef.current = null;
    if (cur.longTimer) {
      window.clearTimeout(cur.longTimer);
      cur.longTimer = null;
    }
    const now = Date.now();
    lastActivityRef.current = now;
    if (cur.longFired) {
      gestureRef.current = false;
      clearHud();
      // Put back the speed that was active before the long press.
      void callStatus("player_set_speed", { speed: cur.startSpeed });
      return;
    }
    if (cur.moved) {
      if (cur.mode === "seek") {
        gestureRef.current = false;
        clearHud();
        commitPreview(cur.target);
      } else if (cur.mode === "volume") {
        gestureRef.current = false;
        clearHud();
        const value = Math.round(cur.target);
        updateSettings({ volume: value });
        void callStatus("player_set_volume", { volume: value });
        flash(`Volume ${value}%`, 1300);
      } else if (cur.mode === "brightness") {
        gestureRef.current = false;
        clearHud();
        void invoke("player_set_brightness", { value: cur.target }).catch(() => {});
        flash(`Brightness ${Math.round(cur.target)}%`, 1300);
      }
      return;
    }

    /* Tap or double tap. */
    const tap = tapRef.current;
    const isDouble =
      tap.last > 0 &&
      now - tap.last < settingsRef.current.doubleTapMs &&
      Math.abs(e.clientX - tap.x) < 90 &&
      Math.abs(e.clientY - tap.y) < 90;
    if (isDouble) {
      if (tap.timer != null) window.clearTimeout(tap.timer);
      tap.timer = null;
      tap.last = 0;
      const frac = (e.clientX - cur.rect.left) / Math.max(cur.rect.width, 1);
      if (frac < 0.35) {
        doubleTapSeek(-1);
      } else if (frac > 0.65) {
        doubleTapSeek(1);
      } else {
        void callStatus("player_toggle_pause").then((s) => {
          if (s) showHud({ kind: "info", title: s.paused ? "Paused" : "Playing" }, 800);
        });
      }
      return;
    }
    tap.last = now;
    tap.x = e.clientX;
    tap.y = e.clientY;
    if (tap.timer != null) window.clearTimeout(tap.timer);
    const wasChrome = cur.wasChrome;
    tap.timer = window.setTimeout(
      () => {
        tap.timer = null;
        tap.last = 0;
        if (lockedRef.current) return;
        lastActivityRef.current = Date.now();
        if (wasChrome) {
          chromeRef.current = false;
          setChrome(false);
        } else {
          chromeRef.current = true;
          setChrome(true);
        }
      },
      Math.max(260, settingsRef.current.doubleTapMs + 30),
    );
  }

  function onSurfacePointerCancel(e: ReactPointerEvent<HTMLDivElement>) {
    const cur = touchRef.current;
    if (!cur || cur.id !== e.pointerId) return;
    touchRef.current = null;
    if (cur.longTimer) {
      window.clearTimeout(cur.longTimer);
      cur.longTimer = null;
    }
    if (cur.longFired) {
      gestureRef.current = false;
      clearHud();
      void callStatus("player_set_speed", { speed: cur.startSpeed });
      return;
    }
    if (cur.moved) {
      gestureRef.current = false;
      clearHud();
      if (cur.mode === "seek") {
        previewRef.current = null;
        setPreview(null);
        scrubbingRef.current = false;
        setScrubbing(false);
      } else if (cur.mode === "volume") {
        void callStatus("player_set_volume", { volume: Math.round(cur.target) });
      } else if (cur.mode === "brightness") {
        void invoke("player_set_brightness", { value: cur.target }).catch(() => {});
      }
    }
  }

  /* Desktop surface: click = play/pause (after the double-click window),
     double-click = fullscreen. */
  function onSurfaceClick() {
    if (mobile) return;
    if (clickTimerRef.current) return;
    clickTimerRef.current = window.setTimeout(() => {
      clickTimerRef.current = null;
      void togglePause();
    }, 240);
  }

  function onSurfaceDoubleClick() {
    if (mobile) return;
    if (clickTimerRef.current) {
      window.clearTimeout(clickTimerRef.current);
      clickTimerRef.current = null;
    }
    void toggleFullscreen();
  }

  /* ---------------------------------------------------------------------- */
  /* Action table shared with the keyboard listener                         */
  /* ---------------------------------------------------------------------- */

  const nextEp = () => {
    const target = nextRef.current;
    if (target) void switchTo(target.path);
  };
  const prevEp = () => {
    const ctx = seriesRef.current;
    if (!ctx || ctx.index <= 0) return;
    const member = ctx.members[ctx.index - 1];
    if (member) void switchTo(member.path);
  };

  apiRef.current = {
    togglePause: () => void togglePause(),
    seekBy: (delta) => void seekBy(delta),
    seekPercent,
    stepVolume,
    toggleMute: () => void toggleMute(),
    toggleFullscreen: () => void toggleFullscreen(),
    cycleSpeed,
    stepSpeed,
    reload: () => void reload(),
    addBookmark: () => void addBookmark(),
    frameStep: (back) => void frameStep(back),
    chapter: (delta) => void chapter(delta),
    skip: (kind) => void skip(kind),
    adjust: (kind, delta) => void adjust(kind, delta),
    cycleAspect,
    togglePip: () => void togglePip(),
    exitPip: () => {
      if (pippedRef.current) void leavePip("full").then(() => { poke(); scheduleSync(280); });
    },
    screenshot: () => void screenshot(),
    cycleTrack: (kind) => void cycleTrack(kind),
    toggleSubtitles: () => void toggleSubtitles(),
    openPanel,
    togglePanel,
    nextEpisode: nextEp,
    prevEpisode: prevEp,
    closePlayer: () => void closePlayer(),
    playPath: (nextPath) => void switchTo(nextPath),
    poke,
  };

  /* ---------------------------------------------------------------------- */
  /* Keyboard shortcuts (desktop)                                           */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    if (mobile) return;
    const onKey = (event: KeyboardEvent) => {
      const api = apiRef.current;
      if (!api) return;
      if (isEditableTarget(event.target) || isControlActivation(event)) return;
      if (event.key === "Escape") {
        event.preventDefault();
        if (panelRef.current) {
          api.openPanel(null);
          return;
        }
        if (pippedRef.current) {
          api.exitPip();
          return;
        }
        if (fullscreenRef.current) {
          api.toggleFullscreen();
          return;
        }
        api.closePlayer();
        return;
      }
      if (/^[0-9]$/.test(event.key) && !event.ctrlKey && !event.altKey && !event.metaKey) {
        event.preventDefault();
        api.seekPercent(Number(event.key) / 10);
        return;
      }
      const combo = comboFromEvent(event);
      const bindings = resolveBindings(settingsRef.current.shortcuts);
      const action = actionForCombo(bindings, combo);
      if (!action) return;
      event.preventDefault();
      if (event.repeat) {
        const repeatable =
          action.startsWith("seek") ||
          action.startsWith("volume") ||
          action.startsWith("speed") ||
          action === "subDelayDown" ||
          action === "subDelayUp" ||
          action === "frameBack" ||
          action === "frameForward" ||
          action === "chapterBack" ||
          action === "chapterForward" ||
          action === "cycleAspect" ||
          action === "stepVolume";
        if (!repeatable) return;
      }
      api.poke();
      switch (action) {
        case "playPause":
          api.togglePause();
          break;
        case "speedCycle":
          api.cycleSpeed();
          break;
        case "speedDown":
          api.stepSpeed(-0.25);
          break;
        case "speedUp":
          api.stepSpeed(0.25);
          break;
        case "reload":
          api.reload();
          break;
        case "addBookmark":
          api.addBookmark();
          break;
        case "seekBack":
          api.seekBy(-10);
          break;
        case "seekForward":
          api.seekBy(10);
          break;
        case "seekBackLong":
          api.seekBy(-60);
          break;
        case "seekForwardLong":
          api.seekBy(60);
          break;
        case "seekStart":
          api.seekPercent(0);
          break;
        case "seekEnd":
          api.seekPercent(0.995);
          break;
        case "frameBack":
          api.frameStep(true);
          break;
        case "frameForward":
          api.frameStep(false);
          break;
        case "chapterBack":
          api.chapter(-1);
          break;
        case "chapterForward":
          api.chapter(1);
          break;
        case "skipCredits":
          api.skip("credits");
          break;
        case "volumeUp":
          api.stepVolume(5);
          break;
        case "volumeDown":
          api.stepVolume(-5);
          break;
        case "toggleMute":
          api.toggleMute();
          break;
        case "toggleFullscreen":
          api.toggleFullscreen();
          break;
        case "cycleAspect":
          api.cycleAspect();
          break;
        case "togglePip":
          api.togglePip();
          break;
        case "screenshot":
          api.screenshot();
          break;
        case "cycleAudio":
          api.cycleTrack("audio");
          break;
        case "cycleSubtitle":
          api.cycleTrack("sub");
          break;
        case "toggleSubtitles":
          api.toggleSubtitles();
          break;
        case "subDelayDown":
          api.adjust("sub-delay", -0.1);
          break;
        case "subDelayUp":
          api.adjust("sub-delay", 0.1);
          break;
        case "panelEpisodes":
          api.togglePanel("episodes");
          break;
        case "panelInfo":
          api.togglePanel("info");
          break;
        case "panelHelp":
          api.togglePanel("help");
          break;
        case "nextEpisode":
          api.nextEpisode();
          break;
        case "prevEpisode":
          api.prevEpisode();
          break;
        default:
          break;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [mobile]);

  /* ---------------------------------------------------------------------- */
  /* Cleanup transient timers on unmount                                    */
  /* ---------------------------------------------------------------------- */

  useEffect(() => {
    return () => {
      for (const timer of [noteTimerRef.current, hudTimerRef.current, styleTimerRef.current, clickTimerRef.current]) {
        if (timer != null) window.clearTimeout(timer);
      }
      const tap = tapRef.current;
      if (tap.timer != null) window.clearTimeout(tap.timer);
      const cur = touchRef.current;
      if (cur?.longTimer) window.clearTimeout(cur.longTimer);
    };
  }, []);

  /* ---------------------------------------------------------------------- */
  /* Render                                                                 */
  /* ---------------------------------------------------------------------- */

  const showChrome = chrome && !locked;
  const hideCursor = !showChrome && !!status && !status.paused && !status.ended;
  const idleClass = hideCursor ? " is-idle" : "";

  return (
    <div
      ref={rootRef}
      className={"mfp-root" + (mobile ? " is-mobile" : "") + (pipped ? " is-pip" : "") + (showChrome ? "" : " is-chrome-hidden") + idleClass}
      onPointerMove={(e) => {
        if ((!mobile || e.pointerType === "mouse") && !lockedRef.current) poke();
      }}
      onPointerDownCapture={(e) => {
        if ((!mobile || e.pointerType === "mouse") && !lockedRef.current) poke();
      }}
      onContextMenu={(e) => {
        // Long-press on touch must not open the browser context menu mid-gesture.
        if (mobile) e.preventDefault();
      }}
    >
      {/* Fixed, full-bleed video hole. Never resized by chrome or panels. */}
      <div
        ref={surfaceRef}
        className="mfp-surface"
        onPointerDown={mobile ? onSurfacePointerDown : undefined}
        onPointerMove={mobile ? onSurfacePointerMove : undefined}
        onPointerUp={mobile ? onSurfacePointerUp : undefined}
        onPointerCancel={mobile ? onSurfacePointerCancel : undefined}
        onClick={mobile ? undefined : onSurfaceClick}
        onDoubleClick={mobile ? undefined : onSurfaceDoubleClick}
        aria-hidden="true"
      />

      <ControlsOverlay
        mobile={mobile}
        status={status}
        series={series}
        queueCount={queueCount}
        settings={settings}
        aspect={settings.aspect}
        chrome={showChrome}
        fullscreen={fullscreen}
        pipped={pipped}
        locked={locked}
        orientation={orientation}
        hud={hud}
        note={note}
        error={error}
        trouble={trouble}
        buffering={buffering}
        next={next}
        countdown={countdown}
        ended={ended}
        showEndPrompt={showEndPrompt}
        position={position}
        duration={duration}
        path={path}
        canPrev={canPrev}
        canNext={canNext}
        onChromeActivity={() => {
          lastActivityRef.current = Date.now();
        }}
        onPreview={(pos) => {
          previewRef.current = pos;
          setPreview(pos);
        }}
        onCommitSeek={(pos) => {
          previewRef.current = null;
          setPreview(null);
          scrubbingRef.current = false;
          setScrubbing(false);
          void callStatus("player_seek", { position: pos });
        }}
        onScrubbingChange={(on) => {
          scrubbingRef.current = on;
          setScrubbing(on);
          if (!on) {
            previewRef.current = null;
            setPreview(null);
          }
          lastActivityRef.current = Date.now();
        }}
        onTogglePause={() => void togglePause()}
        onSeekBy={(delta) => void seekBy(delta)}
        onPrevEpisode={prevEp}
        onNextEpisode={nextEp}
        onSetVolume={(value) => void applyVolume(value)}
        onSetVolumeCommit={(value) => void applyVolume(value)}
        onToggleMute={() => void toggleMute()}
        onOpenPanel={openPanel}
        onToggleFullscreen={() => void toggleFullscreen()}
        onTogglePip={() => void togglePip()}
        onToggleLock={() => setLock(!lockedRef.current)}
        onRotate={rotate}
        onClose={() => void closePlayer()}
        onPlayPath={(p) => {
          if (p !== path) void switchTo(p);
          else {
            setPromptDismissed(true);
            promptDismissedRef.current = true;
          }
        }}
        onDismissEnd={() => {
          setPromptDismissed(true);
          promptDismissedRef.current = true;
          lastActivityRef.current = Date.now();
        }}
        onReplay={() => void replay()}
        onFixVideo={() => void fixVideo(false)}
        onShowDetails={() => openPanel("info")}
        onRetryOpen={() => setAttempt((n) => n + 1)}
      />

      {panel && status && (
        <Panels
          tab={panel}
          onTab={openPanel}
          onClose={() => openPanel(null)}
          mobile={mobile}
          path={path}
          status={status}
          aspect={settings.aspect}
          speed={status.speed || settings.speed}
          settings={settings}
          series={series}
          queueCount={queueCount}
          onPlayPath={(p) => {
            openPanel(null);
            void switchTo(p);
          }}
          onGoSeries={(key, focusId) => {
            void goSeries(key, focusId);
          }}
          onSeek={(seconds) => void seekTo(seconds)}
          onSetAspect={(mode) => void applyAspect(mode)}
          onSetSpeed={(value) => void applySpeed(value)}
          onTogglePause={() => void togglePause()}
          onToggleMute={() => void toggleMute()}
          onCycleTrack={(kind) => void cycleTrack(kind)}
          onToggleSubtitles={() => void toggleSubtitles()}
          onSelectTrack={(kind, id) => void selectTrack(kind, id)}
          onAdjust={(kind, delta) => void adjust(kind, delta)}
          onFixVideo={() => void fixVideo(false)}
          onReload={() => void reload()}
          onScreenshot={() => void screenshot()}
          onShare={() => void shareVideo()}
          onAbLoop={() => void abLoop()}
          onSkipCredits={() => void skip("credits")}
          onUpdateSubStyle={updateSubStyle}
          onRefreshStatus={() => void callStatus("player_status")}
          onFlash={flash}
          onError={(message) => setError(message)}
        />
      )}
    </div>
  );
}
