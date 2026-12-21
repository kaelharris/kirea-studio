# Pixel Studio

Local pixel-art asset workbench: deterministic Pixelbolt recipes, an RGBA frame
editor, clip authoring, palettes, versioning, and PNG/GIF/APNG export.

## Retirement notice (2026-12-21)

Sprite production was removed from Kirea Studio's product scope. The following
are **intentionally retired**, not missing or deferred, and were deleted from
the Electron main/renderer layers and excluded from the native Tauri port:

- **SpriteKiln integration** — the GPL-3.0 external ComfyUI backend, its
  provider (`PixelAiService` / `SpriteKilnProvider`), readiness panel,
  workflow catalog (text→pixel, image→pixel, reference-guided, inpaint,
  direction rotation), and every `pixelAi*` IPC channel.
- **Sprite sheets** — sheet building and the `sheet` export format.
- **Game-ready packages** — ZIP/Godot/Unity/Phaser package planning, export,
  integrity re-open, and the opt-in engine verification suite.
- **Character view turnarounds** — `generatePixelCharacterViews` (the native
  Tauri command was never published; the Electron bridge method is gone).
- **Generation sidecars** — `generation.json` provenance files are no longer
  read, written, copied between versions, or surfaced.

User data is untouched by the retirement: the legacy `sheet_path` column stays
in the database schema (neither read nor written), older `generation.json`
files remain on disk unsurfaced, and every pixel asset, frame PNG, version,
palette and character created before the change still loads, renders, exports
PNG/GIF/APNG, and edits exactly as before. General image generation, image
editing and pixel-art generation through ordinary models are unaffected —
they never lived in this subsystem.

## Engine

| Engine | License | Role | Shipped |
|---|---|---|---|
| Pixelbolt 0.17.0 (`external/pixel-engines/pixelbolt`) | MIT | Deterministic local renderer. Renders recipes to PNG frames, GIF/APNG | Yes — `resources/pixel-engines/pixelbolt` |

Pixel Studio does not start, install, configure, or download anything for any
AI backend, and it does not modify SD 1.5, SDXL, LoRA, or ComfyUI folders.

## Architecture (Electron reference layer)

```
Renderer PixelStudioPage
  └─ window.kireaStudio pixel bridge
       └─ pixel-handlers (IPC)
            └─ PixelService (src/main/pixel/pixel-service.ts)
                 ├─ StudioRepository (pixel_projects / characters / assets /
                 │                    frames / animations / palettes / versions)
                 └─ pixel-engine (vendored Pixelbolt: render, encode, scale)
```

Files on disk:  `<userData>/pixel-assets/<assetId>/frame_###.png, preview.png`
and `versions/<n>/…`
Exports:        `<userData>/pixel-exports/<assetId>/…`

The native Tauri port mirrors this service (`src-tauri/src/pixel_store.rs`,
`pixel_recipe.rs`, `pixelbolt.rs`) with the same storage layout, recipe
grammar, validation messages and export surface (png/gif/apng only).

## Settings

The retired `pixelBackendHost`, `pixelBackendPort` and `pixelBackendWorkflowRoot`
keys are no longer exposed. Persisted settings files that still contain them are
tolerated: unknown keys round-trip harmlessly and the app ignores them.

## Feature surfaces

| Tab | Scope |
|---|---|
| **Characters** | Persistent identity (name, palette, seed, reference asset, description). Deterministic Pixelbolt character renders linked to the identity; use-another-asset-as-reference; delete |
| **Generate** | Asset kinds character / creature / weapon / item / object / tileset / environment / effect from seeded recipes; palette, size, seed, prompt note; result records recipe provenance |
| **Animation** | Asset picker, real per-frame playback with durations, 0.5–2× speed, loop, onion skin, 2–16× zoom, timeline reorder/duplicate/delete, per-frame duration edits, clip authoring (named clips, chip selection, rename, per-clip loop, FPS normalization, membership editing), GIF export honoring the selected clip |
| **Editor** | RGBA canvas (pencil/eraser/picker/fill/line/rect/ellipse/select/move/crop/pan), 30-step undo, palette tools (used colors, add/change/remove, global replace, mapping, JSON import/export, saved palettes), frame duplicate/revert/compare, staging-safe saves |
| **Library** | Search, kind and character filters, thumbnails, Edit, Animate, open parent character/asset, rename, duplicate, delete, version history with previews, compare and restore, import from the Kirea image library (nearest-neighbour downsample, corner-colour knockout, palette snapping), PNG/GIF/APNG export |

## Data model

| Table | Holds |
|---|---|
| `pixel_projects` | Name, description, canvas size |
| `pixel_characters` | Identity: name, palette, seed, reference asset, description |
| `pixel_assets` | Kind, engine, prompt, seed, palette, dimensions, frame count, version, recipe JSON, preview path, parent asset |
| `pixel_frames` | Per-frame file path, duration, order |
| `pixel_palettes` | Saved cross-project palettes |
| `pixel_versions` | Version rows with recipe + preview snapshots |

`recipeJson` holds the Pixelbolt recipe (frames as palette-keyed pixel lists
plus animation clips), so every asset can be re-rendered deterministically.
Clips are stored by frame name, so renaming a frame keeps the clip intact and
deleting a frame removes it from every clip. Saving edited frames increments
the asset version, rewrites the recipe, and re-renders the preview. Saving
only clip metadata (or only the palette) increments the version and records a
version row while reusing existing frame PNGs — history without a second asset
system.

## Export

One file at a time from the asset dialog or the Animation toolbar:

| Format | Behavior |
|---|---|
| PNG | Single frame (frame picker / `frameIndex`), nearest-neighbour scale 1–8× |
| GIF | Selected animation clip, scale, exact-colour table, user-visible notes for timing/colour caveats |
| APNG | Selected animation clip with per-frame delays and loop flag |

Asking for any retired format (`sheet`, `zip`, `godot`, `unity`, `phaser`) is
rejected as an unsupported format, in both Electron and the native port.

## What is deterministic

All Pixel Studio rendering is local and seeded: Generate, editing, animation,
versioning, and export complete in well under a second per asset, work
offline, and involve no model. Pixelbolt rendering is CPU-only.

## Verification

```powershell
npm run typecheck     # renderer + main
npm test              # Vitest; includes tests/unit/pixel-studio.test.ts
node scripts/verify-pixel-render-node.mjs   # Rust↔pixelbolt differential gate
cargo test --lib      # in src-tauri
```

The differential gate rebuilds every recipe with the vendored engine in Node
and deep-compares frames, palettes, animation maps, frame-0 PNG, APNG
structure/pixels, and GIF bytes/metadata against the Rust port (32 cases).
The live CDP harness (`scripts/verify-pixel-native.mjs`) additionally asserts
that the retired bridge methods are absent and that sheet/zip exports are
rejected, so the retirement cannot silently regress.

## Limitations

- Assets are capped at 256 px per side and 256 frames per animation by Pixelbolt.
- The crop tool requires a selection larger than 1 px and applies to every frame.
- Undo history resets when a version is saved; use Revert frame or version Restore after saving.
- Selection is rectangular only; there is no lasso or magic-wand selection, and Move drags the selected pixels within the active frame only.
- Editing works on one frame at a time; there are no layers and no multi-frame brush.
- Duplicated frames have no saved baseline until the next save, so Revert and Compare are disabled for them.
- Palette-only and clip-only versions reuse the current preview image; clip duration is authoritative in the recipe and in GIF export.
- Version previews in the Library show the first frame only; per-frame comparison across versions is done by restoring or opening the editor.
- There is no cloud sync or collaboration; everything stays in the local app data directory.
