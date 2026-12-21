import { randomUUID } from "node:crypto";
import fsSync from "node:fs";
import fs from "node:fs/promises";
import path from "node:path";
import sharp from "sharp";
import type {
  PixelAnimationInput,
  PixelAnimationRecord,
  PixelAssetDetail,
  PixelAssetFilters,
  PixelAssetRecord,
  PixelAssetVersion,
  PixelCharacter,
  PixelCharacterInput,
  PixelExportFormat,
  PixelExportOptions,
  PixelExportResult,
  PixelFrameInput,
  PixelFrameRecord,
  PixelGenerateInput,
  PixelImportInput,
  PixelProject,
  PixelProjectInput,
  PixelSavedPalette,
  PixelSavedPaletteInput,
} from "../../shared/pixel-types";
import { PIXEL_KIND_LABELS } from "../../shared/pixel-types";
import {
  buildPalette,
  buildPixelRecipe,
  getPalettePreset,
  paletteColors,
  slugify,
  type PixelRecipe,
} from "../../shared/pixel-recipe";
import type { StudioRepository } from "../db/repositories";
import type { StudioLogger } from "../logger";
import type { StudioPaths } from "../paths";
import {
  buildPixelsFromImage,
  dataUrlToPng,
  loadPixelEngine,
  pngToDataUrl,
  readFileDataUrl,
  renderRecipe,
  writeRenderFiles,
} from "./pixel-engine";

const MAX_ASSET_SIDE = 256;

export class PixelService {
  constructor(
    private readonly paths: StudioPaths,
    private readonly repo: StudioRepository,
    private readonly logger: StudioLogger
  ) {}

  listProjects(): PixelProject[] {
    this.ensureDefaultProject();
    return this.repo.pixel.listProjects();
  }

  saveProject(input: PixelProjectInput): PixelProject {
    return this.repo.pixel.saveProject(input);
  }

  deleteProject(id: string): boolean {
    const assets = this.repo.pixel.listAssets({ projectId: id });
    for (const asset of assets) this.removeAssetDirectory(asset.id);
    return this.repo.pixel.deleteProject(id);
  }

  listCharacters(projectId?: string): PixelCharacter[] {
    return this.repo.pixel.listCharacters(projectId);
  }

  saveCharacter(input: PixelCharacterInput): PixelCharacter {
    const project = this.repo.pixel.getProject(input.projectId);
    if (!project) throw new Error("Project not found.");
    if (input.referenceAssetId) {
      const reference = this.repo.pixel.getAsset(input.referenceAssetId);
      if (!reference || reference.projectId !== project.id) {
        throw new Error("The reference asset must belong to the same project.");
      }
    }
    return this.repo.pixel.saveCharacter(input);
  }

  deleteCharacter(id: string): boolean {
    return this.repo.pixel.deleteCharacter(id);
  }

  listAssets(filters: PixelAssetFilters = {}): PixelAssetRecord[] {
    return this.repo.pixel.listAssets(filters).map((asset) => ({
      ...asset,
      previewDataUrl: this.readPreview(asset),
    }));
  }

  getAsset(id: string): Promise<PixelAssetDetail> {
    return this.buildDetail(id);
  }

  async generateAsset(input: PixelGenerateInput): Promise<PixelAssetDetail> {
    const project = this.repo.pixel.getProject(input.projectId);
    if (!project) throw new Error("Pixel project not found.");
    this.assertSize(input.width, input.height);
    if (input.characterId) {
      const character = this.repo.pixel.getCharacter(input.characterId);
      if (!character || character.projectId !== project.id) {
        throw new Error("Character not found in this project.");
      }
    }
    const recipe = buildPixelRecipe({
      kind: input.kind,
      name: input.name,
      width: input.width,
      height: input.height,
      paletteId: input.paletteId,
      seed: input.seed,
      direction: input.direction,
    });
    return this.persistNewAsset({
      projectId: project.id,
      characterId: input.characterId ?? null,
      name: input.name.trim() || `${PIXEL_KIND_LABELS[input.kind]} ${input.seed}`,
      kind: input.kind,
      engine: "pixelbolt",
      prompt: input.prompt?.trim() ?? "",
      seed: input.seed,
      paletteId: input.paletteId,
      recipe,
      parentAssetId: null,
    });
  }

  async importLibraryImage(input: PixelImportInput): Promise<PixelAssetDetail> {
    const project = this.repo.pixel.getProject(input.projectId);
    if (!project) throw new Error("Pixel project not found.");
    this.assertSize(input.width, input.height);
    const image = this.repo.getImageById(input.imageId);
    if (!image) throw new Error("Library image not found.");
    const preset = getPalettePreset(input.paletteId);
    const colors = paletteColors(preset);
    const { data, info } = await sharp(image.filePath)
      .resize(input.width, input.height, { kernel: "nearest", fit: "fill" })
      .ensureAlpha()
      .raw()
      .toBuffer({ resolveWithObject: true });
    const transparent = input.transparent !== false;
    const corner: [number, number, number, number] | null = transparent
      ? [data[0]!, data[1]!, data[2]!, data[3]!]
      : null;
    const pixels: Array<{ x: number; y: number; color: string }> = [];
    for (let y = 0; y < info.height; y++) {
      for (let x = 0; x < info.width; x++) {
        const offset = (y * info.width + x) * 4;
        const rgba: [number, number, number, number] = [
          data[offset]!,
          data[offset + 1]!,
          data[offset + 2]!,
          data[offset + 3]!,
        ];
        if (rgba[3]! < 24) continue;
        if (corner && colorDistance(rgba, corner) < 42) continue;
        const snapped = nearestPaletteColor(rgba, colors);
        pixels.push({ x, y, color: snapped });
      }
    }
    if (!pixels.length) throw new Error("The imported image became fully transparent.");
    const recipe: PixelRecipe = {
      version: 1,
      name: slugify(input.name),
      width: input.width,
      height: input.height,
      palette: buildPalette(preset),
      frames: [{ name: "imported", duration: 400, pixels }],
      animations: { idle: { frames: ["imported"] } },
    };
    return this.persistNewAsset({
      projectId: project.id,
      characterId: null,
      name: input.name.trim() || image.fileName,
      kind: "item",
      engine: "imported",
      prompt: image.prompt,
      seed: image.seed,
      paletteId: input.paletteId,
      recipe,
      parentAssetId: null,
    });
  }

  async saveFrames(
    assetId: string,
    frames: PixelFrameInput[],
    dimensions?: { width: number; height: number },
    options?: {
      palette?: string[];
      animations?: Record<string, { frames: string[]; loop?: boolean }>;
    }
  ): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(assetId);
    if (!asset) throw new Error("Pixel asset not found.");
    if (!frames.length) throw new Error("At least one frame is required.");
    const width = dimensions?.width ?? asset.width;
    const height = dimensions?.height ?? asset.height;
    this.assertSize(width, height);
    const palette = options?.palette
      ? normalizePalette(options.palette)
      : asset.palette.length
        ? asset.palette
        : paletteColors(getPalettePreset(asset.paletteId));
    const existing = this.repo.pixel.getFrames(assetId);
    const engine = await loadPixelEngine();
    const previous = JSON.parse(asset.recipeJson) as PixelRecipe;
    const ordered = [...frames].sort((a, b) => a.index - b.index);
    const existingById = new Map(existing.filter((frame) => frame.id).map((frame) => [frame.id, frame]));
    const usedIds = new Set<string>();
    const usedNames = new Set<string>();
    const nextFrames: NonNullable<PixelRecipe["frames"]> = [];
    const nextIds: string[] = [];
    const renamed = new Map<string, string>();
    for (const [index, frame] of ordered.entries()) {
      const buffer = await dataUrlToPng(frame.dataUrl);
      const id = this.resolveFrameId(frame, usedIds);
      const name = uniqueFrameName(frame.name.trim() || `frame_${index + 1}`, usedNames);
      const original = existingById.get(id);
      if (original && !renamed.has(original.name)) renamed.set(original.name, name);
      nextIds.push(id);
      nextFrames.push({
        name,
        duration: Math.max(1, Math.min(60000, Math.round(frame.durationMs))),
        pixels: buildPixelsFromImage(engine, buffer, width, height),
      });
    }
    const animations: NonNullable<PixelRecipe["animations"]> = {};
    const sourceAnimations = options?.animations ?? previous.animations ?? {};
    for (const [name, animation] of Object.entries(sourceAnimations)) {
      const mapped = animation.frames
        .map((frameName) => renamed.get(frameName) ?? frameName)
        .filter((frameName) => nextFrames.some((frame) => frame.name === frameName));
      if (mapped.length) animations[name] = { frames: mapped, loop: animation.loop };
    }
    if (!Object.keys(animations).length) {
      animations.idle = { frames: nextFrames.map((frame) => frame.name) };
    }
    const recipe: PixelRecipe = {
      version: 1,
      name: previous.name ?? slugify(asset.name),
      width,
      height,
      palette: previous.palette ?? buildPalette(getPalettePreset(asset.paletteId)),
      frames: nextFrames,
      animations,
    };
    const render = await renderRecipe(recipe);
    const version = asset.version + 1;
    const directory = this.assetDirectory(asset.id);
    const finalDirectory = this.versionDirectory(asset.id, version);
    await this.assertVersionSlot(asset.id, version);
    const staging = this.stagingDirectory(asset.id);
    let committed = false;
    try {
      const staged = await writeRenderFiles(engine, render, staging);
      await fs.mkdir(path.dirname(finalDirectory), { recursive: true });
      await fs.rename(staging, finalDirectory);
      committed = true;
      const written = rebaseRenderFiles(staged, staging, finalDirectory);
      this.repo.pixel.replaceFrames(
        asset.id,
        render.frames.map((frame, index) => ({
          id: nextIds[index]!,
          index,
          name: frame.name,
          durationMs: frame.duration,
          filePath: written.framePaths[index]!,
        })),
        {
          recipeJson: JSON.stringify(recipe),
          previewPath: written.previewPath,
          frameCount: render.frames.length,
          version,
          width,
          height,
          palette,
        }
      );
    } catch (error) {
      if (committed) {
        await fs.rm(finalDirectory, { recursive: true, force: true }).catch(() => undefined);
      }
      throw error;
    } finally {
      await fs.rm(staging, { recursive: true, force: true }).catch(() => undefined);
    }
    await this.removeLegacyFrameFiles(directory);
    if (existing.length !== render.frames.length) {
      this.logger.log(
        "INFO",
        "pixel",
        `Asset ${asset.name} frame count changed from ${existing.length} to ${render.frames.length}`
      );
    }
    return this.buildDetail(asset.id);
  }

  async saveAnimations(
    assetId: string,
    animations: PixelAnimationInput[]
  ): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(assetId);
    if (!asset) throw new Error("Pixel asset not found.");
    if (!animations.length) throw new Error("At least one animation clip is required.");
    if (animations.length > 64) throw new Error("An asset supports at most 64 animation clips.");
    const frames = this.repo.pixel.getFrames(assetId);
    if (!frames.length) throw new Error("This asset has no frames to animate.");
    const validNames = new Set(frames.map((frame) => frame.name));
    const usedNames = new Set<string>();
    const next: NonNullable<PixelRecipe["animations"]> = {};
    for (const animation of animations) {
      const name = animation.name.trim().slice(0, 60);
      if (!name) throw new Error("Every animation clip needs a name.");
      if (usedNames.has(name.toLowerCase())) {
        throw new Error(`Animation clip "${name}" is defined twice.`);
      }
      usedNames.add(name.toLowerCase());
      const seen = new Set<string>();
      const clipFrames: string[] = [];
      for (const frameName of animation.frames) {
        if (!validNames.has(frameName)) {
          throw new Error(`Animation clip "${name}" references a missing frame "${frameName}".`);
        }
        if (!seen.has(frameName)) {
          seen.add(frameName);
          clipFrames.push(frameName);
        }
      }
      if (!clipFrames.length) throw new Error(`Animation clip "${name}" has no frames.`);
      next[name] = { frames: clipFrames, loop: animation.loop };
    }
    const recipe = JSON.parse(asset.recipeJson) as PixelRecipe;
    recipe.animations = next;
    this.repo.pixel.updateRecipe(assetId, JSON.stringify(recipe), asset.version + 1);
    return this.buildDetail(assetId);
  }

  async listVersions(assetId: string): Promise<PixelAssetVersion[]> {
    if (!this.repo.pixel.getAsset(assetId)) throw new Error("Pixel asset not found.");
    const rows = this.repo.pixel.listVersions(assetId);
    return Promise.all(
      rows.map(async (row) => ({
        id: row.id,
        assetId: row.assetId,
        version: row.version,
        previewDataUrl: await readFileDataUrl(row.previewPath).catch(() => ""),
        createdAt: row.createdAt,
      }))
    );
  }

  async saveAssetPalette(assetId: string, colors: string[]): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(assetId);
    if (!asset) throw new Error("Pixel asset not found.");
    const palette = normalizePalette(colors);
    this.repo.pixel.updatePalette(assetId, palette, asset.version + 1);
    return this.buildDetail(assetId);
  }

  async getAssetVersion(assetId: string, version: number): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(assetId);
    if (!asset) throw new Error("Pixel asset not found.");
    const row = this.repo.pixel.getVersion(assetId, version);
    if (!row) throw new Error(`Version ${version} does not exist for this asset.`);
    const recipe = JSON.parse(row.recipeJson) as PixelRecipe;
    let framesDirectory = path.dirname(row.previewPath);
    if (!fsSync.existsSync(path.join(framesDirectory, "frame_000.png"))) {
      for (let candidate = version; candidate >= 1; candidate -= 1) {
        const directory = this.versionDirectory(assetId, candidate);
        if (fsSync.existsSync(path.join(directory, "frame_000.png"))) {
          framesDirectory = directory;
          break;
        }
      }
    }
    const frames = await Promise.all(
      recipe.frames.map(async (frame, index) => {
        const filePath = path.join(
          framesDirectory,
          `frame_${String(index).padStart(3, "0")}.png`
        );
        const dataUrl = await readFileDataUrl(filePath).catch(() => "");
        if (!dataUrl) {
          throw new Error(
            `Version ${version} is missing frame file ${path.basename(filePath)}.`
          );
        }
        return {
          id: `${assetId}:${version}:${index}`,
          index,
          name: frame.name,
          durationMs: frame.duration,
          dataUrl,
        };
      })
    );
    const nameToIndex = new Map(frames.map((frame) => [frame.name, frame.index]));
    const animations: Record<string, PixelAnimationRecord> = {};
    for (const [name, animation] of Object.entries(recipe.animations ?? {})) {
      const indices = animation.frames
        .map((frameName) => nameToIndex.get(frameName))
        .filter((index): index is number => index !== undefined);
      if (!indices.length) continue;
      animations[name] = {
        frames: indices,
        loop: animation.loop !== false,
        duration: indices.reduce((sum, index) => sum + (frames[index]?.durationMs ?? 100), 0),
      };
    }
    return {
      ...asset,
      version,
      width: recipe.width,
      height: recipe.height,
      palette: row.palette.length ? row.palette : asset.palette,
      previewDataUrl: await readFileDataUrl(row.previewPath).catch(() => ""),
      frames,
      animations,
    };
  }

  async restoreVersion(assetId: string, version: number): Promise<PixelAssetDetail> {
    const target = await this.getAssetVersion(assetId, version);
    const current = this.repo.pixel.getFrames(assetId);
    const idsByName = new Map(current.map((frame) => [frame.name, frame.id]));
    const inputs: PixelFrameInput[] = target.frames.map((frame, index) => ({
      id:
        current[index]?.name === frame.name
          ? current[index]!.id
          : idsByName.get(frame.name),
      index,
      name: frame.name,
      durationMs: frame.durationMs,
      dataUrl: frame.dataUrl,
    }));
    const targetRecipe = JSON.parse(target.recipeJson) as PixelRecipe;
    const restored = await this.saveFrames(
      assetId,
      inputs,
      { width: target.width, height: target.height },
      {
        palette: target.palette,
        animations: targetRecipe.animations,
      }
    );
    this.logger.log(
      "INFO",
      "pixel",
      `Restored ${target.name} to version ${version} as version ${restored.version}`
    );
    return restored;
  }

  listPaletteLibrary(): PixelSavedPalette[] {
    return this.repo.pixel.listPalettes();
  }

  savePaletteLibraryEntry(input: PixelSavedPaletteInput): PixelSavedPalette {
    const name = input.name.trim().slice(0, 80);
    if (!name) throw new Error("A palette needs a name.");
    return this.repo.pixel.savePalette({
      id: input.id,
      name,
      colors: normalizePalette(input.colors),
    });
  }

  deletePaletteLibraryEntry(id: string): boolean {
    return this.repo.pixel.deletePalette(id);
  }

  renameAsset(id: string, name: string): PixelAssetRecord {
    if (!this.repo.pixel.renameAsset(id, name)) throw new Error("Pixel asset not found.");
    const asset = this.repo.pixel.getAsset(id)!;
    return { ...asset, previewDataUrl: this.readPreview(asset) };
  }

  async duplicateAsset(id: string, name?: string): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(id);
    if (!asset) throw new Error("Pixel asset not found.");
    const frames = this.repo.pixel.getFrames(id);
    const newId = randomUUID();
    const directory = this.versionDirectory(newId, 1);
    const previewPath = path.join(directory, "preview.png");
    try {
      await fs.mkdir(directory, { recursive: true });
      const copied: Array<{ id: string; index: number; name: string; durationMs: number; filePath: string }> = [];
      for (const frame of frames) {
        const target = path.join(directory, path.basename(frame.filePath));
        await fs.copyFile(frame.filePath, target);
        copied.push({ ...frame, id: randomUUID(), filePath: target });
      }
      await fs.copyFile(asset.previewPath, previewPath);
      this.repo.pixel.insertAsset(
        {
          id: newId,
          projectId: asset.projectId,
          characterId: asset.characterId,
          name: name?.trim() || `${asset.name} copy`,
          kind: asset.kind,
          engine: asset.engine,
          width: asset.width,
          height: asset.height,
          prompt: asset.prompt,
          seed: asset.seed,
          paletteId: asset.paletteId,
          palette: asset.palette,
          recipeJson: asset.recipeJson,
          previewPath,
          parentAssetId: id,
        },
        copied
      );
    } catch (error) {
      await this.removeAssetDirectory(newId);
      throw error;
    }
    return this.buildDetail(newId);
  }

  async deleteAsset(id: string): Promise<boolean> {
    if (!this.repo.pixel.getAsset(id)) return false;
    this.removeAssetDirectory(id);
    return this.repo.pixel.deleteAsset(id);
  }

  async exportAsset(
    id: string,
    format: PixelExportFormat,
    options: PixelExportOptions = {}
  ): Promise<PixelExportResult> {
    const asset = this.repo.pixel.getAsset(id);
    if (!asset) throw new Error("Pixel asset not found.");
    const engine = await loadPixelEngine();
    const recipe = JSON.parse(asset.recipeJson) as PixelRecipe;
    const render = await renderRecipe(recipe);
    const outputDir = path.join(this.paths.pixelExportsDir, asset.id);
    await fs.mkdir(outputDir, { recursive: true });
    const slug = slugify(asset.name);
    const scale = clampScale(options.scale);
    let result: PixelExportResult;
    switch (format) {
      case "png": {
        const index = Math.max(0, Math.min(render.frames.length - 1, options.frameIndex ?? 0));
        const frame = render.frames[index]!;
        const data =
          scale === 1
            ? frame.data
            : engine.scalePixels(frame.data, render.width, render.height, scale);
        const filePath = path.join(outputDir, `${slug}.png`);
        await fs.writeFile(filePath, engine.encodePNG(data, render.width * scale, render.height * scale));
        result = {
          format,
          filePath,
          width: render.width * scale,
          height: render.height * scale,
          frameCount: 1,
        };
        break;
      }
      case "gif": {
        const animation =
          options.animation && render.animations[options.animation]
            ? options.animation
            : Object.keys(render.animations)[0];
        if (!animation) throw new Error("This asset has no animation to export as GIF.");
        const gif = engine.animationGIF(render, animation, { scale });
        const filePath = path.join(outputDir, `${slug}-${animation}.gif`);
        await fs.writeFile(filePath, gif.data);
        result = {
          format,
          filePath,
          width: gif.width,
          height: gif.height,
          frameCount: gif.frames,
          note: gif.notes.length ? gif.notes.join(" ") : undefined,
        };
        break;
      }
      case "apng": {
        const animation =
          options.animation && render.animations[options.animation]
            ? options.animation
            : Object.keys(render.animations)[0];
        if (!animation) throw new Error("This asset has no animation to export as APNG.");
        const sequence = render.animations[animation]!;
        const frames = sequence.frames.map((index) => {
          const frame = render.frames[index]!;
          return {
            data:
              scale === 1
                ? frame.data
                : engine.scalePixels(frame.data, render.width, render.height, scale),
            duration: frame.duration,
          };
        });
        const filePath = path.join(outputDir, `${slug}-${animation}.png`);
        await fs.writeFile(
          filePath,
          engine.encodeAPNG(frames, render.width * scale, render.height * scale, sequence.loop)
        );
        result = {
          format,
          filePath,
          width: render.width * scale,
          height: render.height * scale,
          frameCount: frames.length,
        };
        break;
      }
      default:
        throw new Error(`Unsupported export format: ${String(format)}`);
    }
    this.repo.pixel.recordExport(asset.id, format, result, {
      scale,
      animation: options.animation ?? null,
      frameIndex: options.frameIndex ?? null,
    });
    this.logger.log("INFO", "pixel", `Exported ${asset.name} as ${format} to ${result.filePath}`);
    return result;
  }

  private ensureDefaultProject(): void {
    if (this.repo.pixel.listProjects().length > 0) return;
    this.repo.pixel.saveProject({
      name: "First Pixel Project",
      description: "A home for your first characters, tiles and effects.",
      width: 32,
      height: 32,
    });
  }

  private async persistNewAsset(input: {
    projectId: string;
    characterId: string | null;
    name: string;
    kind: PixelAssetRecord["kind"];
    engine: PixelAssetRecord["engine"];
    prompt: string;
    seed: number;
    paletteId: string;
    recipe: PixelRecipe;
    parentAssetId: string | null;
  }): Promise<PixelAssetDetail> {
    const engineModule = await loadPixelEngine();
    const render = await renderRecipe(input.recipe);
    const id = randomUUID();
    const finalDirectory = this.versionDirectory(id, 1);
    const staging = this.stagingDirectory(id);
    let committed = false;
    try {
      const staged = await writeRenderFiles(engineModule, render, staging);
      await fs.mkdir(path.dirname(finalDirectory), { recursive: true });
      await fs.rename(staging, finalDirectory);
      committed = true;
      const written = rebaseRenderFiles(staged, staging, finalDirectory);
      this.repo.pixel.insertAsset(
        {
          id,
          projectId: input.projectId,
          characterId: input.characterId,
          name: input.name,
          kind: input.kind,
          engine: input.engine,
          width: render.width,
          height: render.height,
          prompt: input.prompt,
          seed: input.seed,
          paletteId: input.paletteId,
          palette: paletteColors(getPalettePreset(input.paletteId)),
          recipeJson: JSON.stringify(input.recipe),
          previewPath: written.previewPath,
          parentAssetId: input.parentAssetId,
        },
        render.frames.map((frame, index) => ({
          id: randomUUID(),
          index,
          name: frame.name,
          durationMs: frame.duration,
          filePath: written.framePaths[index]!,
        }))
      );
    } catch (error) {
      if (committed) {
        await this.removeAssetDirectory(id);
      }
      throw error;
    } finally {
      await fs.rm(staging, { recursive: true, force: true }).catch(() => undefined);
    }
    return this.buildDetail(id);
  }

  private async buildDetail(id: string): Promise<PixelAssetDetail> {
    const asset = this.repo.pixel.getAsset(id);
    if (!asset) throw new Error("Pixel asset not found.");
    const rows = this.repo.pixel.getFrames(id);
    const recipe = JSON.parse(asset.recipeJson) as PixelRecipe;
    const nameToIndex = new Map(rows.map((row) => [row.name, row.index]));
    const animations: Record<string, PixelAnimationRecord> = {};
    for (const [name, animation] of Object.entries(recipe.animations ?? {})) {
      const indices = animation.frames
        .map((frameName) => nameToIndex.get(frameName))
        .filter((index): index is number => index !== undefined);
      if (!indices.length) continue;
      animations[name] = {
        frames: indices,
        loop: animation.loop !== false,
        duration: indices.reduce((sum, index) => sum + (rows[index]?.durationMs ?? 100), 0),
      };
    }
    const frames: PixelFrameRecord[] = await Promise.all(
      rows.map(async (row) => ({
        id: row.id,
        index: row.index,
        name: row.name,
        durationMs: row.durationMs,
        dataUrl: await readFileDataUrl(row.filePath).catch(() => ""),
      }))
    );
    return {
      ...asset,
      previewDataUrl: this.readPreview(asset),
      frames,
      animations,
    };
  }

  private readPreview(asset: PixelAssetRecord): string {
    try {
      return pngToDataUrl(fsSync.readFileSync(asset.previewPath));
    } catch {
      return "";
    }
  }

  private assetDirectory(id: string): string {
    return path.join(this.paths.pixelAssetsDir, id);
  }

  private versionDirectory(assetId: string, version: number): string {
    return path.join(this.assetDirectory(assetId), "versions", String(version));
  }

  private stagingDirectory(assetId: string): string {
    return path.join(this.assetDirectory(assetId), `.staging-${randomUUID()}`);
  }

  private async assertVersionSlot(assetId: string, version: number): Promise<void> {
    const directory = this.versionDirectory(assetId, version);
    if (!fsSync.existsSync(directory)) return;
    if (this.repo.pixel.hasVersion(assetId, version)) {
      throw new Error(`Version ${version} already exists; reload the asset and try again.`);
    }
    // A crash between the atomic directory move and the database commit leaves an
    // unreferenced version directory behind; it is safe to discard.
    await fs.rm(directory, { recursive: true, force: true });
  }

  private resolveFrameId(frame: PixelFrameInput, usedIds: Set<string>): string {
    const requested = frame.id?.trim();
    const id = requested && !usedIds.has(requested) ? requested : randomUUID();
    usedIds.add(id);
    return id;
  }

  private async removeAssetDirectory(id: string): Promise<void> {
    const directory = path.resolve(this.assetDirectory(id));
    const root = path.resolve(this.paths.pixelAssetsDir);
    if (!directory.startsWith(root + path.sep)) return;
    await fs.rm(directory, { recursive: true, force: true }).catch(() => undefined);
  }

  private async removeLegacyFrameFiles(directory: string): Promise<void> {
    const entries = await fs.readdir(directory).catch(() => [] as string[]);
    await Promise.all(
      entries
        .filter((entry) => /^frame_\d+\.png$/.test(entry))
        .map((entry) => fs.rm(path.join(directory, entry), { force: true }).catch(() => undefined))
    );
  }

  private assertSize(width: number, height: number): void {
    if (
      !Number.isInteger(width) ||
      !Number.isInteger(height) ||
      width < 8 ||
      height < 8 ||
      width > MAX_ASSET_SIDE ||
      height > MAX_ASSET_SIDE
    ) {
      throw new Error(`Pixel assets must be between 8 and ${MAX_ASSET_SIDE} pixels per side.`);
    }
  }
}

function rebaseRenderFiles(
  written: { framePaths: string[]; previewPath: string },
  fromDirectory: string,
  toDirectory: string
): { framePaths: string[]; previewPath: string } {
  const rebase = (filePath: string): string =>
    path.join(toDirectory, path.relative(fromDirectory, filePath));
  return {
    framePaths: written.framePaths.map(rebase),
    previewPath: rebase(written.previewPath),
  };
}

function uniqueFrameName(raw: string, used: Set<string>): string {
  const base = raw.trim() || "frame";
  let candidate = base;
  let suffix = 2;
  while (used.has(candidate.toLowerCase())) {
    const marker = `_${suffix}`;
    candidate = `${base.slice(0, Math.max(1, 60 - marker.length))}${marker}`;
    suffix += 1;
  }
  used.add(candidate.toLowerCase());
  return candidate;
}

function normalizePalette(colors: string[]): string[] {
  if (!Array.isArray(colors) || colors.length === 0) {
    throw new Error("A palette needs at least one colour.");
  }
  if (colors.length > 64) throw new Error("A palette supports at most 64 colours.");
  const seen = new Set<string>();
  const normalized: string[] = [];
  for (const entry of colors) {
    const value = String(entry).trim().toLowerCase();
    if (!/^#[0-9a-f]{6}([0-9a-f]{2})?$/.test(value)) {
      throw new Error(`Palette colour "${entry}" is not a hex colour.`);
    }
    if (seen.has(value)) continue;
    seen.add(value);
    normalized.push(value);
  }
  return normalized;
}

function clampScale(value: number | undefined): number {
  if (value === undefined) return 1;
  if (!Number.isInteger(value) || value < 1 || value > 8) {
    throw new Error("Export scale must be a whole number from 1 to 8.");
  }
  return value;
}

function colorDistance(
  a: [number, number, number, number],
  b: [number, number, number, number]
): number {
  return Math.sqrt(
    (a[0] - b[0]) ** 2 + (a[1] - b[1]) ** 2 + (a[2] - b[2]) ** 2
  );
}

function nearestPaletteColor(
  rgba: [number, number, number, number],
  palette: string[]
): string {
  let best = palette[0] ?? "#ffffff";
  let bestDistance = Number.POSITIVE_INFINITY;
  for (const color of palette) {
    const hex = color.replace("#", "");
    const candidate: [number, number, number, number] = [
      parseInt(hex.slice(0, 2), 16),
      parseInt(hex.slice(2, 4), 16),
      parseInt(hex.slice(4, 6), 16),
      255,
    ];
    const distance = colorDistance(rgba, candidate);
    if (distance < bestDistance) {
      bestDistance = distance;
      best = color;
    }
  }
  return best;
}
