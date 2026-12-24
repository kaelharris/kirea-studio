import fs from "node:fs";
import path from "node:path";
import type { StudioRepository } from "../db/repositories";
import type { StudioPaths } from "../paths";
import { isPathInsideAnyRoot } from "../security";
import type { GeneratedImageRecord, GeneratedVideoRecord } from "../../shared/types";
import {
  LIBRARY_MEDIA_TYPES,
  type LibraryBatchCollectionResult,
  type LibraryBatchDeleteResult,
  type LibraryBatchExportResult,
  type LibraryBatchFavoriteResult,
  type LibraryImageItem,
  type LibraryMediaFilter,
  type LibraryMediaItem,
  type LibraryMediaQuery,
  type LibraryMediaResult,
  type LibraryMediaType,
  type LibraryVideoItem,
} from "../../shared/library";

export type UnifiedLibraryQuery = LibraryMediaQuery;
export type UnifiedLibraryResult = LibraryMediaResult;

/**
 * Read-only aggregation over every existing media repository. Each repository
 * stays the source of truth; nothing is copied, migrated or duplicated.
 */
export class UnifiedLibraryService {
  constructor(
    private readonly repo: StudioRepository,
    private readonly paths: StudioPaths
  ) {}

  list(query: UnifiedLibraryQuery = {}): UnifiedLibraryResult {
    const all = this.collectAll();
    const models = this.collectModels(all);
    const filtered = this.applyQuery(all, query);
    const counts = this.countByType(this.applyQuery(all, { ...query, mediaType: "all" }));
    const requestedType = query.mediaType ?? "all";
    const items =
      requestedType === "all"
        ? filtered
        : filtered.filter((item) => item.mediaType === requestedType);
    return { items, counts, models };
  }

  private collectModels(items: LibraryMediaItem[]): string[] {
    const set = new Set<string>();
    for (const item of items) {
      if (item.model && item.model.trim()) {
        set.add(item.model.trim());
      }
    }
    return Array.from(set).sort((a, b) => a.localeCompare(b));
  }

  async batchDelete(
    itemIds: string[],
    allowedRoots: string[] = []
  ): Promise<LibraryBatchDeleteResult> {
    const deletedIds: string[] = [];
    const failedIds: string[] = [];

    for (const id of itemIds) {
      try {
        const colonIdx = id.indexOf(":");
        if (colonIdx === -1) {
          failedIds.push(id);
          continue;
        }
        const mediaType = id.slice(0, colonIdx);
        const sourceId = id.slice(colonIdx + 1);

        if (mediaType === "image") {
          const img = this.repo.getImageById(sourceId);
          if (img) {
            if (
              allowedRoots.length > 0 &&
              isPathInsideAnyRoot(img.filePath, allowedRoots) &&
              fs.existsSync(img.filePath)
            ) {
              await fs.promises.rm(img.filePath, { force: true }).catch(() => undefined);
            }
            this.repo.deleteImage(sourceId);
            deletedIds.push(id);
          } else {
            failedIds.push(id);
          }
        } else if (mediaType === "video") {
          const video = this.repo.getVideoById(sourceId);
          if (video) {
            if (
              allowedRoots.length > 0 &&
              isPathInsideAnyRoot(video.filePath, allowedRoots) &&
              fs.existsSync(video.filePath)
            ) {
              await fs.promises.rm(video.filePath, { force: true }).catch(() => undefined);
              await fs.promises.rm(`${video.filePath}.json`, { force: true }).catch(() => undefined);
            }
            this.repo.deleteVideo(sourceId);
            deletedIds.push(id);
          } else {
            failedIds.push(id);
          }
        } else {
          failedIds.push(id);
        }
      } catch {
        failedIds.push(id);
      }
    }

    return { deletedIds, failedIds };
  }

  async batchExport(
    itemIds: string[],
    destinationDir: string
  ): Promise<LibraryBatchExportResult> {
    if (!fs.existsSync(destinationDir) || !fs.statSync(destinationDir).isDirectory()) {
      throw new Error("Target destination directory does not exist or is not a directory.");
    }

    let exportedCount = 0;
    for (const id of itemIds) {
      try {
        const colonIdx = id.indexOf(":");
        if (colonIdx === -1) continue;
        const mediaType = id.slice(0, colonIdx);
        const sourceId = id.slice(colonIdx + 1);

        if (mediaType === "image") {
          const img = this.repo.getImageById(sourceId);
          if (img && fs.existsSync(img.filePath)) {
            const destPath = getUniqueDestinationPath(destinationDir, img.fileName);
            await fs.promises.copyFile(img.filePath, destPath);
            exportedCount++;
          }
        } else if (mediaType === "video") {
          const video = this.repo.getVideoById(sourceId);
          if (video && fs.existsSync(video.filePath)) {
            const destPath = getUniqueDestinationPath(destinationDir, video.fileName);
            await fs.promises.copyFile(video.filePath, destPath);
            exportedCount++;
          }
        }
      } catch {
        // Continue batch export on individual item error
      }
    }

    return { exportedCount, destinationDir };
  }

  batchSetCollection(
    itemIds: string[],
    collectionId: string | null
  ): LibraryBatchCollectionResult {
    let updatedCount = 0;
    for (const id of itemIds) {
      if (id.startsWith("image:")) {
        const sourceId = id.slice(6);
        this.repo.updateImageMetadata(sourceId, { collectionId });
        updatedCount++;
      }
    }
    return { updatedCount };
  }

  async batchSetFavorite(
    itemIds: string[],
    favorite: boolean
  ): Promise<LibraryBatchFavoriteResult> {
    let updatedCount = 0;
    for (const id of itemIds) {
      const colonIdx = id.indexOf(":");
      if (colonIdx === -1) continue;
      const mediaType = id.slice(0, colonIdx);
      const sourceId = id.slice(colonIdx + 1);

      if (mediaType === "image") {
        const img = this.repo.getImageById(sourceId);
        if (img && img.favorite !== favorite) {
          this.repo.toggleImageFavorite(sourceId);
          updatedCount++;
        }
      } else if (mediaType === "video") {
        const video = this.repo.getVideoById(sourceId);
        if (video && video.favorite !== favorite) {
          this.repo.toggleVideoFavorite(sourceId);
          updatedCount++;
        }
      }
    }
    return { updatedCount };
  }

  private collectAll(): LibraryMediaItem[] {
    const images = this.repo.listImages({}).map((image) => this.mapImage(image));
    const videos = this.repo.listVideos(500).map((video) => this.mapVideo(video));
    return [...images, ...videos];
  }

  private mapImage(image: GeneratedImageRecord): LibraryImageItem {
    const available = fs.existsSync(image.filePath);
    return {
      id: `image:${image.id}`,
      mediaType: "image",
      sourceId: image.id,
      title: summarizePrompt(image.prompt) || image.fileName,
      description: image.prompt,
      thumbnailPath: available ? image.filePath : null,
      mediaPath: available ? image.filePath : null,
      width: image.width,
      height: image.height,
      model: image.checkpoint,
      workflowId: image.workflowId,
      tags: image.tags,
      favorite: image.favorite,
      favoriteSupported: true,
      collectionId: image.collectionId,
      createdAt: image.createdAt,
      updatedAt: image.createdAt,
      available,
      workspace: "create",
      image,
    };
  }

  private mapVideo(video: GeneratedVideoRecord): LibraryVideoItem {
    const available = fs.existsSync(video.filePath);
    return {
      id: `video:${video.id}`,
      mediaType: "video",
      sourceId: video.id,
      title: summarizePrompt(video.prompt) || video.fileName,
      description: video.prompt,
      thumbnailPath: available ? video.filePath : null,
      mediaPath: available ? video.filePath : null,
      width: video.width,
      height: video.height,
      model: video.checkpoint,
      workflowId: video.workflowId,
      tags: video.tags,
      favorite: video.favorite,
      favoriteSupported: true,
      collectionId: null,
      createdAt: video.createdAt,
      updatedAt: video.createdAt,
      available,
      workspace: "video",
      video,
      durationSeconds: video.durationSeconds,
      fps: video.fps,
      frameCount: video.frameCount,
    };
  }

  private applyQuery(items: LibraryMediaItem[], query: UnifiedLibraryQuery): LibraryMediaItem[] {
    const search = query.search?.trim().toLowerCase();
    const collectionId = query.collectionId ?? null;
    const model = query.model?.trim().toLowerCase();
    const aspectRatio = query.aspectRatio;

    const result = items.filter((item) => {
      if (query.favoriteOnly && (!item.favoriteSupported || !item.favorite)) return false;
      if (collectionId && item.collectionId !== collectionId) return false;
      if (model && model !== "all") {
        if (!item.model || !item.model.toLowerCase().includes(model)) return false;
      }
      if (aspectRatio && aspectRatio !== "all") {
        if (!item.width || !item.height) return false;
        if (aspectRatio === "landscape" && item.width <= item.height) return false;
        if (aspectRatio === "portrait" && item.height <= item.width) return false;
        if (aspectRatio === "square" && item.width !== item.height) return false;
      }
      if (search && !matchesSearch(item, search)) return false;
      return true;
    });

    if (query.sortBy === "name") {
      result.sort((a, b) => a.title.localeCompare(b.title));
    } else if (query.sortBy === "oldest") {
      result.sort((a, b) => a.createdAt.localeCompare(b.createdAt));
    } else {
      result.sort((a, b) => b.createdAt.localeCompare(a.createdAt));
    }
    return result;
  }

  private countByType(items: LibraryMediaItem[]): Record<LibraryMediaFilter, number> {
    const counts = Object.fromEntries(
      LIBRARY_MEDIA_TYPES.map((type) => [type, 0])
    ) as Record<LibraryMediaFilter, number>;
    for (const item of items) {
      counts[item.mediaType] += 1;
      counts.all += 1;
    }
    return counts;
  }
}

function matchesSearch(item: LibraryMediaItem, search: string): boolean {
  const haystack: Array<string | null | undefined> = [
    item.title,
    item.description,
    item.model,
    ...item.tags,
  ];
  return haystack.some((value) => value?.toLowerCase().includes(search));
}

function summarizePrompt(prompt: string): string {
  const firstLine = prompt.trim().split(/\r?\n/)[0]?.trim() ?? "";
  return firstLine.length > 90 ? `${firstLine.slice(0, 87)}…` : firstLine;
}

function getUniqueDestinationPath(destDir: string, baseName: string): string {
  const ext = path.extname(baseName);
  const stem = path.basename(baseName, ext);
  let candidate = path.join(destDir, baseName);
  let counter = 1;
  while (fs.existsSync(candidate)) {
    candidate = path.join(destDir, `${stem} (${counter})${ext}`);
    counter++;
  }
  return candidate;
}

export type { LibraryMediaType };
