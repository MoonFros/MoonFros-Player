/// Keyboard shortcut catalogue, normalized key combos and rebinding helpers.
/// Defaults follow mpv / VLC conventions. Users can rebind any action in
/// Settings → Playback; `0`–`9` (jump to 0–90%) and `Esc` stay fixed.

export type ShortcutGroup = "Playback" | "Seek" | "Sound" | "Picture" | "Tracks" | "Panels" | "Episodes";

export type ShortcutAction = {
  id: string;
  label: string;
  group: ShortcutGroup;
  defaults: string[];
};

export const SHORTCUT_ACTIONS: ShortcutAction[] = [
  { id: "playPause", label: "Play / pause", group: "Playback", defaults: ["Space", "k", "Enter"] },
  { id: "speedCycle", label: "Cycle playback speed", group: "Playback", defaults: ["t"] },
  { id: "speedDown", label: "Slower (0.25×)", group: "Playback", defaults: ["["] },
  { id: "speedUp", label: "Faster (0.25×)", group: "Playback", defaults: ["]"] },
  { id: "reload", label: "Reload video", group: "Playback", defaults: ["r"] },
  { id: "addBookmark", label: "Bookmark this moment", group: "Playback", defaults: ["shift+b"] },
  { id: "seekBack", label: "Seek back 10 seconds", group: "Seek", defaults: ["ArrowLeft", "j"] },
  { id: "seekForward", label: "Seek forward 10 seconds", group: "Seek", defaults: ["ArrowRight", "l"] },
  { id: "seekBackLong", label: "Seek back 60 seconds", group: "Seek", defaults: ["shift+ArrowLeft", "ctrl+ArrowLeft"] },
  { id: "seekForwardLong", label: "Seek forward 60 seconds", group: "Seek", defaults: ["shift+ArrowRight", "ctrl+ArrowRight"] },
  { id: "seekStart", label: "Jump to the start", group: "Seek", defaults: ["Home"] },
  { id: "seekEnd", label: "Jump to the end", group: "Seek", defaults: ["End"] },
  { id: "frameBack", label: "Step one frame back", group: "Seek", defaults: [","] },
  { id: "frameForward", label: "Step one frame forward", group: "Seek", defaults: ["."] },
  { id: "chapterBack", label: "Previous chapter", group: "Seek", defaults: ["PageUp"] },
  { id: "chapterForward", label: "Next chapter", group: "Seek", defaults: ["PageDown"] },
  { id: "skipCredits", label: "Skip credits", group: "Seek", defaults: ["b"] },
  { id: "volumeUp", label: "Volume up 5%", group: "Sound", defaults: ["ArrowUp"] },
  { id: "volumeDown", label: "Volume down 5%", group: "Sound", defaults: ["ArrowDown"] },
  { id: "toggleMute", label: "Mute / unmute", group: "Sound", defaults: ["m"] },
  { id: "toggleFullscreen", label: "Fullscreen on / off", group: "Picture", defaults: ["f"] },
  { id: "cycleAspect", label: "Cycle aspect ratio", group: "Picture", defaults: ["x"] },
  { id: "togglePip", label: "Picture-in-picture", group: "Picture", defaults: ["shift+p"] },
  { id: "screenshot", label: "Save screenshot", group: "Picture", defaults: ["s"] },
  { id: "cycleAudio", label: "Next audio track", group: "Tracks", defaults: ["a"] },
  { id: "cycleSubtitle", label: "Next subtitle track", group: "Tracks", defaults: ["c"] },
  { id: "toggleSubtitles", label: "Subtitles on / off", group: "Tracks", defaults: ["v"] },
  { id: "subDelayDown", label: "Subtitle delay −0.1 s", group: "Tracks", defaults: ["z"] },
  { id: "subDelayUp", label: "Subtitle delay +0.1 s", group: "Tracks", defaults: ["shift+z"] },
  { id: "panelEpisodes", label: "Episodes panel", group: "Panels", defaults: ["e"] },
  { id: "panelInfo", label: "Playback info panel", group: "Panels", defaults: ["i"] },
  { id: "panelHelp", label: "Keyboard shortcuts panel", group: "Panels", defaults: ["?", "/"] },
  { id: "nextEpisode", label: "Next episode", group: "Episodes", defaults: ["n"] },
  { id: "prevEpisode", label: "Previous episode", group: "Episodes", defaults: ["p"] },
];

export const SHORTCUT_GROUPS: ShortcutGroup[] = ["Playback", "Seek", "Sound", "Picture", "Tracks", "Panels", "Episodes"];

export const FIXED_KEYS: { keys: string; what: string }[] = [
  { keys: "0–9", what: "Jump to 0–90% of the video" },
  { keys: "Esc", what: "Close panel, leave PiP/fullscreen, or close the player" },
];

const KEY_SYMBOLS: Record<string, string> = {
  ArrowLeft: "←",
  ArrowRight: "→",
  ArrowUp: "↑",
  ArrowDown: "↓",
  Space: "Space",
  Enter: "Enter",
  Escape: "Esc",
  PageUp: "PgUp",
  PageDown: "PgDn",
  Home: "Home",
  End: "End",
  Backspace: "Backspace",
  Delete: "Del",
  Tab: "Tab",
};

/// Canonical combo string for a keyboard event, e.g. "Space", "k", "shift+z",
/// "ctrl+ArrowLeft", "?". Shift is folded into the key for single symbols so
/// "?" matches the key the user actually sees.
export function comboFromEvent(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "altKey" | "shiftKey" | "metaKey">,
): string {
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  const parts: string[] = [];
  if (event.ctrlKey) parts.push("ctrl");
  if (event.altKey) parts.push("alt");
  if (event.metaKey) parts.push("meta");
  const isLetter = event.key.length === 1 && /[a-z]/i.test(event.key);
  if (event.shiftKey && (!event.key || event.key.length > 1 || isLetter)) parts.push("shift");
  parts.push(key);
  return parts.join("+");
}

/// Turns a stored binding ("shift+ArrowLeft") into something readable on screen.
export function formatCombo(combo: string): string {
  const parts = combo.split("+");
  return parts
    .map((part, index) => {
      if (index < parts.length - 1) {
        if (part === "shift") return "Shift";
        if (part === "ctrl") return "Ctrl";
        if (part === "alt") return "Alt";
        if (part === "meta") return "Meta";
      }
      return KEY_SYMBOLS[part] ?? part;
    })
    .join("+");
}

export function formatBindings(list: string[]): string {
  return list.length ? list.map(formatCombo).join(" / ") : "Not set";
}

export type Bindings = Record<string, string[]>;

/// Fills every action with its custom binding list or the default.
export function resolveBindings(overrides: Record<string, string[]> | null | undefined): Bindings {
  const out: Bindings = {};
  for (const action of SHORTCUT_ACTIONS) {
    const custom = overrides?.[action.id];
    out[action.id] = Array.isArray(custom)
      ? custom.filter((entry): entry is string => typeof entry === "string" && entry.length > 0)
      : [...action.defaults];
  }
  return out;
}

export function actionForCombo(bindings: Bindings, combo: string): string | null {
  for (const action of SHORTCUT_ACTIONS) {
    if (bindings[action.id]?.includes(combo)) return action.id;
  }
  return null;
}

/// Which action already owns this combo (other than `exceptAction`).
export function conflictFor(
  bindings: Bindings,
  combo: string,
  exceptAction: string,
): string | null {
  for (const action of SHORTCUT_ACTIONS) {
    if (action.id !== exceptAction && bindings[action.id]?.includes(combo)) return action.id;
  }
  return null;
}

export function actionLabel(id: string): string {
  return SHORTCUT_ACTIONS.find((action) => action.id === id)?.label ?? id;
}

export function isEditableTarget(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el || !el.tagName) return false;
  const tag = el.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
  return !!el.isContentEditable;
}

/// Space / Enter on a focused button or link must activate that control, not
/// run a player shortcut.
export function isControlActivation(event: KeyboardEvent): boolean {
  if (event.key !== " " && event.key !== "Enter") return false;
  const el = event.target as HTMLElement | null;
  if (!el || typeof el.closest !== "function") return false;
  return !!el.closest("button, a, [role='button'], [role='menuitem'], [role='tab'], summary");
}

/// Combos that a rebind editor should never accept as a binding.
export function isReservedCombo(combo: string): boolean {
  return combo === "Escape" || /^[0-9]$/.test(combo);
}
