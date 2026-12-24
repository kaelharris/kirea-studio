import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { StudioDatabase } from "../../src/main/db/database";
import { StudioRepository } from "../../src/main/db/repositories";
import { UnifiedLibraryService } from "../../src/main/library/library-service";
import type { StudioPaths } from "../../src/main/paths";
import type {
  GeneratedImageRecord,
  GeneratedVideoRecord,
  GenerationJob,
  GenerationRequest,
} from "../../src/shared/types";
import type {
  LibraryImageItem,
  LibraryMediaItem,
  LibraryVideoItem,
} from "../../src/shared/library";

function asImage(item: LibraryMediaItem): LibraryImageItem {
  if (item.mediaType !== "image") throw new Error(`Expected image, got ${item.mediaType}`);
  return item;
}

function asVideo(item: LibraryMediaItem): LibraryVideoItem {
  if (item.mediaType !== "video") throw new Error(`Expected video, got ${item.mediaType}`);
  return item;
}

function mustFind(items: LibraryMediaItem[], id: string): LibraryMediaItem {
  const item = items.find((entry) => entry.id === id);
  if (!item) throw new Error(`Missing library item ${id}`);
  return item;
}

const tempDirs: string[] = [];
const openDbs: StudioDatabase[] = [];

function makeTempDir(): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "kirea-library-"));
  tempDirs.push(dir);
  return dir;
}

function makePaths(root: string): StudioPaths {
  return {
    userDataDir: root,
    dbPath: path.join(root, "kirea-studio.db"),
    logsDir: path.join(root, "logs"),
    cacheDir: path.join(root, "cache"),
    tempDir: path.join(root, "temp"),
    defaultOutputDir: path.join(root, "outputs"),
    defaultDownloadsDir: path.join(root, "downloads"),
    defaultManagedRuntimeDir: path.join(root, "runtime"),
    defaultManagedModelsDir: path.join(root, "models"),
    inputUploadCacheDir: path.join(root, "cache", "inputs"),
    modelPreviewCacheDir: path.join(root, "model-previews"),
    charactersDir: path.join(root, "characters"),
  };
}

afterEach(() => {
  while (openDbs.length > 0) {
    openDbs.pop()!.close();
  }
  while (tempDirs.length > 0) {
    fs.rmSync(tempDirs.pop()!, { recursive: true, force: true, maxRetries: 5, retryDelay: 50 });
  }
});

function makeJob(overrides: Partial<GenerationJob> = {}): GenerationJob {
  return {
    id: "job-1",
    promptId: null,
    status: "COMPLETED",
    errorKind: "NONE",
    errorMessage: null,
    prompt: "prompt",
    negativePrompt: "",
    checkpoint: "model.safetensors",
    workflowId: "t2i_sdxl_base",
    workflowVersion: "1",
    mode: "txt2img",
    settings: {} as GenerationRequest,
    progressStep: 20,
    progressMax: 20,
    currentNode: null,
    previewDataUrl: null,
    outputPaths: [],
    submittedAt: "2026-11-10T10:00:00.000Z",
    startedAt: "2026-11-10T10:00:00.000Z",
    completedAt: "2026-11-10T10:01:00.000Z",
    batchIndex: 1,
    batchTotal: 1,
    ...overrides,
  };
}

interface Fixture {
  repo: StudioRepository;
  db: StudioDatabase;
  service: UnifiedLibraryService;
  root: string;
  missingImagePath: string;
}

function makeFixture(): Fixture {
  const root = makeTempDir();
  const db = new StudioDatabase(":memory:");
  openDbs.push(db);
  const repo = new StudioRepository(db);
  const service = new UnifiedLibraryService(repo, makePaths(root));

  repo.createCollection("col-fav", "Favorites");

  const imageOnePath = path.join(root, "aria.png");
  const missingImagePath = path.join(root, "missing.png");
  const videoPath = path.join(root, "aria-walk.mp4");
  for (const file of [imageOnePath, videoPath]) {
    fs.writeFileSync(file, "fixture");
  }

  const imageOne: GeneratedImageRecord = {
    id: "img-1",
    jobId: "job-img-1",
    filePath: imageOnePath,
    fileName: "aria.png",
    format: "png",
    width: 1024,
    height: 1024,
    sizeBytes: 100,
    prompt: "Aria portrait with silver hair",
    negativePrompt: "blurry",
    seed: 1,
    checkpoint: "novaXL",
    loras: [],
    workflowId: "t2i_sdxl_base",
    sampler: "euler",
    scheduler: "normal",
    steps: 28,
    cfg: 6,
    denoise: 1,
    mode: "txt2img",
    favorite: true,
    tags: ["anime"],
    collectionId: "col-fav",
    createdAt: "2026-11-10T10:00:00.000Z",
  };
  const imageTwo: GeneratedImageRecord = {
    ...imageOne,
    id: "img-2",
    jobId: "job-img-2",
    filePath: missingImagePath,
    fileName: "landscape.png",
    prompt: "landscape study",
    checkpoint: "flux-dev",
    favorite: false,
    tags: [],
    collectionId: null,
    createdAt: "2026-11-12T10:00:00.000Z",
  };
  const video: GeneratedVideoRecord = {
    id: "vid-1",
    jobId: "job-vid-1",
    filePath: videoPath,
    fileName: "aria-walk.mp4",
    container: "mp4",
    width: 832,
    height: 480,
    sizeBytes: 2048,
    durationSeconds: 4.5,
    fps: 24,
    frameCount: 108,
    prompt: "Aria walk cycle",
    negativePrompt: "",
    seed: 7,
    checkpoint: "wan-video",
    loras: [],
    workflowId: "t2v_wan_base",
    sampler: "euler",
    scheduler: "normal",
    steps: 20,
    cfg: 5,
    denoise: 1,
    mode: "t2v",
    favorite: true,
    tags: ["animation"],
    createdAt: "2026-11-13T10:00:00.000Z",
  };

  repo.recordCompletedGenerationTx(makeJob({ id: "job-img-1" }), [imageOne], null);
  repo.recordCompletedGenerationTx(
    makeJob({ id: "job-img-2", submittedAt: "2026-11-12T10:00:00.000Z" }),
    [imageTwo],
    null
  );
  repo.recordCompletedVideoTx(makeJob({ id: "job-vid-1", mode: "t2v" }), [video], null);

  return {
    repo,
    db,
    service,
    root,
    missingImagePath,
  };
}

describe("Unified library aggregation", () => {
  it("returns stable, namespaced IDs for images and videos", () => {
    const { service } = makeFixture();
    const result = service.list();

    const ids = result.items.map((item) => item.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(ids).toEqual(
      expect.arrayContaining(["image:img-1", "image:img-2", "video:vid-1"])
    );
    expect(result.items).toHaveLength(3);
    expect(result.counts).toEqual({
      all: 3,
      image: 2,
      video: 1,
    });
  });

  it("filters each media type without leaking others", () => {
    const { service } = makeFixture();

    const images = service.list({ mediaType: "image" });
    expect(images.items.map((item) => item.id)).toEqual(["image:img-2", "image:img-1"]);

    const videos = service.list({ mediaType: "video" });
    expect(videos.items).toHaveLength(1);
    const video = asVideo(videos.items[0]!);
    expect(video.durationSeconds).toBe(4.5);
    expect(video.fps).toBe(24);
    expect(video.frameCount).toBe(108);
    expect(video.video.workflowId).toBe("t2v_wan_base");
  });

  it("searches prompts, models, and tags", () => {
    const { service } = makeFixture();

    const aria = service.list({ search: " ARIA " });
    expect(aria.items.map((item) => item.id).sort()).toEqual(
      ["image:img-1", "video:vid-1"].sort()
    );
    expect(aria.counts).toMatchObject({ all: 2, image: 1, video: 1 });

    const byTag = service.list({ search: "ANIME" });
    expect(byTag.items.map((item) => item.id)).toEqual(["image:img-1"]);

    const byModel = service.list({ search: "wan-video" });
    expect(byModel.items.map((item) => item.id)).toEqual(["video:vid-1"]);
  });

  it("filters favorites, collections, and sorts by date or name", () => {
    const { service } = makeFixture();

    const favs = service.list({ favoriteOnly: true });
    expect(favs.items.map((item) => item.id).sort()).toEqual(
      ["image:img-1", "video:vid-1"].sort()
    );
    expect(favs.counts).toMatchObject({ all: 2, image: 1, video: 1 });
    expect(favs.items.every((item) => item.favoriteSupported && item.favorite)).toBe(true);

    const collection = service.list({ collectionId: "col-fav" });
    expect(collection.items.map((item) => item.id)).toEqual(["image:img-1"]);
    expect(collection.counts).toMatchObject({ all: 1, image: 1, video: 0 });

    const oldest = service.list({ mediaType: "image", sortBy: "oldest" });
    expect(oldest.items.map((item) => item.id)).toEqual(["image:img-1", "image:img-2"]);

    const newest = service.list({ mediaType: "image", sortBy: "newest" });
    expect(newest.items.map((item) => item.id)).toEqual(["image:img-2", "image:img-1"]);

    const byName = service.list({ mediaType: "image", sortBy: "name" });
    expect(byName.items.map((item) => item.id)).toEqual(["image:img-1", "image:img-2"]);

    const all = service.list();
    const dates = all.items.map((item) => item.createdAt);
    expect([...dates].sort((a, b) => b.localeCompare(a))).toEqual(dates);
  });

  it("marks missing files unavailable without dropping rows", () => {
    const { service, missingImagePath } = makeFixture();
    const result = service.list();

    const missingImage = asImage(mustFind(result.items, "image:img-2"));
    expect(missingImage.available).toBe(false);
    expect(missingImage.thumbnailPath).toBeNull();
    expect(missingImage.mediaPath).toBeNull();
    expect(missingImage.image.filePath).toBe(missingImagePath);

    const presentImage = asImage(mustFind(result.items, "image:img-1"));
    expect(presentImage.available).toBe(true);
    expect(presentImage.thumbnailPath).toBe(presentImage.image.filePath);
  });

  it("preserves workspace identity and original repository records", () => {
    const { service, repo } = makeFixture();
    const result = service.list();

    const image = asImage(mustFind(result.items, "image:img-1"));
    expect(image.workspace).toBe("create");
    expect(image.image).toEqual(repo.getImageById("img-1"));
    expect(image.model).toBe("novaXL");
    expect(image.workflowId).toBe("t2i_sdxl_base");
    expect(image.width).toBe(1024);

    const video = asVideo(mustFind(result.items, "video:vid-1"));
    expect(video.workspace).toBe("video");
    expect(video.video).toEqual(repo.getVideoById("vid-1"));
  });

  it("only reads from the image and video repositories", () => {
    const { service, db } = makeFixture();
    const tables = ["generated_images", "generated_videos"];
    const snapshot = () =>
      Object.fromEntries(
        tables.map((table) => [
          table,
          (db.db.prepare(`SELECT COUNT(*) AS n FROM ${table}`).get() as { n: number }).n,
        ])
      );

    const before = snapshot();
    service.list();
    service.list({ mediaType: "image" });
    service.list({ mediaType: "video" });
    service.list({ search: "aria", favoriteOnly: true });
    service.list({ collectionId: "col-fav", sortBy: "name" });
    expect(snapshot()).toEqual(before);
  });

  it("collects distinct models and filters by model and aspect ratio", () => {
    const { service } = makeFixture();
    const result = service.list();

    expect(result.models).toEqual(["flux-dev", "novaXL", "wan-video"]);

    const novaOnly = service.list({ model: "novaXL" });
    expect(novaOnly.items.map((i) => i.id)).toEqual(["image:img-1"]);

    const wanOnly = service.list({ model: "wan-video" });
    expect(wanOnly.items.map((i) => i.id)).toEqual(["video:vid-1"]);

    const landscape = service.list({ aspectRatio: "landscape" });
    expect(landscape.items.map((i) => i.id)).toEqual(["video:vid-1"]);

    const square = service.list({ aspectRatio: "square" });
    expect(new Set(square.items.map((i) => i.id))).toEqual(
      new Set(["image:img-2", "image:img-1"])
    );

    const portrait = service.list({ aspectRatio: "portrait" });
    expect(portrait.items).toHaveLength(0);
  });

  it("performs batch operations: batchDelete, batchExport, batchSetCollection, batchSetFavorite", async () => {
    const { service, repo, root } = makeFixture();

    await service.batchSetFavorite(["image:img-2"], true);
    const updatedImg2 = repo.getImageById("img-2");
    expect(updatedImg2?.favorite).toBe(true);

    service.batchSetCollection(["image:img-2"], "col-fav");
    const collectedImg2 = repo.getImageById("img-2");
    expect(collectedImg2?.collectionId).toBe("col-fav");

    const exportTargetDir = path.join(root, "batch-export-test");
    fs.mkdirSync(exportTargetDir, { recursive: true });
    const exportResult = await service.batchExport(["image:img-1", "video:vid-1"], exportTargetDir);
    expect(exportResult.exportedCount).toBe(2);
    expect(fs.existsSync(path.join(exportTargetDir, "aria.png"))).toBe(true);
    expect(fs.existsSync(path.join(exportTargetDir, "aria-walk.mp4"))).toBe(true);

    const deleteResult = await service.batchDelete(["image:img-1", "video:vid-1"], [root]);
    expect(deleteResult.deletedIds).toEqual(["image:img-1", "video:vid-1"]);
    expect(repo.getImageById("img-1")).toBeNull();
    expect(repo.getVideoById("vid-1")).toBeNull();
    expect(fs.existsSync(path.join(root, "aria.png"))).toBe(false);
    expect(fs.existsSync(path.join(root, "aria-walk.mp4"))).toBe(false);
  });
});
