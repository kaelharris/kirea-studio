import type { LibraryMediaQuery } from "./library";

export type BuiltInSmartCollectionId =
  | "all"
  | "favorites"
  | "recent_7d"
  | "versioned"
  | "high_res"
  | "videos"
  | "missing";

export interface BuiltInSmartCollection {
  id: BuiltInSmartCollectionId;
  label: string;
  description: string;
}

export interface SavedSmartCollection {
  id: string;
  name: string;
  description?: string | null;
  query: LibraryMediaQuery;
  createdAt: string;
}

export const BUILT_IN_SMART_COLLECTIONS: BuiltInSmartCollection[] = [
  { id: "all", label: "All Media", description: "Everything in your library" },
  { id: "favorites", label: "Favorites", description: "Starred images and videos" },
  { id: "recent_7d", label: "Recent 7d", description: "Created in the last 7 days" },
  { id: "versioned", label: "Versioned", description: "Edited, inpainted, or derived chains" },
  { id: "high_res", label: "High-Res ≥2K", description: "Width or height of at least 1920px" },
  { id: "missing", label: "Missing & Recovery", description: "Missing files and recoverable jobs" },
];

export function buildQueryForSmartCollection(
  activeId: string,
  baseQuery: LibraryMediaQuery,
  savedCollections: SavedSmartCollection[],
  nowMs: number = Date.now()
): LibraryMediaQuery {
  const next: LibraryMediaQuery = { ...baseQuery };
  delete next.versionedOnly;
  delete next.minDimension;
  delete next.createdAfter;
  delete next.missingOnly;

  if (activeId === "favorites") {
    return { ...next, favoriteOnly: true };
  }
  if (activeId === "recent_7d") {
    const sevenDaysAgo = new Date(nowMs - 7 * 24 * 60 * 60 * 1000).toISOString();
    return { ...next, createdAfter: sevenDaysAgo };
  }
  if (activeId === "versioned") {
    return { ...next, mediaType: "image", versionedOnly: true };
  }
  if (activeId === "high_res") {
    return { ...next, minDimension: 1920 };
  }
  if (activeId === "videos") {
    return { ...next, mediaType: "video" };
  }
  if (activeId === "missing") {
    return { ...next, missingOnly: true };
  }

  const custom = savedCollections.find((col) => col.id === activeId);
  if (custom) {
    return {
      ...next,
      ...custom.query,
      limit: baseQuery.limit,
      offset: baseQuery.offset,
    };
  }
  return next;
}

export function describeSmartCollectionQuery(query: LibraryMediaQuery): string {
  const parts: string[] = [];
  if (query.mediaType && query.mediaType !== "all") {
    parts.push(query.mediaType === "image" ? "Images" : "Videos");
  }
  if (query.favoriteOnly) parts.push("Favorites");
  if (query.versionedOnly) parts.push("Versioned");
  if (query.minDimension) parts.push(`≥${query.minDimension}px`);
  if (query.createdAfter) parts.push("Recent");
  if (query.missingOnly) parts.push("Missing");
  if (query.aspectRatio && query.aspectRatio !== "all") parts.push(query.aspectRatio);
  if (query.model && query.model !== "all") parts.push(query.model.split(/[/\\]/).pop() ?? query.model);
  if (query.search?.trim()) parts.push(`"${query.search.trim()}"`);
  return parts.length > 0 ? parts.join(" · ") : "All media";
}
