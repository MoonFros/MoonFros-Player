import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";

/// Turns a cached artwork path into something the webview can load.
///
/// The library returns a local file path when the poster is on disk, and a
/// provider URL when it is not. Local files need the asset protocol; web
/// addresses pass through unchanged.
export function artwork(path: string | null | undefined): string | null {
  if (!path) return null;
  if (/^(https?:|data:|blob:|asset:)/i.test(path)) return path;
  try {
    return convertFileSrc(path);
  } catch {
    return path;
  }
}

function isWeb(path: string): boolean {
  return /^https?:\/\//i.test(path);
}

// Pictures that are already on this computer, by web address.
const saved = new Map<string, string>();
// Addresses that are downloading now, so two cards do not fetch one picture.
const asked = new Set<string>();

/// Shows a picture, and saves a web poster to this computer the first time its
/// card appears. The picture then loads from disk, also with no network.
export function useArtwork(path: string | null | undefined): string | null {
  const [local, setLocal] = useState<string | null>(() =>
    path ? saved.get(path) ?? null : null,
  );

  useEffect(() => {
    if (!path || !isWeb(path)) {
      setLocal(null);
      return;
    }
    const done = saved.get(path);
    if (done) {
      setLocal(done);
      return;
    }
    let alive = true;
    if (!asked.has(path)) {
      asked.add(path);
      void invoke<string>("artwork_fetch", { url: path })
        .then((file) => {
          saved.set(path, file);
          if (alive) setLocal(file);
        })
        .catch(() => {
          // Try again the next time this card is shown.
          asked.delete(path);
        });
    }
    return () => {
      alive = false;
    };
  }, [path]);

  return local ?? artwork(path);
}
