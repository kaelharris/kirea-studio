import type { GeneratedImageRecord, GeneratedVideoRecord } from "./types";

export type LibraryMediaType = "image" | "video";

export type LibraryMediaFilter = "all" | LibraryMediaType;

export type LibraryWorkspace = "create" | "video";

interface LibraryMediaBase {
  /** Stable, namespaced identity (`image:<id>`) so repository IDs can never collide. */
  id: string;
  mediaType: LibraryMediaType;
  sourceId: string;
  title: string;
  description: string;
  /** Metadata-only path used for a thumbnail. Never a loaded bitmap. */
  thumbnailPath: string | null;
  /** Original media path for playback or full preview. */
  mediaPath: string | null;
  width: number | null;
  height: number | null;
  model: string | null;
  workflowId: string | null;
  tags: string[];
  favorite: boolean;
  favoriteSupported: boolean;
  collectionId: string | null;
  createdAt: string;
  updatedAt: string;
  available: boolean;
  workspace: LibraryWorkspace;
}

export interface LibraryImageItem extends LibraryMediaBase {
  mediaType: "image";
  image: GeneratedImageRecord;
}

export interface LibraryVideoItem extends LibraryMediaBase {
  mediaType: "video";
  video: GeneratedVideoRecord;
  durationSeconds: number;
  fps: number;
  frameCount: number;
}

export type LibraryMediaItem = LibraryImageItem | LibraryVideoItem;

export type LibraryAspectRatioFilter = "all" | "landscape" | "portrait" | "square";

export interface LibraryMediaQuery {
  mediaType?: LibraryMediaFilter;
  search?: string;
  favoriteOnly?: boolean;
  collectionId?: string | null;
  storyId?: string | null;
  versionedOnly?: boolean;
  minDimension?: number;
  createdAfter?: string;
  missingOnly?: boolean;
  sortBy?: "newest" | "oldest" | "name";
  model?: string;
  aspectRatio?: LibraryAspectRatioFilter;
  limit?: number;
  offset?: number;
}

export interface LibraryMediaResult {
  items: LibraryMediaItem[];
  counts: Record<LibraryMediaFilter, number>;
  models: string[];
  total?: number;
  offset?: number;
  limit?: number | null;
  hasMore?: boolean;
}

export interface LibraryBatchDeleteResult {
  deletedIds: string[];
  failedIds: string[];
}

export interface LibraryBatchExportResult {
  exportedCount: number;
  destinationDir: string;
}

export interface LibraryBatchCollectionResult {
  updatedCount: number;
  skippedCount?: number;
  notFoundIds?: string[];
}

export interface LibraryBatchFavoriteResult {
  updatedCount: number;
}

export const LIBRARY_MEDIA_LABELS: Record<LibraryMediaFilter, string> = {
  all: "All",
  image: "Images",
  video: "Videos",
};

export const LIBRARY_MEDIA_TYPES: LibraryMediaFilter[] = [
  "all",
  "image",
  "video",
];
