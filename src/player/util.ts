/// Small pure helpers shared by the player components.

import type { Track } from "./types";

export function pad2(n: number): string {
  return Math.trunc(Math.max(0, n)).toString().padStart(2, "0");
}

/// 1:05, 12:05, 1:02:05. Negative or bad values render as 0:00.
export function clock(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const s = Math.floor(sec % 60);
  const m = Math.floor(sec / 60) % 60;
  const h = Math.floor(sec / 3600);
  return h > 0 ? `${h}:${pad2(m)}:${pad2(s)}` : `${m}:${pad2(s)}`;
}

export function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

export function trackName(track: Track): string {
  const lang = track.lang ? track.lang.toUpperCase() : "Track";
  return track.title ? `${lang} · ${track.title}` : lang;
}

export function episodeCode(season: number | null | undefined, episode: number | null | undefined): string {
  if (season == null || episode == null) return "";
  return `S${pad2(season)}E${pad2(episode)}`;
}

/// Reads one saved number from local storage, falling back when missing or bad.
export function savedNumber(key: string, fallback: number, min: number, max: number): number {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw == null) return fallback;
    const value = Number(raw);
    return Number.isFinite(value) && value >= min && value <= max ? value : fallback;
  } catch {
    return fallback;
  }
}

/// Bitrate in bits/s -> "4.2 Mbps" / "640 kbps".
export function bitrateLabel(bitsPerSecond: number): string {
  if (!Number.isFinite(bitsPerSecond) || bitsPerSecond <= 0) return "—";
  if (bitsPerSecond >= 1_000_000) return `${(bitsPerSecond / 1_000_000).toFixed(2)} Mbps`;
  return `${Math.round(bitsPerSecond / 1000)} kbps`;
}

export function channelsLabel(count: number): string {
  if (!Number.isFinite(count) || count <= 0) return "—";
  if (count === 1) return "Mono (1.0)";
  if (count === 2) return "Stereo (2.0)";
  if (count === 6) return "5.1 surround";
  if (count === 8) return "7.1 surround";
  return `${count} channels`;
}

/// "#rrggbb" / "#aarrggbb" -> { hex: "rrggbb", alpha: 0..1 }. Falls back to black.
export function splitArgb(value: string): { hex: string; alpha: number } {
  const raw = (value || "").trim().replace(/^#/, "");
  if (/^[0-9a-fA-F]{8}$/.test(raw)) {
    return { hex: `#${raw.slice(2).toLowerCase()}`, alpha: parseInt(raw.slice(0, 2), 16) / 255 };
  }
  if (/^[0-9a-fA-F]{6}$/.test(raw)) {
    return { hex: `#${raw.toLowerCase()}`, alpha: 1 };
  }
  return { hex: "#000000", alpha: 1 };
}

/// { color: "#rrggbb", opacity: 0..1 } -> "#aarrggbb" (the format both mpv and
/// Android's Color.parseColor understand).
export function joinArgb(hex: string, opacity: number): string {
  const clean = /^#[0-9a-fA-F]{6}$/.test(hex) ? hex.slice(1) : "000000";
  const alpha = Math.round(clamp(opacity, 0, 1) * 255)
    .toString(16)
    .padStart(2, "0");
  return `#${alpha}${clean}`.toLowerCase();
}
