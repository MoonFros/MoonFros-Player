/// Shared player types. The Rust player modules (desktop libmpv and Android
/// Media3) both answer with the same `PlayerStatus` shape.

export type PlayerStatus = {
  open: boolean;
  path: string;
  title: string;
  kind: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  paused: boolean;
  ended: boolean;
  position: number;
  duration: number;
  volume: number;
  muted: boolean;
  speed: number;
  width: number;
  height: number;
  video_codec: string;
  audio_codec: string;
  hwdec: string;
  dropped: number;
  tags: string[];
  quality: string[];
  renderer: string;
  software_video: boolean;
  output_label: string;
  chapters: OpenChapter[];
  intro: TimeRange | null;
  credits: TimeRange | null;
  audio: Track[];
  subtitle: Track[];
  video_live: boolean;
  audio_live: boolean;
  aspect: string;
  fps: number;
  channels: number;
  bitrate: number;
  buffered: number;
  orientation: string;
  screen_locked: boolean;
};

export type Diagnosis = {
  engine: string;
  version: string;
  output: string;
  vo: string;
  gpu_api: string;
  gpu_context: string;
  plan: number;
  hwdec: string;
  video_format: string;
  width: number;
  height: number;
  video_live: boolean;
  audio_live: boolean;
  audio_codec: string;
  dropped: number;
  position: number;
  duration: number;
  paused: boolean;
  aspect: string;
  software_video: boolean;
};

export type OpenChapter = { index: number; title: string; start: number };
export type TimeRange = { start: number; end: number };
export type Track = { id: number; lang: string; title: string; selected: boolean };
export type NextEpisode = { path: string; title: string; season: number; episode: number };

export type OrientationInfo = {
  orientation: string;
  rotation: number;
  mode: string;
};

export type LibEntryLite = {
  id: number;
  path: string;
  title: string;
  kind: string;
  year: number | null;
  season: number | null;
  episode: number | null;
  absolute: number | null;
  series_key: string;
  series_title: string;
  meta_title: string | null;
  meta_poster: string | null;
  meta_year: number | null;
  position_ms: number;
  duration_ms: number;
  watched: boolean;
  relative_path: string;
  size_bytes: number;
  quality: string[];
};

export type LibraryOverviewLite = {
  entries: LibEntryLite[];
};

export type Bookmark = { id: number; position_ms: number; note: string; created_at: string };

export type AspectMode = "fit" | "fill" | "stretch" | "original" | "auto" | "zoom";

export const ASPECT_MODES: { id: AspectMode; label: string; hint: string }[] = [
  { id: "fit", label: "Fit", hint: "Keep the whole picture inside the screen" },
  { id: "fill", label: "Fill", hint: "Crop the edges to cover the whole screen" },
  { id: "auto", label: "Auto", hint: "Fit automatically for the screen shape" },
  { id: "original", label: "Original", hint: "Native pixel size, never enlarged" },
  { id: "stretch", label: "Stretch", hint: "Stretch the picture to the screen" },
  { id: "zoom", label: "Zoom", hint: "Magnify the picture like Fill" },
];

export const ASPECT_LABELS: Record<string, string> = Object.fromEntries(
  ASPECT_MODES.map((m) => [m.id, m.label]),
);

/// Presets shown as chips in the speed menu and stepped by the keyboard.
export const SPEED_PRESETS = [0.25, 0.5, 0.75, 1, 1.25, 1.5, 1.75, 2, 2.5, 3, 4];

export const speedLabel = (speed: number) => `${Math.round(speed * 100) / 100}×`;

export type PlayerPhase =
  | "opening"
  | "loading"
  | "playing"
  | "paused"
  | "buffering"
  | "ended"
  | "error";
