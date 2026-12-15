export interface RecentStaticFolder {
  path: string;
  name: string;
  spa: boolean;
  dirListing: boolean;
  lastUsedAt: number;
}

const STORAGE_KEY = "telpora:recent-static-folders";
const EVENT_NAME = "telpora:recent-folders-changed";
const MAX_ITEMS = 24;

function deriveFolderName(folderPath: string): string {
  const normalized = folderPath.replace(/[\\/]+$/, "");
  const parts = normalized.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? folderPath;
}

export function loadRecentFolders(): RecentStaticFolder[] {
  if (typeof window === "undefined") return [];
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (item): item is RecentStaticFolder =>
          typeof item === "object" &&
          item !== null &&
          typeof (item as RecentStaticFolder).path === "string" &&
          (item as RecentStaticFolder).path.trim().length > 0,
      )
      .sort((a, b) => (b.lastUsedAt ?? 0) - (a.lastUsedAt ?? 0));
  } catch {
    return [];
  }
}

function saveRecentFolders(items: RecentStaticFolder[]): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(items.slice(0, MAX_ITEMS)));
    window.dispatchEvent(new CustomEvent(EVENT_NAME));
  } catch {
    // Ignore storage quota errors
  }
}

export function recordRecentFolder(
  folderPath: string,
  options?: { spa?: boolean; dirListing?: boolean; name?: string | null },
): RecentStaticFolder[] {
  const cleanPath = folderPath.trim();
  if (!cleanPath) return loadRecentFolders();

  const existing = loadRecentFolders();
  const prev = existing.find((item) => item.path === cleanPath);
  const nextEntry: RecentStaticFolder = {
    path: cleanPath,
    name: options?.name?.trim() || prev?.name || deriveFolderName(cleanPath),
    spa: options?.spa ?? prev?.spa ?? true,
    dirListing: options?.dirListing ?? prev?.dirListing ?? false,
    lastUsedAt: Date.now(),
  };

  const next = [nextEntry, ...existing.filter((item) => item.path !== cleanPath)].slice(
    0,
    MAX_ITEMS,
  );
  saveRecentFolders(next);
  return next;
}

export function removeRecentFolder(folderPath: string): RecentStaticFolder[] {
  const next = loadRecentFolders().filter((item) => item.path !== folderPath);
  saveRecentFolders(next);
  return next;
}

export function subscribeRecentFolders(listener: () => void): () => void {
  if (typeof window === "undefined") return () => {};
  const handleStorage = (event: StorageEvent) => {
    if (event.key === STORAGE_KEY) listener();
  };
  window.addEventListener(EVENT_NAME, listener);
  window.addEventListener("storage", handleStorage);
  return () => {
    window.removeEventListener(EVENT_NAME, listener);
    window.removeEventListener("storage", handleStorage);
  };
}
