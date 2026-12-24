// Canvas PNG/PDF export: native mirror of src/main/stories/canvas-exporter.ts,
// src/shared/canvas-layout.ts and src/shared/canvas-html.ts.
//
// Electron renders storyboard HTML in a hidden BrowserWindow and uses
// capturePage()/printToPDF(). The native port renders the byte-identical
// document in a hidden WebView2 window and drives CapturePreview / PrintToPdf
// through the WebView2 COM interfaces reached via `with_webview`.
//
// Documented parity divergences (see docs/migration/FEATURE_PARITY_MATRIX.md):
// 1. Media URLs use the Windows custom-protocol workaround form
//    `http://kirea-media.localhost/?p=…` instead of `kirea-media://image/?p=…`
//    (same query string, served by the same registered scheme handler).
// 2. The injected document carries a small paint-watch script (fonts + images
//    + 60 ms settle, mirroring waitForPagePaint) because ExecuteScript cannot
//    await a page promise the way webContents.executeJavaScript does. The
//    storyboard markup itself is byte-identical; the script is appended after
//    the mirrored document.
// 3. Print paper size is px/96 inches with margins 0 (equivalent to
//    preferCSSPageSize with the mirrored `@page { size: … }` rule) and is
//    clamped to WebView2's 6-inch minimum, so pages narrower than 576 px
//    print larger than Electron produces.
// 4. The PNG directory picker cannot customize the button label
//    ("Export here" is Electron-only).
// 5. Capture/print steps carry explicit timeouts (30 s) instead of awaiting
//    forever like the Electron flow.
// 6. Export currently requires Windows (the migration target platform); other
//    OSes get an explicit error instead of a silent fallback.

use crate::library_store::get_image_by_id_from_db;
use crate::model_vault::open_vault_db;
use crate::story_store;
use crate::time_util::chrono_now;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

// ---------------------------------------------------------------------------
// shared/canvas-layout.ts port
// ---------------------------------------------------------------------------

fn js_min(a: f64, b: f64) -> f64 {
    // Math.min/Math.max propagate NaN; f64::min/max swallow it.
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

fn js_max(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    js_min(max, js_max(min, value))
}

fn canvas_grid_for(template: &str, page_width: f64, page_height: f64) -> (u32, u32) {
    match template {
        "grid_3x3" => (3, 3),
        "filmstrip" => {
            if page_width >= page_height {
                (4, 1)
            } else {
                (1, 4)
            }
        }
        // "freeform" and the default case both use 2x3.
        _ => (2, 3),
    }
}

fn canvas_panels_per_page(template: &str, page_width: f64, page_height: f64) -> usize {
    let (columns, rows) = canvas_grid_for(template, page_width, page_height);
    (columns * rows) as usize
}

type Slot = [f64; 4];

fn compute_canvas_slots(
    page_width: f64,
    page_height: f64,
    margin: f64,
    gutter: f64,
    grid: (u32, u32),
) -> Vec<Slot> {
    let safe_margin = js_max(0.0, margin);
    let safe_gutter = js_max(0.0, gutter);
    let content_width = js_max(1.0, page_width - safe_margin * 2.0);
    let content_height = js_max(1.0, page_height - safe_margin * 2.0);
    let columns = grid.0 as f64;
    let rows = grid.1 as f64;
    let cell_width = js_max(
        1.0,
        (content_width - safe_gutter * (columns - 1.0)) / columns,
    );
    let cell_height = js_max(1.0, (content_height - safe_gutter * (rows - 1.0)) / rows);

    let mut slots = Vec::with_capacity((columns * rows) as usize);
    for row in 0..grid.1 {
        for column in 0..grid.0 {
            slots.push([
                safe_margin + column as f64 * (cell_width + safe_gutter),
                safe_margin + row as f64 * (cell_height + safe_gutter),
                cell_width,
                cell_height,
            ]);
        }
    }
    slots
}

fn freeform_slot(
    item: &Value,
    page_width: f64,
    page_height: f64,
    margin: f64,
    fallback: Slot,
) -> Slot {
    let x = item.get("x").and_then(Value::as_f64);
    let y = item.get("y").and_then(Value::as_f64);
    let width = item.get("width").and_then(Value::as_f64);
    let height = item.get("height").and_then(Value::as_f64);
    let has_geometry = x.is_some_and(f64::is_finite)
        && y.is_some_and(f64::is_finite)
        && width.is_some_and(f64::is_finite)
        && height.is_some_and(f64::is_finite)
        && width.unwrap_or_default() > 0.0
        && height.unwrap_or_default() > 0.0;
    if !has_geometry {
        return fallback;
    }

    let content_width = js_max(1.0, page_width - margin * 2.0);
    let content_height = js_max(1.0, page_height - margin * 2.0);
    let x = clamp(x.unwrap_or_default(), 0.0, 1.0);
    let y = clamp(y.unwrap_or_default(), 0.0, 1.0);
    let width = clamp(width.unwrap_or_default(), 0.02, 1.0 - x);
    let height = clamp(height.unwrap_or_default(), 0.02, 1.0 - y);
    [
        margin + x * content_width,
        margin + y * content_height,
        width * content_width,
        height * content_height,
    ]
}

fn trim_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.trim().to_string(),
        _ => String::new(),
    }
}

fn resolve_canvas_caption(mode: &str, item: &Value, scene: Option<&Value>) -> String {
    let override_text = trim_text(item.get("captionOverride"));
    if !override_text.is_empty() {
        return override_text;
    }
    if mode == "none" {
        return String::new();
    }
    let Some(scene) = scene else {
        return String::new();
    };
    match mode {
        "synopsis" => {
            let synopsis = trim_text(scene.get("synopsis"));
            if synopsis.is_empty() {
                trim_text(scene.get("title"))
            } else {
                synopsis
            }
        }
        "prompt" => {
            let prompt = trim_text(scene.get("prompt"));
            if !prompt.is_empty() {
                return prompt;
            }
            let synopsis = trim_text(scene.get("synopsis"));
            if synopsis.is_empty() {
                trim_text(scene.get("title"))
            } else {
                synopsis
            }
        }
        // "scene_title" and the default case.
        _ => trim_text(scene.get("title")),
    }
}

pub(crate) struct LayoutPanel {
    pub item: Value,
    pub page_position: usize,
    pub slot: Slot,
    pub caption: String,
    pub scene: Option<Value>,
}

pub(crate) struct LayoutPage {
    pub width: f64,
    pub height: f64,
    pub panels: Vec<LayoutPanel>,
}

pub(crate) fn build_canvas_pages(
    canvas: &Value,
    items: &[Value],
    scenes: &[Value],
) -> Vec<LayoutPage> {
    if items.is_empty() {
        return Vec::new();
    }

    let scene_by_id: HashMap<&str, &Value> = scenes
        .iter()
        .filter_map(|scene| {
            scene
                .get("id")
                .and_then(Value::as_str)
                .map(|id| (id, scene))
        })
        .collect();

    let mut ordered: Vec<&Value> = items.iter().collect();
    ordered.sort_by(|a, b| {
        let pa = a.get("position").and_then(Value::as_f64).unwrap_or(0.0);
        let pb = b.get("position").and_then(Value::as_f64).unwrap_or(0.0);
        if pa.is_nan() || pb.is_nan() {
            std::cmp::Ordering::Equal
        } else {
            pa.partial_cmp(&pb).unwrap_or(std::cmp::Ordering::Equal)
        }
    });

    let template = canvas
        .get("template")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let page_width = canvas
        .get("pageWidth")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let page_height = canvas
        .get("pageHeight")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let margin = canvas.get("margin").and_then(Value::as_f64).unwrap_or(0.0);
    let gutter = canvas.get("gutter").and_then(Value::as_f64).unwrap_or(0.0);
    let caption_mode = canvas
        .get("captionMode")
        .and_then(Value::as_str)
        .unwrap_or_default();

    let per_page = canvas_panels_per_page(template, page_width, page_height);
    let grid = canvas_grid_for(template, page_width, page_height);
    let grid_slots = compute_canvas_slots(page_width, page_height, margin, gutter, grid);

    let mut pages: Vec<LayoutPage> = Vec::new();
    let mut start = 0usize;
    while start < ordered.len() {
        let page_items = &ordered[start..(start + per_page).min(ordered.len())];
        let panels = page_items
            .iter()
            .enumerate()
            .map(|(page_position, item)| {
                let scene_id = item.get("sceneId").and_then(Value::as_str);
                let scene = scene_id.and_then(|scene_id| scene_by_id.get(scene_id).copied());
                let fallback = grid_slots
                    .get(page_position)
                    .copied()
                    .or_else(|| grid_slots.first().copied())
                    .unwrap_or([0.0, 0.0, 1.0, 1.0]);
                let slot = if template == "freeform" {
                    freeform_slot(item, page_width, page_height, margin, fallback)
                } else {
                    fallback
                };
                LayoutPanel {
                    item: (*item).clone(),
                    page_position,
                    slot,
                    caption: resolve_canvas_caption(caption_mode, item, scene),
                    scene: scene.cloned(),
                }
            })
            .collect();
        pages.push(LayoutPage {
            width: page_width,
            height: page_height,
            panels,
        });
        start += per_page;
    }
    pages
}

// ---------------------------------------------------------------------------
// shared/canvas-html.ts port
// ---------------------------------------------------------------------------

pub(crate) fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn sanitize_color(value: &str) -> String {
    let trimmed = value.trim();
    let digits = trimmed.strip_prefix('#').unwrap_or("");
    let valid =
        (digits.len() == 3 || digits.len() == 6) && digits.chars().all(|c| c.is_ascii_hexdigit());
    if valid {
        trimmed.to_string()
    } else {
        "#0B0B0F".to_string()
    }
}

/// Mirror of `${Math.max(0, Math.round(value * 100) / 100)}px` with JS
/// Number-to-string semantics (integers without decimals, no trailing zeros).
fn px(value: f64) -> String {
    if !value.is_finite() {
        return "NaNpx".to_string();
    }
    // Math.round = floor(x + 0.5) (rounds half toward +Infinity).
    let hundredths = (value * 100.0 + 0.5).floor().max(0.0) as i64;
    if hundredths % 100 == 0 {
        format!("{}px", hundredths / 100)
    } else if hundredths % 10 == 0 {
        format!("{}.{}px", hundredths / 100, (hundredths % 100) / 10)
    } else {
        format!("{}.{:02}px", hundredths / 100, hundredths % 100)
    }
}

fn clamp01(value: f64) -> f64 {
    if !value.is_finite() {
        0.5
    } else {
        js_min(1.0, js_max(0.0, value))
    }
}

/// Mirror of `Number.prototype.toFixed(2)` for non-negative finite inputs:
/// correct decimal expansion of the IEEE-754 value rounded half away from zero,
/// always two decimals.
fn to_fixed_2(value: f64) -> String {
    let mut hundredths = (value * 100.0).floor() as i128;
    let fraction = value * 100.0 - hundredths as f64;
    if fraction > 0.5 {
        hundredths += 1;
    } else if fraction == 0.5 {
        // Exact binary ties: JS rounds away from zero.
        hundredths += 1;
    }
    format!("{}.{:02}", hundredths / 100, hundredths % 100)
}

pub(crate) struct HtmlPanel {
    pub slot: Slot,
    pub image_src: Option<String>,
    pub fit: String,
    pub caption: String,
    pub overlays: Vec<Value>,
    pub alt: String,
}

pub(crate) struct HtmlPage {
    pub width: f64,
    pub height: f64,
    pub panels: Vec<HtmlPanel>,
}

pub(crate) fn build_storyboard_html(
    canvas_background: &str,
    canvas_page_width: f64,
    canvas_page_height: f64,
    pages: &[HtmlPage],
    title: &str,
) -> String {
    let page_width = pages
        .first()
        .map(|page| page.width)
        .unwrap_or(canvas_page_width);
    let page_height = pages
        .first()
        .map(|page| page.height)
        .unwrap_or(canvas_page_height);
    let background = sanitize_color(canvas_background);
    let multi_page = pages.len() > 1;

    let page_markup = pages
        .iter()
        .enumerate()
        .map(|(page_index, page)| {
            let panels: String = page
                .panels
                .iter()
                .map(|panel| {
                    let [x, y, width, height] = panel.slot;
                    let panel_style = format!(
                        "left:{};top:{};width:{};height:{}",
                        px(x),
                        px(y),
                        px(width),
                        px(height)
                    );
                    let media = match &panel.image_src {
                        Some(src) => format!(
                            "<img src=\"{}\" alt=\"{}\" style=\"object-fit:{}\" />",
                            escape_html(src),
                            escape_html(&panel.alt),
                            if panel.fit == "contain" { "contain" } else { "cover" }
                        ),
                        None => "<div class=\"placeholder\">No image</div>".to_string(),
                    };
                    let caption_trimmed = panel.caption.trim();
                    let caption = if caption_trimmed.is_empty() {
                        String::new()
                    } else {
                        format!("<div class=\"caption\">{}</div>", escape_html(caption_trimmed))
                    };
                    let overlays: String = panel
                        .overlays
                        .iter()
                        .map(|overlay| {
                            let raw_kind = overlay.get("kind").and_then(Value::as_str).unwrap_or_default();
                            let kind = match raw_kind {
                                "speech" | "thought" | "narration" | "text" => raw_kind,
                                _ => "text",
                            };
                            let x = clamp01(overlay.get("x").and_then(Value::as_f64).unwrap_or(f64::NAN)) * 100.0;
                            let y = clamp01(overlay.get("y").and_then(Value::as_f64).unwrap_or(f64::NAN)) * 100.0;
                            let speaker_raw = trim_text(overlay.get("speaker"));
                            let speaker = if speaker_raw.is_empty() {
                                String::new()
                            } else {
                                format!(
                                    "<span class=\"speaker\">{}</span>",
                                    escape_html(&speaker_raw)
                                )
                            };
                            let text = overlay.get("text").and_then(Value::as_str).unwrap_or_default();
                            format!(
                                "<div class=\"overlay {}\" style=\"left:{}%;top:{}%\">{}<span class=\"overlay-text\">{}</span></div>",
                                kind,
                                to_fixed_2(x),
                                to_fixed_2(y),
                                speaker,
                                escape_html(text)
                            )
                        })
                        .collect();
                    format!(
                        "<div class=\"panel\" style=\"{}\">{}{}{}</div>",
                        panel_style, media, caption, overlays
                    )
                })
                .collect();
            let page_number = if multi_page {
                format!(
                    "<div class=\"page-number\">{} / {}</div>",
                    page_index + 1,
                    pages.len()
                )
            } else {
                String::new()
            };
            format!(
                "<section class=\"page\" style=\"width:{};height:{};background:{}\">{}{}</section>",
                px(page.width),
                px(page.height),
                background,
                panels,
                page_number
            )
        })
        .collect::<Vec<String>>()
        .join("\n");

    format!(
        "<!doctype html>\n\
<html lang=\"en\">\n\
<head>\n\
<meta charset=\"utf-8\" />\n\
<title>{}</title>\n\
<style>\n\
  @page {{ size: {} {}; margin: 0; }}\n\
  * {{ box-sizing: border-box; }}\n\
  html, body {{ margin: 0; padding: 0; background: transparent; }}\n\
  body {{\n\
    font-family: \"Segoe UI\", \"Helvetica Neue\", Arial, sans-serif;\n\
    -webkit-font-smoothing: antialiased;\n\
  }}\n\
  .page {{\n\
    position: relative;\n\
    overflow: hidden;\n\
    break-after: page;\n\
    page-break-after: always;\n\
  }}\n\
  .page:last-child {{\n\
    break-after: auto;\n\
    page-break-after: auto;\n\
  }}\n\
  .panel {{\n\
    position: absolute;\n\
    overflow: hidden;\n\
    background: #111118;\n\
    border: 1px solid rgba(255, 255, 255, 0.08);\n\
    border-radius: 6px;\n\
  }}\n\
  .panel img {{\n\
    display: block;\n\
    width: 100%;\n\
    height: 100%;\n\
    object-fit: cover;\n\
  }}\n\
  .placeholder {{\n\
    display: flex;\n\
    align-items: center;\n\
    justify-content: center;\n\
    width: 100%;\n\
    height: 100%;\n\
    color: rgba(255, 255, 255, 0.32);\n\
    font-size: 13px;\n\
    letter-spacing: 0.08em;\n\
    text-transform: uppercase;\n\
    background: repeating-linear-gradient(\n\
      45deg,\n\
      rgba(255, 255, 255, 0.03),\n\
      rgba(255, 255, 255, 0.03) 10px,\n\
      transparent 10px,\n\
      transparent 20px\n\
    );\n\
  }}\n\
  .caption {{\n\
    position: absolute;\n\
    left: 0;\n\
    right: 0;\n\
    bottom: 0;\n\
    padding: 28px 12px 10px;\n\
    color: #f7f7fb;\n\
    font-size: 13px;\n\
    line-height: 1.35;\n\
    font-weight: 500;\n\
    text-shadow: 0 1px 2px rgba(0, 0, 0, 0.65);\n\
    background: linear-gradient(\n\
      to top,\n\
      rgba(5, 5, 10, 0.88),\n\
      rgba(5, 5, 10, 0.45) 45%,\n\
      transparent\n\
    );\n\
  }}\n\
  .overlay {{\n\
    position: absolute;\n\
    transform: translate(-50%, -50%);\n\
    max-width: 78%;\n\
    padding: 7px 10px;\n\
    font-size: 12px;\n\
    line-height: 1.3;\n\
    color: #101014;\n\
    background: rgba(255, 255, 255, 0.94);\n\
    border-radius: 10px;\n\
    border: 1px solid rgba(0, 0, 0, 0.14);\n\
    box-shadow: 0 4px 14px rgba(0, 0, 0, 0.28);\n\
    overflow-wrap: anywhere;\n\
  }}\n\
  .overlay .speaker {{\n\
    display: block;\n\
    margin-bottom: 2px;\n\
    font-size: 10px;\n\
    font-weight: 700;\n\
    letter-spacing: 0.08em;\n\
    text-transform: uppercase;\n\
    opacity: 0.68;\n\
  }}\n\
  .overlay.thought {{\n\
    font-style: italic;\n\
    background: rgba(240, 244, 255, 0.9);\n\
    border-style: dashed;\n\
    border-radius: 16px;\n\
  }}\n\
  .overlay.narration {{\n\
    color: #f4f1e6;\n\
    background: rgba(12, 12, 16, 0.82);\n\
    border-left: 3px solid rgba(230, 196, 122, 0.85);\n\
    border-radius: 4px;\n\
  }}\n\
  .overlay.text {{\n\
    color: #ffffff;\n\
    background: transparent;\n\
    border: none;\n\
    box-shadow: none;\n\
    font-size: 15px;\n\
    font-weight: 700;\n\
    text-shadow: 0 2px 8px rgba(0, 0, 0, 0.75);\n\
    text-align: center;\n\
  }}\n\
  .page-number {{\n\
    position: absolute;\n\
    right: 12px;\n\
    bottom: 6px;\n\
    color: rgba(255, 255, 255, 0.38);\n\
    font-size: 10px;\n\
    letter-spacing: 0.12em;\n\
  }}\n\
</style>\n\
</head>\n\
<body>\n\
<div class=\"storyboard\">\n\
{}\n\
</div>\n\
</body>\n\
</html>",
        escape_html(title),
        px(page_width),
        px(page_height),
        page_markup
    )
}

// ---------------------------------------------------------------------------
// canvas-exporter.ts port (input mapping + storyboard assembly)
// ---------------------------------------------------------------------------

fn encode_uri_component(value: &str) -> String {
    // JS encodeURIComponent: leaves A-Z a-z 0-9 - _ . ! ~ * ' ( ) as-is and
    // percent-encodes every other UTF-8 byte with uppercase hex.
    const UNRESERVED: &[u8] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_.!~*'()";
    let mut out = String::new();
    for byte in value.as_bytes() {
        if UNRESERVED.contains(byte) {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Lexical analogue of Node's path.resolve on Windows: absolute anchor,
/// "." dropped, ".." popped, no symlink or case changes.
fn resolve_abs(raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    let anchored = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("\\"))
            .join(raw)
    };
    let mut parts: Vec<Component<'_>> = Vec::new();
    for component in anchored.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                let has_normal = parts
                    .iter()
                    .any(|part| matches!(part, Component::Normal(_)));
                if has_normal {
                    parts.pop();
                }
                // A path above a rooted prefix keeps the root (Windows behavior).
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return PathBuf::from("\\");
    }
    parts.iter().collect()
}

fn normalized_for_compare(path: &Path) -> String {
    path.display()
        .to_string()
        .replace('/', "\\")
        .to_ascii_lowercase()
        .trim_end_matches('\\')
        .to_string()
}

fn is_inside_any_root(candidate: &Path, allowed_roots: &[PathBuf]) -> bool {
    let target = normalized_for_compare(candidate);
    allowed_roots.iter().any(|root| {
        let resolved_root = normalized_for_compare(root);
        if resolved_root.is_empty() {
            return false;
        }
        target == resolved_root || target.starts_with(&format!("{resolved_root}\\"))
    })
}

pub(crate) fn media_src_for_image(
    file_path: Option<&str>,
    allowed_roots: &[PathBuf],
) -> Option<String> {
    let raw = file_path.filter(|path| !path.is_empty())?;
    let resolved = resolve_abs(raw);
    if !resolved.exists() {
        return None;
    }
    if !is_inside_any_root(&resolved, allowed_roots) {
        return None;
    }
    Some(format!(
        "http://kirea-media.localhost/?p={}",
        encode_uri_component(&resolved.display().to_string())
    ))
}

pub(crate) struct CanvasExportInput {
    pub canvas: Value,
    pub story_title: String,
    pub scenes: Vec<Value>,
    pub image_files: HashMap<String, String>,
    pub allowed_roots: Vec<PathBuf>,
}

pub(crate) fn build_storyboard_pages(input: &CanvasExportInput) -> Vec<HtmlPage> {
    let items: Vec<Value> = input
        .canvas
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let layout_pages = build_canvas_pages(&input.canvas, &items, &input.scenes);

    layout_pages
        .into_iter()
        .map(|page| HtmlPage {
            width: page.width,
            height: page.height,
            panels: page
                .panels
                .into_iter()
                .map(|panel| {
                    let image_path = panel
                        .item
                        .get("imageId")
                        .and_then(Value::as_str)
                        .filter(|image_id| !image_id.is_empty())
                        .and_then(|image_id| input.image_files.get(image_id))
                        .map(String::as_str);
                    let alt = panel
                        .scene
                        .as_ref()
                        .and_then(|scene| scene.get("title"))
                        .and_then(Value::as_str)
                        .filter(|title| !title.is_empty())
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("Story panel {}", panel.page_position + 1));
                    let overlays = panel
                        .item
                        .get("overlays")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    HtmlPanel {
                        slot: panel.slot,
                        image_src: media_src_for_image(image_path, &input.allowed_roots),
                        fit: panel
                            .item
                            .get("fit")
                            .and_then(Value::as_str)
                            .unwrap_or("cover")
                            .to_string(),
                        caption: panel.caption,
                        overlays,
                        alt,
                    }
                })
                .collect(),
        })
        .collect()
}

fn page_html_for(input: &CanvasExportInput, pages: &[HtmlPage], title: String) -> String {
    build_storyboard_html(
        input
            .canvas
            .get("background")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        input
            .canvas
            .get("pageWidth")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        input
            .canvas
            .get("pageHeight")
            .and_then(Value::as_f64)
            .unwrap_or(0.0),
        pages,
        &title,
    )
}

fn single_page_copy(page: &HtmlPage) -> HtmlPage {
    HtmlPage {
        width: page.width,
        height: page.height,
        panels: page
            .panels
            .iter()
            .map(|panel| HtmlPanel {
                slot: panel.slot,
                image_src: panel.image_src.clone(),
                fit: panel.fit.clone(),
                caption: panel.caption.clone(),
                overlays: panel.overlays.clone(),
                alt: panel.alt.clone(),
            })
            .collect(),
    }
}

// ---------------------------------------------------------------------------
// DB assembly + export ledger
// ---------------------------------------------------------------------------

pub(crate) struct PreparedExport {
    pub input: CanvasExportInput,
    pub canvas_id: String,
    pub story_id: String,
    pub template: String,
    pub page_size: String,
    pub caption_mode: String,
}

fn canvas_text(canvas: &Value, key: &str, fallback: &str) -> String {
    canvas
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(fallback)
        .to_string()
}

fn load_prepared_export(app: &AppHandle, canvas_id: &str) -> Result<PreparedExport, String> {
    let connection = open_vault_db()?;
    let canvas = story_store::get_canvas_by_id(&connection, canvas_id)?
        .ok_or_else(|| format!("Unknown canvas id: {canvas_id}"))?;
    let story_id = canvas
        .get("storyId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let story = story_store::get_story_by_id(&connection, &story_id)?
        .ok_or_else(|| format!("Unknown story id: {story_id}"))?;

    let scenes = story
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let items = canvas
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    // Mirror buildCanvasExportInput: every referenced imageId resolves through
    // the image registry (listImages map + getImageById fallback).
    let mut image_files: HashMap<String, String> = HashMap::new();
    for item in &items {
        let Some(image_id) = item
            .get("imageId")
            .and_then(Value::as_str)
            .filter(|id| !id.is_empty())
        else {
            continue;
        };
        if image_files.contains_key(image_id) {
            continue;
        }
        if let Some(image) = get_image_by_id_from_db(&connection, image_id)? {
            if let Some(file_path) = image.get("filePath").and_then(Value::as_str) {
                image_files.insert(image_id.to_string(), file_path.to_string());
            }
        }
    }

    // Mirror canvasAllowedRoots: settings outputDirectory, default output dir,
    // characters dir, input-upload cache, cache dir (filter(Boolean) keeps
    // non-empty entries).
    let (store, defaults, _credentials) = crate::settings_context(app)?;
    let settings = store.load(&defaults).map_err(|error| error.to_string())?;
    let user_data_dir = crate::resolve_legacy_user_data_dir()?;
    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let allowed_roots: Vec<PathBuf> = [
        Some(PathBuf::from(&settings.output_directory)),
        Some(pictures_dir.join("Kirea Studio")),
        Some(user_data_dir.join("characters")),
        Some(user_data_dir.join("cache").join("inputs")),
        Some(user_data_dir.join("cache")),
    ]
    .into_iter()
    .flatten()
    .filter(|root| !root.as_os_str().is_empty())
    .collect();

    let template = canvas_text(&canvas, "template", "grid_2x3");
    let page_size = canvas_text(&canvas, "pageSize", "a4_landscape");
    let caption_mode = canvas_text(&canvas, "captionMode", "scene_title");

    Ok(PreparedExport {
        input: CanvasExportInput {
            canvas,
            story_title: story
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            scenes,
            image_files,
            allowed_roots,
        },
        canvas_id: canvas_id.to_string(),
        story_id,
        template,
        page_size,
        caption_mode,
    })
}

struct StoryExportRow<'a> {
    story_id: &'a str,
    canvas_id: &'a str,
    kind: &'a str,
    file_path: &'a str,
    width: f64,
    height: f64,
    page_count: usize,
    size_bytes: u64,
    settings: Value,
}

fn record_story_export(row: StoryExportRow<'_>) -> Result<(), String> {
    let StoryExportRow {
        story_id,
        canvas_id,
        kind,
        file_path,
        width,
        height,
        page_count,
        size_bytes,
        settings,
    } = row;
    let connection = open_vault_db()?;
    let settings_json = serde_json::to_string(&settings).unwrap_or_else(|_| "{}".into());
    connection
        .execute(
            "INSERT INTO story_exports (
           id, story_id, canvas_id, kind, file_path, width, height,
           page_count, size_bytes, settings_json, created_at
         ) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            rusqlite::params![
                story_store::new_uuid(),
                story_id,
                canvas_id,
                kind,
                file_path,
                width,
                height,
                page_count as i64,
                i64::try_from(size_bytes).unwrap_or(i64::MAX),
                settings_json,
                chrono_now()
            ],
        )
        .map_err(|error| format!("Could not record story export: {error}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------------

pub(crate) fn resolve_story_export_dir(pictures_dir: &Path, story_title: &str) -> PathBuf {
    pictures_dir
        .join("Kirea Studio")
        .join("Stories")
        .join(story_store::story_slug(story_title))
}

#[tauri::command]
pub(crate) async fn export_canvas_png(
    app: AppHandle,
    canvas_id: String,
) -> Result<Option<Value>, String> {
    story_store::validate_scoped_id(&canvas_id, "Invalid canvas id:", "canvasId")?;
    let prepare_app = app.clone();
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        load_prepared_export(&prepare_app, &canvas_id)
    })
    .await
    .map_err(|error| format!("Canvas export failed: {error}"))??;

    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let default_dir = resolve_story_export_dir(&pictures_dir, &prepared.input.story_title);

    let picked = {
        use tauri_plugin_dialog::DialogExt;
        let dialog_app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .set_title("Export Storyboard as PNG")
                .set_directory(default_dir)
                .blocking_pick_folder()
        })
        .await
        .map_err(|error| format!("Export dialog failed: {error}"))?
    };
    let Some(output_dir) = picked.and_then(|file_path| file_path.into_path().ok()) else {
        return Ok(None);
    };

    let pages = build_storyboard_pages(&prepared.input);
    if pages.is_empty() {
        return Err("This canvas has no panels to export.".to_string());
    }
    let width = pages[0].width;
    let height = pages[0].height;
    let stem = story_store::story_slug(&prepared.input.story_title);

    fs::create_dir_all(&output_dir)
        .map_err(|error| format!("Could not create the export folder: {error}"))?;

    let htmls: Vec<String> = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let single = vec![single_page_copy(page)];
            let title = format!("{} — page {}", prepared.input.story_title, index + 1);
            page_html_for(&prepared.input, &single, title)
        })
        .collect();

    let pngs = capture_pages_png(&app, width, height, &htmls).await?;

    let mut files: Vec<String> = Vec::new();
    for (index, bytes) in pngs.iter().enumerate() {
        let file_name = if pages.len() == 1 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{:02}.png", index + 1)
        };
        let file_path = output_dir.join(file_name);
        fs::write(&file_path, bytes)
            .map_err(|error| format!("Could not write {}: {error}", file_path.display()))?;
        files.push(file_path.display().to_string());
    }

    for (index, file) in files.iter().enumerate() {
        let size = fs::metadata(file)
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        record_story_export(StoryExportRow {
            story_id: &prepared.story_id,
            canvas_id: &prepared.canvas_id,
            kind: "png",
            file_path: file,
            width,
            height,
            page_count: pages.len(),
            size_bytes: size,
            settings: json!({
                "pageIndex": index,
                "template": prepared.template,
                "pageSize": prepared.page_size,
                "captionMode": prepared.caption_mode,
            }),
        })?;
    }

    // Electron fire-and-forgets shell.openPath(outputDir); mirror by ignoring errors.
    let _ = app
        .opener()
        .open_path(output_dir.display().to_string(), None::<&str>);

    Ok(Some(json!({
        "kind": "png",
        "files": files,
        "outputDir": output_dir.display().to_string(),
        "width": width,
        "height": height,
        "pageCount": pages.len(),
    })))
}

#[tauri::command]
pub(crate) async fn export_canvas_pdf(
    app: AppHandle,
    canvas_id: String,
) -> Result<Option<Value>, String> {
    story_store::validate_scoped_id(&canvas_id, "Invalid canvas id:", "canvasId")?;
    let prepare_app = app.clone();
    let prepared = tauri::async_runtime::spawn_blocking(move || {
        load_prepared_export(&prepare_app, &canvas_id)
    })
    .await
    .map_err(|error| format!("Canvas export failed: {error}"))??;

    let pictures_dir = app
        .path()
        .picture_dir()
        .map_err(|error| format!("Could not resolve the Pictures directory: {error}"))?;
    let default_dir = resolve_story_export_dir(&pictures_dir, &prepared.input.story_title);
    let default_name = format!(
        "{}.pdf",
        story_store::story_slug(&prepared.input.story_title)
    );

    let picked = {
        use tauri_plugin_dialog::DialogExt;
        let dialog_app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            dialog_app
                .dialog()
                .file()
                .set_title("Export Storyboard as PDF")
                .set_directory(default_dir)
                .set_file_name(default_name)
                .add_filter("PDF Document", &["pdf"])
                .blocking_save_file()
        })
        .await
        .map_err(|error| format!("Export dialog failed: {error}"))?
    };
    let Some(destination) = picked.and_then(|file_path| file_path.into_path().ok()) else {
        return Ok(None);
    };

    let pages = build_storyboard_pages(&prepared.input);
    if pages.is_empty() {
        return Err("This canvas has no panels to export.".to_string());
    }
    let width = pages[0].width;
    let height = pages[0].height;
    let html = page_html_for(&prepared.input, &pages, prepared.input.story_title.clone());

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("Could not create the export folder: {error}"))?;
    }
    print_pages_pdf(&app, width, height, &html, &destination).await?;

    let size = fs::metadata(&destination)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    record_story_export(StoryExportRow {
        story_id: &prepared.story_id,
        canvas_id: &prepared.canvas_id,
        kind: "pdf",
        file_path: &destination.display().to_string(),
        width,
        height,
        page_count: pages.len(),
        size_bytes: size,
        settings: json!({
            "template": prepared.template,
            "pageSize": prepared.page_size,
            "captionMode": prepared.caption_mode,
        }),
    })?;

    Ok(Some(json!({
        "kind": "pdf",
        "files": [destination.display().to_string()],
        "outputDir": destination
            .parent()
            .map(|parent| parent.display().to_string())
            .unwrap_or_default(),
        "width": width,
        "height": height,
        "pageCount": pages.len(),
    })))
}

// ---------------------------------------------------------------------------
// Capture layer
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
pub(crate) async fn capture_pages_png(
    _app: &AppHandle,
    _width: f64,
    _height: f64,
    _htmls: &[String],
) -> Result<Vec<Vec<u8>>, String> {
    Err("Canvas export currently requires the Windows WebView2 runtime.".to_string())
}

#[cfg(not(windows))]
pub(crate) async fn print_pages_pdf(
    _app: &AppHandle,
    _width: f64,
    _height: f64,
    _html: &str,
    _destination: &Path,
) -> Result<(), String> {
    Err("Canvas export currently requires the Windows WebView2 runtime.".to_string())
}

#[cfg(windows)]
mod capture {
    use std::fs;
    use std::path::Path;
    use std::sync::mpsc::{channel, Sender};
    use std::time::{Duration, Instant};
    use tauri::{AppHandle, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Environment6, ICoreWebView2_7,
        COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    };
    use webview2_com::{
        CapturePreviewCompletedHandler, ExecuteScriptCompletedHandler, PrintToPdfCompletedHandler,
    };
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::Com::IStream;
    use windows::Win32::System::Com::StructuredStorage::{
        CreateStreamOnHGlobal, GetHGlobalFromStream,
    };
    use windows::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};

    const STEP_TIMEOUT: Duration = Duration::from_secs(30);

    fn open_export_window(
        app: &AppHandle,
        width: f64,
        height: f64,
    ) -> Result<WebviewWindow, String> {
        // Offscreen but "visible": WebView2 skips compositor output for
        // invisible windows, and CapturePreview would only ever return empty.
        let label = format!("kirea-canvas-export-{}", crate::story_store::new_uuid());
        let blank_url = tauri::Url::parse("about:blank")
            .map_err(|error| format!("Could not build blank export URL: {error}"))?;
        WebviewWindowBuilder::new(app, label, WebviewUrl::External(blank_url))
            .title("Kirea canvas export")
            .decorations(false)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .closable(false)
            .skip_taskbar(true)
            .visible(true)
            .focused(false)
            .inner_size(width.max(1.0), height.max(1.0))
            .position(-32000.0, -32000.0)
            .on_navigation(|url| url.as_str() == "about:blank")
            .build()
            .map_err(|error| format!("Could not create the hidden export window: {error}"))
    }

    /// Invokes `make_call` with the live webview on the UI thread; the COM
    /// completion fires from the main message loop and sends exactly one value
    /// on the returned receiver. Never blocks inside with_webview (that would
    /// starve the pump the callbacks need).
    fn dispatch<T: Send + 'static>(
        window: &WebviewWindow,
        make_call: impl FnOnce(&ICoreWebView2, Sender<Result<T, String>>) + Send + 'static,
    ) -> Result<T, String> {
        let (tx, rx) = channel::<Result<T, String>>();
        window
            .with_webview(move |platform| {
                let controller = platform.controller();
                let webview = match unsafe { controller.CoreWebView2() } {
                    Ok(webview) => webview,
                    Err(error) => {
                        let _ = tx.send(Err(format!("CoreWebView2 unavailable: {error}")));
                        return;
                    }
                };
                make_call(&webview, tx);
            })
            .map_err(|error| format!("Could not reach the WebView2 API: {error}"))?;
        rx.recv_timeout(STEP_TIMEOUT)
            .map_err(|_| "The hidden export window did not respond in time.".to_string())?
    }

    fn js_string_literal(value: &str) -> String {
        // JSON.stringify is valid JS except for the line/paragraph separators.
        let json = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
        json.replace('\u{2028}', "\\u2028")
            .replace('\u{2029}', "\\u2029")
    }

    fn paint_watch_script() -> &'static str {
        r#"<script>
(function () {
  window.__kireaPaintDone = false;
  function finish() {
    setTimeout(function () { window.__kireaPaintDone = true; }, 60);
  }
  var fontsReady = document.fonts && document.fonts.ready
    ? document.fonts.ready.catch(function () {})
    : Promise.resolve();
  Promise.all(Array.prototype.slice.call(document.images).map(function (img) {
    if (img.complete) return Promise.resolve();
    return new Promise(function (resolve) {
      img.addEventListener("load", resolve, { once: true });
      img.addEventListener("error", resolve, { once: true });
    });
  })).then(function () { fontsReady.then(finish, finish); }, finish);
})();
</script>"#
    }

    fn injection_script(html: &str) -> String {
        format!(
            "document.open();document.write({});document.close();",
            js_string_literal(&format!("{html}\n{}", paint_watch_script()))
        )
    }

    fn execute_script(window: &WebviewWindow, script: String) -> Result<String, String> {
        dispatch::<String>(window, move |webview, tx| {
            let callback_tx = tx.clone();
            let handler =
                ExecuteScriptCompletedHandler::create(Box::new(move |status, result_as_json| {
                    let outcome = match status {
                        Ok(()) => Ok(result_as_json),
                        Err(error) => Err(format!("ExecuteScript failed: {error}")),
                    };
                    let _ = callback_tx.send(outcome);
                    Ok(())
                }));
            let script = HSTRING::from(script);
            if let Err(error) = unsafe { webview.ExecuteScript(PCWSTR(script.as_ptr()), &handler) }
            {
                let _ = tx.send(Err(format!("ExecuteScript call failed: {error}")));
            }
        })
    }

    /// Mirrors withRenderWindow readiness: poll until the webview answers
    /// script probes (Electron waits did-finish-load on a file URL instead).
    fn wait_webview_ready(window: &WebviewWindow) -> Result<(), String> {
        let started = Instant::now();
        loop {
            match execute_script(window, "\"ready\"".to_string()) {
                Ok(result) if result.trim_matches('"') == "ready" => return Ok(()),
                Err(_) | Ok(_) => {
                    if started.elapsed() > Duration::from_secs(15) {
                        return Err("The hidden export window never finished initializing.".into());
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
            }
        }
    }

    fn wait_painted(window: &WebviewWindow) -> Result<(), String> {
        let started = Instant::now();
        loop {
            let result = execute_script(
                window,
                "window.__kireaPaintDone ? \"1\" : \"0\"".to_string(),
            )?;
            if result.trim_matches('"') == "1" {
                // The watch script already includes the 60 ms settle Electron uses.
                return Ok(());
            }
            if started.elapsed() > STEP_TIMEOUT {
                return Err("Canvas page paint timed out.".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn read_stream(stream: &IStream) -> Result<Vec<u8>, String> {
        unsafe {
            let hglobal = GetHGlobalFromStream(stream)
                .map_err(|error| format!("GetHGlobalFromStream failed: {error}"))?;
            let size = GlobalSize(hglobal);
            if size == 0 {
                return Ok(Vec::new());
            }
            let pointer = GlobalLock(hglobal);
            if pointer.is_null() {
                return Err("GlobalLock returned null.".into());
            }
            let bytes = std::slice::from_raw_parts(pointer as *const u8, size).to_vec();
            let _ = GlobalUnlock(hglobal);
            Ok(bytes)
        }
    }

    fn capture_preview(window: &WebviewWindow) -> Result<Vec<u8>, String> {
        dispatch::<Vec<u8>>(window, move |webview, tx| {
            let stream = match unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) } {
                Ok(stream) => stream,
                Err(error) => {
                    let _ = tx.send(Err(format!("Could not create the capture stream: {error}")));
                    return;
                }
            };
            let callback_tx = tx.clone();
            let stream_for_cb = stream.clone();
            let handler = CapturePreviewCompletedHandler::create(Box::new(move |status| {
                let outcome = match status {
                    Ok(()) => read_stream(&stream_for_cb),
                    Err(error) => Err(format!("CapturePreview failed: {error}")),
                };
                let _ = callback_tx.send(outcome);
                Ok(())
            }));
            let call = unsafe {
                webview.CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
            };
            if let Err(error) = call {
                let _ = tx.send(Err(format!("CapturePreview call failed: {error}")));
            }
        })
    }

    fn capture_page(window: &WebviewWindow, html: &str) -> Result<Vec<u8>, String> {
        execute_script(window, injection_script(html))?;
        wait_painted(window)?;
        // Mirrors capturePaintedPage: first hidden-window captures can race
        // the compositor, so retry 8x120 ms until a non-empty frame appears.
        let mut last_error = "Canvas page capture failed.".to_string();
        for _attempt in 0..8 {
            match capture_preview(window) {
                Ok(bytes) if bytes.len() >= 8 => return Ok(bytes),
                Ok(_) => last_error = "Canvas page rendered empty.".into(),
                Err(error) => last_error = error,
            }
            std::thread::sleep(Duration::from_millis(120));
        }
        Err(last_error)
    }

    fn png_session(
        app: &AppHandle,
        width: f64,
        height: f64,
        htmls: &[String],
    ) -> Result<Vec<Vec<u8>>, String> {
        let window = open_export_window(app, width, height)?;
        let outcome = (|| -> Result<Vec<Vec<u8>>, String> {
            wait_webview_ready(&window)?;
            htmls
                .iter()
                .map(|html| capture_page(&window, html))
                .collect()
        })();
        let _ = window.destroy();
        outcome
    }

    fn pdf_session(
        app: &AppHandle,
        width: f64,
        height: f64,
        html: &str,
        destination: &Path,
    ) -> Result<(), String> {
        let window = open_export_window(app, width, height)?;
        let outcome = (|| -> Result<(), String> {
            wait_webview_ready(&window)?;
            execute_script(&window, injection_script(html))?;
            wait_painted(&window)?;

            let destination_text = destination.display().to_string();
            // px/96 inches mirrors the @page size Electron's preferCSSPageSize
            // picks up; WebView2 rejects anything under 6 inches.
            let page_width_inches = (width / 96.0).max(6.0);
            let page_height_inches = (height / 96.0).max(6.0);
            let (tx, rx) = channel::<Result<(), String>>();
            window
                .with_webview(move |platform| {
                    let controller = platform.controller();
                    let webview = match unsafe { controller.CoreWebView2() } {
                        Ok(webview) => webview,
                        Err(error) => {
                            let _ = tx.send(Err(format!("CoreWebView2 unavailable: {error}")));
                            return;
                        }
                    };
                    let printable = match webview.cast::<ICoreWebView2_7>() {
                        Ok(printable) => printable,
                        Err(error) => {
                            let _ = tx.send(Err(format!(
                                "PrintToPdf requires a newer WebView2 runtime: {error}"
                            )));
                            return;
                        }
                    };
                    let settings = match unsafe {
                        platform
                            .environment()
                            .cast::<ICoreWebView2Environment6>()
                            .and_then(|environment| environment.CreatePrintSettings())
                    } {
                        Ok(settings) => settings,
                        Err(error) => {
                            let _ = tx.send(Err(format!("CreatePrintSettings failed: {error}")));
                            return;
                        }
                    };
                    unsafe {
                        let _ = settings.SetShouldPrintBackgrounds(true);
                        let _ = settings.SetShouldPrintHeaderAndFooter(false);
                        let _ = settings.SetMarginTop(0.0);
                        let _ = settings.SetMarginBottom(0.0);
                        let _ = settings.SetMarginLeft(0.0);
                        let _ = settings.SetMarginRight(0.0);
                        if settings.SetPageWidth(page_width_inches).is_err()
                            || settings.SetPageHeight(page_height_inches).is_err()
                        {
                            let _ = settings.SetPageWidth(6.0);
                            let _ = settings.SetPageHeight(6.0);
                        }
                    }
                    let path = HSTRING::from(destination_text);
                    let callback_tx = tx.clone();
                    let handler =
                        PrintToPdfCompletedHandler::create(Box::new(move |status, ok| {
                            let outcome = match status {
                                Ok(()) if ok => Ok(()),
                                Ok(()) => Err("PrintToPdf reported failure.".into()),
                                Err(error) => Err(format!("PrintToPdf failed: {error}")),
                            };
                            let _ = callback_tx.send(outcome);
                            Ok(())
                        }));
                    if let Err(error) =
                        unsafe { printable.PrintToPdf(PCWSTR(path.as_ptr()), &settings, &handler) }
                    {
                        let _ = tx.send(Err(format!("PrintToPdf call failed: {error}")));
                    }
                })
                .map_err(|error| format!("Could not reach the WebView2 API: {error}"))?;
            rx.recv_timeout(STEP_TIMEOUT).map_err(|_| {
                "The hidden export window did not finish printing in time.".to_string()
            })??;
            if fs::metadata(destination)
                .map(|metadata| metadata.len())
                .unwrap_or(0)
                < 5
            {
                return Err("PDF export produced an empty file.".into());
            }
            Ok(())
        })();
        let _ = window.destroy();
        outcome
    }

    pub(super) async fn capture_pages(
        app: &AppHandle,
        width: f64,
        height: f64,
        htmls: &[String],
    ) -> Result<Vec<Vec<u8>>, String> {
        let app = app.clone();
        let htmls = htmls.to_vec();
        tauri::async_runtime::spawn_blocking(move || png_session(&app, width, height, &htmls))
            .await
            .map_err(|error| format!("Capture task failed: {error}"))?
    }

    pub(super) async fn print_pages(
        app: &AppHandle,
        width: f64,
        height: f64,
        html: &str,
        destination: &Path,
    ) -> Result<(), String> {
        let app = app.clone();
        let html = html.to_string();
        let destination = destination.to_path_buf();
        tauri::async_runtime::spawn_blocking(move || {
            pdf_session(&app, width, height, &html, &destination)
        })
        .await
        .map_err(|error| format!("Print task failed: {error}"))?
    }
}

#[cfg(windows)]
pub(crate) async fn capture_pages_png(
    app: &AppHandle,
    width: f64,
    height: f64,
    htmls: &[String],
) -> Result<Vec<Vec<u8>>, String> {
    capture::capture_pages(app, width, height, htmls).await
}

#[cfg(windows)]
pub(crate) async fn print_pages_pdf(
    app: &AppHandle,
    width: f64,
    height: f64,
    html: &str,
    destination: &Path,
) -> Result<(), String> {
    capture::print_pages(app, width, height, html, destination).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html_and_sanitizes_colors() {
        assert_eq!(
            escape_html("<script>\"a&b\"</script>"),
            "&lt;script&gt;&quot;a&amp;b&quot;&lt;/script&gt;"
        );
        assert_eq!(sanitize_color("#fff"), "#fff");
        assert_eq!(sanitize_color("#12aBcD"), "#12aBcD");
        assert_eq!(sanitize_color("url(javascript:alert(1))"), "#0B0B0F");
    }

    #[test]
    fn resolve_canvas_caption_handles_missing_scene_without_panicking() {
        let item = json!({});
        assert_eq!(resolve_canvas_caption("synopsis", &item, None), "");
        let override_item = json!({ "captionOverride": "  Keep this  " });
        assert_eq!(
            resolve_canvas_caption("synopsis", &override_item, None),
            "Keep this"
        );
    }

    #[test]
    fn computes_grid_slots_within_page_bounds() {
        let slots = compute_canvas_slots(1000.0, 600.0, 20.0, 10.0, (2, 1));
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[0], [20.0, 20.0, 475.0, 560.0]);
        assert_eq!(slots[1], [505.0, 20.0, 475.0, 560.0]);
    }
}
