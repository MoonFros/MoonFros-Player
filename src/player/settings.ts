/// Persisted player preferences. One versioned record in localStorage
/// ("mf.player.v1") shared by the desktop and Android players. The legacy
/// individual keys (mf.aspect, mf.subSize, mf.subPos) are still mirrored so
/// older builds and the rest of the app keep working after a downgrade.

import { ASPECT_MODES, SPEED_PRESETS, type AspectMode } from "./types";
import { clamp } from "./util";

export type MobileOrientationPref = "auto" | "portrait" | "landscape";

export type PlayerSettings = {
  /* Playback (shared) */
  aspect: AspectMode;
  speed: number;
  volume: number;
  autoPlayNext: boolean;
  /* Subtitle look (shared) */
  subSize: number;
  subPos: number;
  subColor: string;
  subOutline: string;
  subBackground: string;
  subBold: boolean;
  /* Desktop */
  desktopFullscreen: boolean;
  inactivityMs: number;
  /* Android */
  mobileOrientation: MobileOrientationPref;
  autoRotate: boolean;
  lockOnStart: boolean;
  keepAwake: boolean;
  autoHideMs: number;
  doubleTapSeekSec: number;
  doubleTapMs: number;
  gestureSensitivity: number;
  swipeSeek: boolean;
  volumeGesture: boolean;
  brightnessGesture: boolean;
  longPressSpeed: number;
  /* Desktop keyboard overrides: action id -> combos. Missing = defaults. */
  shortcuts: Record<string, string[]>;
};

export const PLAYER_SETTINGS_KEY = "mf.player.v1";

export const DEFAULT_PLAYER_SETTINGS: PlayerSettings = {
  aspect: "fit",
  speed: 1,
  volume: 80,
  autoPlayNext: true,
  subSize: 55,
  subPos: 90,
  subColor: "#ffffff",
  subOutline: "#000000",
  subBackground: "#99000000",
  subBold: false,
  desktopFullscreen: false,
  inactivityMs: 2800,
  mobileOrientation: "auto",
  autoRotate: true,
  lockOnStart: false,
  keepAwake: true,
  autoHideMs: 3000,
  doubleTapSeekSec: 10,
  doubleTapMs: 320,
  gestureSensitivity: 1,
  swipeSeek: true,
  volumeGesture: true,
  brightnessGesture: true,
  longPressSpeed: 2,
  shortcuts: {},
};

const HEX_COLOR = /^#[0-9a-fA-F]{6}$/;
const ARGB_COLOR = /^#[0-9a-fA-F]{8}$/;

function bool(value: unknown, fallback: boolean): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function num(value: unknown, fallback: number, min: number, max: number): number {
  return typeof value === "number" && Number.isFinite(value) ? clamp(value, min, max) : fallback;
}

function sanitizeShortcuts(value: unknown): Record<string, string[]> {
  if (!value || typeof value !== "object") return {};
  const out: Record<string, string[]> = {};
  for (const [id, list] of Object.entries(value as Record<string, unknown>)) {
    if (!Array.isArray(list)) continue;
    const clean = list.filter((item): item is string => typeof item === "string" && item.length > 0 && item.length < 40);
    out[id] = [...new Set(clean)];
  }
  return out;
}

export function normalizePlayerSettings(raw: unknown): PlayerSettings {
  const value = (raw && typeof raw === "object" ? raw : {}) as Partial<PlayerSettings>;
  const d = DEFAULT_PLAYER_SETTINGS;
  const aspect = ASPECT_MODES.some((m) => m.id === value.aspect) ? (value.aspect as AspectMode) : d.aspect;
  const speedRaw = num(value.speed, d.speed, 0.25, 4);
  // Snap to a preset when close, so the menu highlight matches playback.
  const speed = SPEED_PRESETS.find((p) => Math.abs(p - speedRaw) < 0.005) ?? Math.round(speedRaw * 100) / 100;
  const orientation: MobileOrientationPref =
    value.mobileOrientation === "portrait" || value.mobileOrientation === "landscape"
      ? value.mobileOrientation
      : "auto";
  return {
    aspect,
    speed,
    volume: Math.round(num(value.volume, d.volume, 0, 130)),
    autoPlayNext: bool(value.autoPlayNext, d.autoPlayNext),
    subSize: Math.round(num(value.subSize, d.subSize, 20, 120)),
    subPos: Math.round(num(value.subPos, d.subPos, 0, 100)),
    subColor: typeof value.subColor === "string" && HEX_COLOR.test(value.subColor) ? value.subColor : d.subColor,
    subOutline: typeof value.subOutline === "string" && HEX_COLOR.test(value.subOutline) ? value.subOutline : d.subOutline,
    subBackground:
      typeof value.subBackground === "string" && ARGB_COLOR.test(value.subBackground) ? value.subBackground : d.subBackground,
    subBold: bool(value.subBold, d.subBold),
    desktopFullscreen: bool(value.desktopFullscreen, d.desktopFullscreen),
    inactivityMs: Math.round(num(value.inactivityMs, d.inactivityMs, 800, 15000)),
    mobileOrientation: orientation,
    autoRotate: bool(value.autoRotate, d.autoRotate),
    lockOnStart: bool(value.lockOnStart, d.lockOnStart),
    keepAwake: bool(value.keepAwake, d.keepAwake),
    autoHideMs: Math.round(num(value.autoHideMs, d.autoHideMs, 800, 15000)),
    doubleTapSeekSec: Math.round(num(value.doubleTapSeekSec, d.doubleTapSeekSec, 5, 60)),
    doubleTapMs: Math.round(num(value.doubleTapMs, d.doubleTapMs, 180, 600)),
    gestureSensitivity: Math.round(num(value.gestureSensitivity, d.gestureSensitivity, 0.4, 2.5) * 20) / 20,
    swipeSeek: bool(value.swipeSeek, d.swipeSeek),
    volumeGesture: bool(value.volumeGesture, d.volumeGesture),
    brightnessGesture: bool(value.brightnessGesture, d.brightnessGesture),
    longPressSpeed: Math.round(num(value.longPressSpeed, d.longPressSpeed, 1, 4) * 20) / 20,
    shortcuts: sanitizeShortcuts(value.shortcuts),
  };
}

export function loadPlayerSettings(): PlayerSettings {
  try {
    const raw = window.localStorage.getItem(PLAYER_SETTINGS_KEY);
    if (raw) return normalizePlayerSettings(JSON.parse(raw));
    // First run of the new settings record: adopt the legacy saved values.
    const legacy: Partial<PlayerSettings> = {};
    const aspect = window.localStorage.getItem("mf.aspect");
    if (aspect && ASPECT_MODES.some((m) => m.id === aspect)) legacy.aspect = aspect as AspectMode;
    const size = Number(window.localStorage.getItem("mf.subSize"));
    if (Number.isFinite(size) && size >= 20 && size <= 120) legacy.subSize = size;
    const pos = Number(window.localStorage.getItem("mf.subPos"));
    if (Number.isFinite(pos) && pos >= 0 && pos <= 100) legacy.subPos = pos;
    return normalizePlayerSettings(legacy);
  } catch {
    return { ...DEFAULT_PLAYER_SETTINGS, shortcuts: {} };
  }
}

export function persistPlayerSettings(settings: PlayerSettings): void {
  try {
    window.localStorage.setItem(PLAYER_SETTINGS_KEY, JSON.stringify(settings));
    window.localStorage.setItem("mf.aspect", settings.aspect);
    window.localStorage.setItem("mf.subSize", String(settings.subSize));
    window.localStorage.setItem("mf.subPos", String(settings.subPos));
  } catch {
    /* storage may be unavailable; the session still works in memory */
  }
}

/// Broadcast so an already-mounted panel (or another component) can react.
export const PLAYER_SETTINGS_EVENT = "mf-player-settings";

export function savePlayerSettings(next: PlayerSettings): PlayerSettings {
  const clean = normalizePlayerSettings(next);
  persistPlayerSettings(clean);
  try {
    window.dispatchEvent(new CustomEvent<PlayerSettings>(PLAYER_SETTINGS_EVENT, { detail: clean }));
  } catch {
    /* ignore */
  }
  return clean;
}

export function patchPlayerSettings(patch: Partial<PlayerSettings>): PlayerSettings {
  return savePlayerSettings({ ...loadPlayerSettings(), ...patch });
}
