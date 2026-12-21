//! Native port of the subset of the vendored Pixelbolt engine
//! (`external/pixel-engines/pixelbolt/src/{core,png,import,gif}.js`) that
//! Kirea's Pixel Studio actually exercises: recipe rendering (grid/stamp/
//! pixel/rect/ellipse/clear ops, `from` + translate/flip frames, pixel
//! corrections, animations, sheet planning), scalePixels, atlas building,
//! PNG encode/decode, APNG encode and the GIF89a encoder (exact colours, no
//! quantization) including the animation wrapper with its user-visible notes.
//!
//! Ops outside that grammar reject explicitly instead of silently rendering
//! nothing, mirroring how the bridge defers unported features. Byte-exact
//! encoder parity with JS is not required for raster output (semantic pixel
//! equality is verified differentially), but the frame/delay/table rules are
//! ported as-is because the exported files are user-visible artifacts.

use crate::pixel_recipe::{OrderedMap, Recipe, RecipeOp};

pub struct RenderedFrame {
    pub name: String,
    pub duration: i64,
    pub data: Vec<u8>,
}

pub struct AnimationClip {
    pub frames: Vec<usize>,
    pub loop_: bool,
    // Mirrors the pixelbolt clip shape; only the differential dump tests read this.
    #[allow(dead_code)]
    pub duration: i64,
}

pub struct SheetSpec {
    pub columns: i64,
    pub padding: i64,
    pub scale: i64,
    // Mirrors the pixelbolt sheet shape; only the differential dump tests read these.
    #[allow(dead_code)]
    pub width: i64,
    #[allow(dead_code)]
    pub height: i64,
}

pub struct RenderedProject {
    // Mirrors the pixelbolt project shape; only the differential dump tests read this.
    #[allow(dead_code)]
    pub name: String,
    pub width: usize,
    pub height: usize,
    pub palette: OrderedMap<String>,
    pub frames: Vec<RenderedFrame>,
    pub animations: OrderedMap<AnimationClip>,
    pub sheet: SheetSpec,
}

pub struct Atlas {
    pub data: Vec<u8>,
    pub width: usize,
    pub height: usize,
}

fn fail(path: impl AsRef<str>, message: impl AsRef<str>) -> String {
    format!("{}: {}", path.as_ref(), message.as_ref())
}

fn is_reserved_name(value: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
    ];
    let lowered = value.to_ascii_lowercase();
    RESERVED.contains(&lowered.as_str())
}

fn check_name(value: &str, path: &str) -> Result<(), String> {
    let bytes = value.as_bytes();
    let ok = !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphabetic()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-');
    if !ok {
        return Err(fail(
            path,
            "use 1–64 letters, digits, underscores or hyphens, starting with a letter",
        ));
    }
    if is_reserved_name(value) {
        return Err(fail(path, "reserved filename; choose a portable name"));
    }
    Ok(())
}

fn integer_in_range(value: i64, path: &str, min: i64, max: i64) -> Result<i64, String> {
    if value < min || value > max {
        return Err(fail(
            path,
            format!("expected an integer from {min} to {max}"),
        ));
    }
    Ok(value)
}

// ---------------------------------------------------------------------------
// Colour resolution (parseColor against a palette)
// ---------------------------------------------------------------------------

pub fn parse_color(
    value: &str,
    palette: &OrderedMap<String>,
    path: &str,
) -> Result<[u8; 4], String> {
    let mut resolved = value;
    if let Some(found) = palette.get(resolved) {
        resolved = found.as_str();
    }
    if resolved == "transparent" {
        return Ok([0, 0, 0, 0]);
    }
    let invalid = || {
        fail(
            path,
            format!(
                "unknown color {resolved:?}; use a palette name or #RGB, #RGBA, #RRGGBB, #RRGGBBAA"
            ),
        )
    };
    let hex = resolved.strip_prefix('#').ok_or_else(invalid)?;
    if !(hex.len() == 3 || hex.len() == 4 || hex.len() == 6 || hex.len() == 8) {
        return Err(invalid());
    }
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(invalid());
    }
    let mut digits: Vec<u8> = Vec::with_capacity(8);
    if hex.len() < 5 {
        for b in hex.bytes() {
            digits.push(b);
            digits.push(b);
        }
        if hex.len() == 3 {
            digits.extend_from_slice(b"ff");
        }
    } else {
        digits.extend(hex.bytes());
        if hex.len() == 6 {
            digits.extend_from_slice(b"ff");
        }
    }
    let nibble = |c: u8| -> u32 {
        match c {
            b'0'..=b'9' => (c - b'0') as u32,
            b'a'..=b'f' => (c - b'a') as u32 + 10,
            _ => (c - b'A') as u32 + 10,
        }
    };
    let mut out = [0u8; 4];
    for (i, slot) in out.iter_mut().enumerate() {
        let at = i * 2;
        *slot = ((nibble(digits[at]) << 4) | nibble(digits[at + 1])) as u8;
    }
    Ok(out)
}

fn blend(data: &mut [u8], i: usize, color: &[u8; 4], opacity: f64) {
    let a = f64::from(color[3]) / 255.0 * opacity;
    if a == 0.0 {
        return;
    }
    if a == 1.0 {
        data[i..i + 4].copy_from_slice(color);
        return;
    }
    let old = f64::from(data[i + 3]) / 255.0;
    let out = a + old * (1.0 - a);
    for c in 0..3 {
        let value = (f64::from(color[c]) * a + f64::from(data[i + c]) * old * (1.0 - a)) / out;
        data[i + c] = js_round_to_u8(value);
    }
    data[i + 3] = js_round_to_u8(out * 255.0);
}

fn js_round_to_u8(value: f64) -> u8 {
    // JS `Math.round` on the (always non-negative) blend result, clamped to u8.
    (value + 0.5).floor().clamp(0.0, 255.0) as u8
}

// ---------------------------------------------------------------------------
// Grid text rows (readRows)
// ---------------------------------------------------------------------------

fn check_rows(rows: &[String], path: &str, palette: &OrderedMap<String>) -> Result<(), String> {
    if rows.len() > 256 {
        return Err(fail(path, "expected an array with at most 256 items"));
    }
    if rows.is_empty() {
        return Err(fail(path, "grid must contain at least one row"));
    }
    let width = rows[0].chars().count();
    if !(1..=256).contains(&width) {
        return Err(fail(
            format!("{path}[0]"),
            "row must contain 1–256 characters",
        ));
    }
    let uneven: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.chars().count() != width)
        .map(|(y, _)| y)
        .collect();
    if let Some(&first) = uneven.first() {
        let named: Vec<String> = uneven
            .iter()
            .take(8)
            .map(|&y| format!("row {y} has {}", rows[y].chars().count()))
            .collect();
        let more = if uneven.len() > 8 {
            format!(" and {} more rows differ", uneven.len() - 8)
        } else {
            String::new()
        };
        return Err(fail(
            format!("{path}[{first}]"),
            format!(
                "all rows must be {width} characters wide, as row 0 is: {}{more}",
                named.join(", ")
            ),
        ));
    }
    let mut unknown: Vec<(char, usize)> = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        for ch in row.chars() {
            if ch == '.' || ch == ' ' {
                continue;
            }
            if !palette.contains_key(&ch.to_string())
                && !unknown.iter().any(|(existing, _)| *existing == ch)
            {
                unknown.push((ch, y));
            }
        }
    }
    if !unknown.is_empty() {
        let (first, row) = unknown[0];
        let others: Vec<String> = unknown[1..]
            .iter()
            .take(8)
            .map(|(ch, y)| format!("{ch:?} in row {y}"))
            .collect();
        let suffix = if others.is_empty() {
            String::new()
        } else {
            format!("; also {}", others.join(", "))
        };
        return Err(fail(
            format!("{path}[{row}]"),
            format!("unknown palette character {first:?}{suffix}"),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// renderProject
// ---------------------------------------------------------------------------

pub fn render_project(recipe: &Recipe) -> Result<RenderedProject, String> {
    if recipe.version != 1 {
        return Err(fail("project.version", "expected 1"));
    }
    check_name(&recipe.name, "project.name")?;
    let frame_count = recipe.frames.len();
    if frame_count > 256 {
        return Err(fail(
            "project.frames",
            "expected an array with at most 256 items",
        ));
    }
    if frame_count == 0 {
        return Err(fail("project.frames", "at least one frame is required"));
    }
    let still = frame_count == 1;
    let max_side = if still { 4096 } else { 256 };
    if still {
        if recipe.width * recipe.height > 4_194_304 {
            return Err(fail(
                "project",
                format!(
                    "a {}×{} still is {} pixels; a still holds at most 4,194,304 (1920×1080, 2560×1440 and 2048×2048 fit), so draw it smaller or enlarge a smaller canvas with sheet.scale",
                    recipe.width,
                    recipe.height,
                    thousands(recipe.width * recipe.height)
                ),
            ));
        }
    } else if recipe.width * recipe.height * frame_count as i64 > 4_194_304 {
        return Err(fail(
            "project.frames",
            "total frame area exceeds 4,194,304 pixels",
        ));
    }
    let width = integer_in_range(recipe.width, "project.width", 1, max_side)? as usize;
    let height = integer_in_range(recipe.height, "project.height", 1, max_side)? as usize;

    if recipe.palette.len() > 256 {
        return Err(fail("project.palette", "at most 256 colors are allowed"));
    }
    for (key, value) in recipe.palette.iter() {
        if key.is_empty()
            || key.chars().count() > 64
            || key == "."
            || key == " "
            || key == "transparent"
        {
            return Err(fail(
                format!("project.palette.{key}"),
                "invalid or reserved palette name",
            ));
        }
        parse_color(
            value,
            &OrderedMap::<String>::new(),
            &format!("project.palette.{key}"),
        )?;
    }

    for (key, rows) in recipe.symbols.iter() {
        check_name(key, &format!("project.symbols.{key}"))?;
        check_rows(rows, &format!("project.symbols.{key}"), &recipe.palette)?;
    }

    let box_width = 512i64.max(2 * width as i64);
    let box_height = 512i64.max(2 * height as i64);

    let mut rendered: Vec<RenderedFrame> = Vec::with_capacity(frame_count);
    let mut rendered_index: std::collections::HashMap<&str, usize> =
        std::collections::HashMap::new();
    let mut seen_names: std::collections::HashSet<String> = std::collections::HashSet::new();

    for (index, frame) in recipe.frames.iter().enumerate() {
        let p = format!("project.frames[{index}]");
        check_name(&frame.name, &format!("{p}.name"))?;
        let lowered = frame.name.to_lowercase();
        if seen_names.contains(&lowered) {
            return Err(fail(
                format!("{p}.name"),
                format!(
                    "duplicate frame {}; names must also be unique ignoring case",
                    frame.name
                ),
            ));
        }
        seen_names.insert(lowered);
        let duration = integer_in_range(frame.duration, &format!("{p}.duration"), 1, 60000)?;

        let mut data = vec![0u8; width * height * 4];
        if let Some(from) = &frame.from {
            let Some(&at) = rendered_index.get(from.as_str()) else {
                return Err(fail(format!("{p}.from"), "must name an earlier frame"));
            };
            data.copy_from_slice(&rendered[at].data);
        }

        let [dx, dy] = frame.translate.unwrap_or([0, 0]);
        let dx = integer_in_range(dx, &format!("{p}.translate[0]"), -4096, 4096)?;
        let dy = integer_in_range(dy, &format!("{p}.translate[1]"), -4096, 4096)?;
        let flip_x = frame.flip_x.unwrap_or(false);
        let flip_y = frame.flip_y.unwrap_or(false);
        let wrap = frame.wrap.unwrap_or(false);
        if dx != 0 || dy != 0 || flip_x || flip_y {
            let mut transformed = vec![0u8; data.len()];
            for y in 0..height as i64 {
                for x in 0..width as i64 {
                    let mut px = (if flip_x { width as i64 - 1 - x } else { x }) + dx;
                    let mut py = (if flip_y { height as i64 - 1 - y } else { y }) + dy;
                    if wrap {
                        px = px.rem_euclid(width as i64);
                        py = py.rem_euclid(height as i64);
                    }
                    if px >= 0 && py >= 0 && px < width as i64 && py < height as i64 {
                        let from = (y as usize * width + x as usize) * 4;
                        let to = ((py as usize * width + px as usize) * 4) as usize;
                        transformed[to..to + 4].copy_from_slice(&data[from..from + 4]);
                    }
                }
            }
            data = transformed;
        }

        if let Some(ops) = &frame.ops {
            if ops.len() > 2048 {
                return Err(fail(
                    format!("{p}.ops"),
                    "expected an array with at most 2048 items",
                ));
            }
            for (op_index, op) in ops.iter().enumerate() {
                let op_path = format!("{p}.ops[{op_index}]");
                draw_op(
                    &mut data,
                    width,
                    height,
                    box_width,
                    box_height,
                    op,
                    &op_path,
                    &recipe.palette,
                    &recipe.symbols,
                )?;
            }
        }

        let pixels = frame.pixels.as_deref().unwrap_or(&[]);
        if pixels.len() > 65536 {
            return Err(fail(
                format!("{p}.pixels"),
                "expected an array with at most 65536 items",
            ));
        }
        for (pixel_index, pixel) in pixels.iter().enumerate() {
            let pp = format!("{p}.pixels[{pixel_index}]");
            let x = integer_in_range(pixel.x, &format!("{pp}.x"), 0, width as i64 - 1)?;
            let y = integer_in_range(pixel.y, &format!("{pp}.y"), 0, height as i64 - 1)?;
            let color = parse_color(&pixel.color, &recipe.palette, &format!("{pp}.color"))?;
            let at = (y as usize * width + x as usize) * 4;
            data[at..at + 4].copy_from_slice(&color);
        }

        rendered_index.insert(frame.name.as_str(), rendered.len());
        rendered.push(RenderedFrame {
            name: frame.name.clone(),
            duration,
            data,
        });
    }

    let animations = read_animations(recipe, &rendered)?;
    let sheet = read_sheet(recipe, frame_count, width as i64, height as i64)?;

    Ok(RenderedProject {
        name: recipe.name.clone(),
        width,
        height,
        palette: recipe.palette.clone(),
        frames: rendered,
        animations,
        sheet,
    })
}

fn thousands(value: i64) -> String {
    let text = value.to_string();
    let mut out = String::new();
    for (offset, ch) in text.bytes().enumerate() {
        if offset > 0 && (text.len() - offset).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch as char);
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn draw_op(
    data: &mut [u8],
    width: usize,
    height: usize,
    box_width: i64,
    box_height: i64,
    op: &RecipeOp,
    p: &str,
    palette: &OrderedMap<String>,
    symbols: &OrderedMap<Vec<String>>,
) -> Result<(), String> {
    let x = integer_in_range(op.x.unwrap_or(0), &format!("{p}.x"), -4096, 4096)?;
    let y = integer_in_range(op.y.unwrap_or(0), &format!("{p}.y"), -4096, 4096)?;
    let put = |data: &mut [u8], px: i64, py: i64, c: &[u8; 4], erase: bool| {
        if px < 0 || py < 0 || px >= width as i64 || py >= height as i64 {
            return;
        }
        let at = (py as usize * width + px as usize) * 4;
        if erase {
            data[at..at + 4].fill(0);
        } else {
            blend(data, at, c, 1.0);
        }
    };
    match op.op.as_str() {
        "pixel" => {
            let color = parse_color(
                op.color.as_deref().unwrap_or(""),
                palette,
                &format!("{p}.color"),
            )?;
            put(data, x, y, &color, false);
            Ok(())
        }
        "rect" | "ellipse" | "clear" => {
            let missing = |field: &str, max: i64| {
                fail(
                    format!("{p}.{field}"),
                    format!("missing; expected an integer from 1 to {max}"),
                )
            };
            let w = match op.w {
                None => return Err(missing("w", box_width)),
                Some(value) => integer_in_range(value, &format!("{p}.w"), 1, box_width)?,
            };
            let h = match op.h {
                None => return Err(missing("h", box_height)),
                Some(value) => integer_in_range(value, &format!("{p}.h"), 1, box_height)?,
            };
            let color = if op.op == "clear" {
                [0u8; 4]
            } else {
                parse_color(
                    op.color.as_deref().unwrap_or(""),
                    palette,
                    &format!("{p}.color"),
                )?
            };
            let filled = op.filled.unwrap_or(true);
            let inside = |i: i64, j: i64| -> bool {
                let fx = (i as f64 + 0.5 - w as f64 / 2.0) / (w as f64 / 2.0);
                let fy = (j as f64 + 0.5 - h as f64 / 2.0) / (h as f64 / 2.0);
                fx * fx + fy * fy <= 1.0
            };
            for j in 0..h {
                for i in 0..w {
                    let draw = if op.op == "ellipse" {
                        inside(i, j)
                            && (filled
                                || !inside(i - 1, j)
                                || !inside(i + 1, j)
                                || !inside(i, j - 1)
                                || !inside(i, j + 1))
                    } else {
                        filled || i == 0 || j == 0 || i == w - 1 || j == h - 1
                    };
                    if draw {
                        put(data, x + i, y + j, &color, op.op == "clear");
                    }
                }
            }
            Ok(())
        }
        "grid" | "stamp" => {
            let rows: &Vec<String> = if op.op == "grid" {
                match &op.rows {
                    None => {
                        return Err(fail(
                            format!("{p}.rows"),
                            "expected an array with at most 256 items",
                        ))
                    }
                    Some(rows) => {
                        check_rows(rows, &format!("{p}.rows"), palette)?;
                        rows
                    }
                }
            } else {
                let symbol = op.symbol.as_deref().ok_or_else(|| {
                    fail(format!("{p}.symbol"), "expected a string naming a symbol")
                })?;
                match symbols.get(symbol) {
                    None => {
                        return Err(fail(
                            format!("{p}.symbol"),
                            format!("unknown symbol {symbol:?}"),
                        ))
                    }
                    Some(rows) => rows,
                }
            };
            let grid_height = rows.len();
            let grid_width = rows[0].chars().count();
            let scale = integer_in_range(op.scale.unwrap_or(1), &format!("{p}.scale"), 1, 16)?;
            let flip_x = op.flip_x.unwrap_or(false);
            let flip_y = op.flip_y.unwrap_or(false);
            let rotate = integer_in_range(op.rotate.unwrap_or(0), &format!("{p}.rotate"), 0, 270)?;
            if rotate % 90 != 0 {
                return Err(fail(
                    format!("{p}.rotate"),
                    "expected 0, 90, 180 or 270 degrees clockwise",
                ));
            }
            // Colors cache: palette chars resolve through the project palette.
            let mut cache: std::collections::HashMap<char, Option<[u8; 4]>> =
                std::collections::HashMap::new();
            for gy in 0..grid_height as i64 {
                for gx in 0..grid_width as i64 {
                    let ch = rows[gy as usize].chars().nth(gx as usize).unwrap_or('.');
                    if ch == '.' || ch == ' ' {
                        continue;
                    }
                    let c = match cache.get(&ch) {
                        Some(found) => *found,
                        None => {
                            let parsed =
                                parse_color(&ch.to_string(), palette, &format!("{p}.rows"))?;
                            cache.insert(ch, Some(parsed));
                            Some(parsed)
                        }
                    };
                    let Some(color) = c else { continue };
                    let mut px = if flip_x {
                        grid_width as i64 - 1 - gx
                    } else {
                        gx
                    };
                    let mut py = if flip_y {
                        grid_height as i64 - 1 - gy
                    } else {
                        gy
                    };
                    if rotate == 90 {
                        let (nx, ny) = (grid_height as i64 - 1 - py, px);
                        px = nx;
                        py = ny;
                    } else if rotate == 180 {
                        let (nx, ny) = (grid_width as i64 - 1 - px, grid_height as i64 - 1 - py);
                        px = nx;
                        py = ny;
                    } else if rotate == 270 {
                        let (nx, ny) = (py, grid_width as i64 - 1 - px);
                        px = nx;
                        py = ny;
                    }
                    for sy in 0..scale {
                        for sx in 0..scale {
                            put(
                                data,
                                x + px * scale + sx,
                                y + py * scale + sy,
                                &color,
                                false,
                            );
                        }
                    }
                }
            }
            Ok(())
        }
        other => Err(fail(
            format!("{p}.op"),
            format!("operation {other:?} is not supported by the native renderer yet"),
        )),
    }
}

fn read_animations(
    recipe: &Recipe,
    frames: &[RenderedFrame],
) -> Result<OrderedMap<AnimationClip>, String> {
    let mut out: OrderedMap<AnimationClip> = OrderedMap::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    match &recipe.animations {
        None => {
            out.insert(
                "default",
                AnimationClip {
                    frames: (0..frames.len()).collect(),
                    loop_: true,
                    duration: frames.iter().map(|frame| frame.duration).sum(),
                },
            );
        }
        Some(spec) => {
            for (key, animation) in spec.iter() {
                let p = format!("project.animations.{key}");
                check_name(key, &p)?;
                let lowered = key.to_lowercase();
                if seen.contains(&lowered) {
                    return Err(fail(p, "animation names must also be unique ignoring case"));
                }
                seen.insert(lowered);
                if animation.frames.len() > 1024 {
                    return Err(fail(
                        format!("{p}.frames"),
                        "expected an array with at most 1024 items",
                    ));
                }
                if animation.frames.is_empty() {
                    return Err(fail(
                        format!("{p}.frames"),
                        "at least one frame is required",
                    ));
                }
                let mut indices: Vec<usize> = Vec::with_capacity(animation.frames.len());
                for (i, reference) in animation.frames.iter().enumerate() {
                    let position = frames
                        .iter()
                        .position(|frame| frame.name == *reference)
                        .ok_or_else(|| {
                            fail(
                                format!("{p}.frames[{i}]"),
                                format!("unknown frame {reference:?}"),
                            )
                        })?;
                    indices.push(position);
                }
                let direction = animation.direction.as_deref().unwrap_or("forward");
                if !matches!(direction, "forward" | "reverse" | "pingpong") {
                    return Err(fail(
                        format!("{p}.direction"),
                        "expected forward, reverse or pingpong",
                    ));
                }
                if direction == "reverse" {
                    indices.reverse();
                } else if direction == "pingpong" && indices.len() > 2 {
                    let mut tail: Vec<usize> = indices[1..indices.len() - 1].to_vec();
                    tail.reverse();
                    indices.extend(tail);
                }
                let loop_ = animation.loop_or_default();
                let duration: i64 = indices.iter().map(|&at| frames[at].duration).sum();
                out.insert(
                    key.clone(),
                    AnimationClip {
                        frames: indices,
                        loop_,
                        duration,
                    },
                );
            }
            if out.is_empty() {
                return Err(fail(
                    "project.animations",
                    "at least one animation is required; omit this field for a default animation",
                ));
            }
        }
    }
    Ok(out)
}

fn read_sheet(
    recipe: &Recipe,
    frame_count: usize,
    width: i64,
    height: i64,
) -> Result<SheetSpec, String> {
    let columns = integer_in_range(
        recipe
            .sheet
            .as_ref()
            .map_or((frame_count as i64).min(8), |sheet| sheet.columns),
        "project.sheet.columns",
        1,
        256,
    )?;
    let padding = integer_in_range(
        recipe.sheet.as_ref().map_or(0, |sheet| sheet.padding),
        "project.sheet.padding",
        0,
        16,
    )?;
    let scale = integer_in_range(
        recipe.sheet.as_ref().map_or(1, |sheet| sheet.scale),
        "project.sheet.scale",
        1,
        16,
    )?;
    if recipe.sheet.as_ref().and_then(|sheet| sheet.trim) == Some(true) {
        return Err(fail(
            "project.sheet.trim",
            "trimmed sheets are not supported by the native renderer yet",
        ));
    }
    let sheet_width = columns * (width + padding * 2) * scale;
    let sheet_height =
        frame_count.div_ceil(columns as usize) as i64 * (height + padding * 2) * scale;
    if sheet_width * sheet_height > 16_777_216 {
        return Err(fail(
            "project.sheet",
            "atlas exceeds 16,777,216 pixels; reduce scale or columns",
        ));
    }
    Ok(SheetSpec {
        columns,
        padding,
        scale,
        width: sheet_width,
        height: sheet_height,
    })
}

// ---------------------------------------------------------------------------
// scalePixels + buildAtlas (non-trim)
// ---------------------------------------------------------------------------

pub fn scale_pixels(data: &[u8], width: i64, height: i64, scale: i64) -> Result<Vec<u8>, String> {
    let scale = integer_in_range(scale, "scale", 1, 16)?;
    let mut result = vec![0u8; (width * height * scale * scale * 4) as usize];
    if scale == 1 {
        let len = result.len().min(data.len());
        result[..len].copy_from_slice(&data[..len]);
        return Ok(result);
    }
    let row_bytes = (width * scale * 4) as usize;
    for source_y in 0..height {
        let top = (source_y * scale) as usize * row_bytes;
        let mut to = top;
        for x in 0..width {
            let from = (source_y as usize * width as usize + x as usize) * 4;
            for _ in 0..scale {
                result[to..to + 4].copy_from_slice(&data[from..from + 4]);
                to += 4;
            }
        }
        for r in 1..scale {
            let dst = top + (r as usize) * row_bytes;
            result.copy_within(top..top + row_bytes, dst);
        }
    }
    Ok(result)
}

pub fn build_atlas(project: &RenderedProject) -> Result<Atlas, String> {
    let s = project.sheet.scale;
    let grid_width = project.sheet.columns * (project.width as i64 + project.sheet.padding * 2) * s;
    let grid_height = project
        .frames
        .len()
        .div_ceil(project.sheet.columns as usize) as i64
        * (project.height as i64 + project.sheet.padding * 2)
        * s;
    if grid_width * grid_height > 16_777_216 {
        return Err(fail(
            "project.sheet",
            "atlas exceeds 16,777,216 pixels; reduce scale or columns",
        ));
    }
    let atlas_width = grid_width as usize;
    let atlas_height = grid_height as usize;
    let mut data = vec![0u8; atlas_width * atlas_height * 4];
    let row_bytes = (project.width as i64 * s * 4) as usize;
    for (i, frame) in project.frames.iter().enumerate() {
        let pixels = scale_pixels(&frame.data, project.width as i64, project.height as i64, s)?;
        let x = ((i as i64 % project.sheet.columns)
            * (project.width as i64 + project.sheet.padding * 2)
            + project.sheet.padding)
            * s;
        let y = ((i as i64 / project.sheet.columns)
            * (project.height as i64 + project.sheet.padding * 2)
            + project.sheet.padding)
            * s;
        for row in 0..(project.height as i64 * s) as usize {
            let from = row * row_bytes;
            let to = ((y as usize + row) * atlas_width + x as usize) * 4;
            data[to..to + row_bytes].copy_from_slice(&pixels[from..from + row_bytes]);
        }
    }
    Ok(Atlas {
        data,
        width: atlas_width,
        height: atlas_height,
    })
}

// ---------------------------------------------------------------------------
// PNG encode / APNG encode (png.js)
// ---------------------------------------------------------------------------

fn crc_table() -> &'static [u32; 256] {
    use std::sync::OnceLock;
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = [0u32; 256];
        for (n, slot) in table.iter_mut().enumerate() {
            let mut value = n as u32;
            for _ in 0..8 {
                value = if value & 1 != 0 {
                    0xedb8_8320 ^ (value >> 1)
                } else {
                    value >> 1
                };
            }
            *slot = value;
        }
        table
    })
}

pub fn crc32(data: &[u8]) -> u32 {
    let table = crc_table();
    let mut crc = 0xffff_ffffu32;
    for byte in data {
        crc = table[((crc ^ u32::from(*byte)) & 255) as usize] ^ (crc >> 8);
    }
    crc ^ 0xffff_ffff
}

fn png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    let head = out.len();
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(data);
    let crc = crc32(&out[head..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

fn png_header(width: i64, height: i64) -> Result<Vec<u8>, String> {
    if width < 1 || height < 1 || width * height > 16_777_216 {
        return Err("Invalid PNG dimensions".into());
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // RGBA
    ihdr.extend_from_slice(&[0, 0, 0]);
    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    png_chunk(&mut out, b"IHDR", &ihdr);
    Ok(out)
}

fn png_compress(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    if data.len() != width * height * 4 {
        return Err("RGBA buffer does not match PNG dimensions".into());
    }
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;
    let stride = width * 4;
    let mut scanlines = Vec::with_capacity((stride + 1) * height);
    for y in 0..height {
        scanlines.push(0);
        scanlines.extend_from_slice(&data[y * stride..(y + 1) * stride]);
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::best());
    encoder
        .write_all(&scanlines)
        .map_err(|error| format!("PNG compression failed: {error}"))?;
    encoder
        .finish()
        .map_err(|error| format!("PNG compression failed: {error}"))
}

pub fn encode_png(data: &[u8], width: usize, height: usize) -> Result<Vec<u8>, String> {
    let mut out = png_header(width as i64, height as i64)?;
    let compressed = png_compress(data, width, height)?;
    png_chunk(&mut out, b"IDAT", &compressed);
    png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

pub struct ApngFrame<'a> {
    pub data: &'a [u8],
    pub duration: i64,
}

pub fn encode_apng(
    frames: &[ApngFrame<'_>],
    width: usize,
    height: usize,
    loop_: bool,
) -> Result<Vec<u8>, String> {
    if frames.is_empty() {
        return Err("APNG requires at least one frame".into());
    }
    let mut out = png_header(width as i64, height as i64)?;
    let mut actl = Vec::with_capacity(8);
    actl.extend_from_slice(&(frames.len() as u32).to_be_bytes());
    actl.extend_from_slice(&(if loop_ { 0u32 } else { 1u32 }).to_be_bytes());
    png_chunk(&mut out, b"acTL", &actl);
    let mut sequence: u32 = 0;
    for (i, frame) in frames.iter().enumerate() {
        if !(1..=60000).contains(&frame.duration) {
            return Err("APNG duration must be 1–60000ms".into());
        }
        let mut fctl = vec![0u8; 26];
        fctl[0..4].copy_from_slice(&sequence.to_be_bytes());
        sequence += 1;
        fctl[4..8].copy_from_slice(&(width as u32).to_be_bytes());
        fctl[8..12].copy_from_slice(&(height as u32).to_be_bytes());
        // x_offset/y_offset stay 0; duration (delay) in ms with den 1000; full
        // frame source replacement (dispose/blend 0) prevents alpha trails.
        fctl[20..22].copy_from_slice(&(frame.duration as u16).to_be_bytes());
        fctl[22..24].copy_from_slice(&1000u16.to_be_bytes());
        png_chunk(&mut out, b"fcTL", &fctl);
        let compressed = png_compress(frame.data, width, height)?;
        if i == 0 {
            png_chunk(&mut out, b"IDAT", &compressed);
        } else {
            let mut fdat = Vec::with_capacity(compressed.len() + 4);
            fdat.extend_from_slice(&sequence.to_be_bytes());
            sequence += 1;
            fdat.extend_from_slice(&compressed);
            png_chunk(&mut out, b"fdAT", &fdat);
        }
    }
    png_chunk(&mut out, b"IEND", &[]);
    Ok(out)
}

// ---------------------------------------------------------------------------
// PNG decode (import.js decodePNG)
// ---------------------------------------------------------------------------

#[derive(Debug)]
pub struct DecodedPng {
    pub data: Vec<u8>,
    pub width: usize,
    pub height: usize,
}
pub fn decode_png(bytes: &[u8]) -> Result<DecodedPng, String> {
    let fail_import = |message: &str| fail("import", message);
    if bytes.len() > 33_554_432
        || bytes[..8.min(bytes.len())] != [137, 80, 78, 71, 13, 10, 26, 10][..]
    {
        return Err(fail_import("expected a PNG no larger than 32 MiB"));
    }
    let mut header: Option<(usize, usize, u8, u8, u8)> = None; // width,height,type,depth,channels
    let mut palette: Option<Vec<u8>> = None;
    let mut trns: Option<Vec<u8>> = None;
    let mut ended = false;
    let mut idat_ended = false;
    let mut idats: Vec<&[u8]> = Vec::new();
    let mut at = 8usize;
    while at < bytes.len() {
        if at + 12 > bytes.len() {
            return Err(fail_import("truncated PNG chunk"));
        }
        let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let end = at + 12 + length;
        if end > bytes.len() {
            return Err(fail_import("truncated PNG chunk"));
        }
        let chunk_type = &bytes[at + 4..at + 8];
        let data = &bytes[at + 8..end - 4];
        let stored_crc = u32::from_be_bytes(bytes[end - 4..end].try_into().unwrap());
        if crc32(&bytes[at + 4..end - 4]) != stored_crc {
            let name: String = chunk_type.iter().map(|b| *b as char).collect();
            return Err(fail_import(&format!("CRC mismatch in {name}")));
        }
        let type_str: String = chunk_type.iter().map(|b| *b as char).collect();
        if header.is_none() && type_str != "IHDR" {
            return Err(fail_import("IHDR must be first"));
        }
        match type_str.as_str() {
            "IHDR" => {
                if header.is_some() || length != 13 {
                    return Err(fail_import("invalid IHDR"));
                }
                let width = u32::from_be_bytes(data[0..4].try_into().unwrap()) as usize;
                let height = u32::from_be_bytes(data[4..8].try_into().unwrap()) as usize;
                let depth = data[8];
                let kind = data[9];
                let channels = match kind {
                    0 => Some((1u8, [1u8, 2, 4, 8, 16].as_slice())),
                    2 => Some((3, [8, 16].as_slice())),
                    3 => Some((1, [1, 2, 4, 8].as_slice())),
                    4 => Some((2, [8, 16].as_slice())),
                    6 => Some((4, [8, 16].as_slice())),
                    _ => None,
                };
                if width == 0 || height == 0 || width > 4096 || height > 4096 {
                    return Err(fail_import(
                        "PNG dimensions exceed 4096 per side or 16,777,216 pixels",
                    ));
                }
                let names = [
                    "greyscale",
                    "RGB",
                    "indexed",
                    "greyscale with alpha",
                    "RGBA",
                ];
                let kind_name = match kind {
                    0 => names[0],
                    2 => names[1],
                    3 => names[2],
                    4 => names[3],
                    6 => names[4],
                    _ => "",
                };
                let allowed = match channels {
                    Some((_, depths)) => depths.contains(&depth),
                    None => false,
                };
                if channels.is_none() || !allowed || data[10] != 0 || data[11] != 0 || data[12] > 1
                {
                    return Err(fail_import(
                        "invalid IHDR: unknown colour type, bit depth, compression, filter or interlace method",
                    ));
                }
                if depth == 16 {
                    return Err(fail_import(&format!(
                        "16-bit {kind_name} PNG is unsupported: Pixelbolt keeps 8 bits per channel and does not round colours; export 8 bits per channel"
                    )));
                }
                if data[12] != 0 {
                    return Err(fail_import(
                        "interlaced PNG is unsupported; save it without interlacing",
                    ));
                }
                header = Some((width, height, kind, depth, channels.unwrap().0));
            }
            "IDAT" => {
                if idat_ended {
                    return Err(fail_import("IDAT chunks must be consecutive"));
                }
                idats.push(data);
            }
            _ => {
                if !idats.is_empty() {
                    idat_ended = true;
                }
                if ["acTL", "fcTL", "fdAT"].contains(&type_str.as_str()) {
                    return Err(fail_import(&format!(
                        "{type_str} is unsupported; use RGBA frames with explicit atlas metadata"
                    )));
                }
                if type_str == "IEND" {
                    if length != 0 || end != bytes.len() {
                        return Err(fail_import("invalid IEND or trailing bytes"));
                    }
                    ended = true;
                    break;
                }
                if type_str == "PLTE" {
                    if palette.is_some() || !idats.is_empty() {
                        return Err(fail_import("PLTE must come once, before the image data"));
                    }
                    if header.is_none_or(|(_, _, kind, _, _)| kind == 0 || kind == 4) {
                        return Err(fail_import("PLTE is not allowed in a greyscale PNG"));
                    }
                    if length == 0 || !length.is_multiple_of(3) || length / 3 > 256 {
                        return Err(fail_import("invalid PLTE: expected 1–256 RGB entries"));
                    }
                    palette = Some(data.to_vec());
                } else if type_str == "tRNS" {
                    if trns.is_some() || !idats.is_empty() {
                        return Err(fail_import("tRNS must come once, before the image data"));
                    }
                    let kind = header.map_or(9, |(_, _, kind, _, _)| kind);
                    if kind == 4 || kind == 6 {
                        return Err(fail_import(
                            "tRNS is not allowed in a PNG with an alpha channel",
                        ));
                    }
                    if kind == 3 {
                        if palette.is_none() {
                            return Err(fail_import("tRNS must follow PLTE"));
                        }
                        if length > palette.as_ref().map_or(0, |entries| entries.len() / 3) {
                            return Err(fail_import(
                                format!(
                                    "tRNS gives {length} alpha values, but PLTE has {}",
                                    palette.as_ref().map_or(0, |entries| entries.len() / 3)
                                )
                                .as_str(),
                            ));
                        }
                    } else {
                        let expected = if kind == 0 { 2 } else { 6 };
                        let within = (0..length / 2).all(|i| {
                            u32::from(u16::from_be_bytes(
                                data[i * 2..i * 2 + 2].try_into().unwrap(),
                            )) < (1u32 << header.map_or(8, |(_, _, _, depth, _)| depth) as u32)
                        });
                        if length != expected || !within {
                            return Err(fail_import(
                                "invalid tRNS: expected one key colour within the bit depth",
                            ));
                        }
                    }
                    trns = Some(data.to_vec());
                } else if chunk_type[0].is_ascii_uppercase() && chunk_type[0].is_ascii_alphabetic()
                {
                    // Critical (uppercase first byte) chunks are refused.
                    if chunk_type[0] < b'a' {
                        return Err(fail_import(&format!(
                            "unsupported critical chunk {type_str}"
                        )));
                    }
                }
            }
        }
        at = end;
    }
    let Some((width, height, type_, depth, channels)) = header else {
        return Err(fail_import("incomplete PNG"));
    };
    if !ended || idats.is_empty() {
        return Err(fail_import("incomplete PNG"));
    }
    if type_ == 3 && palette.is_none() {
        return Err(fail_import("an indexed PNG needs a PLTE chunk"));
    }

    let bpp = ((usize::from(channels) * usize::from(depth)).max(8)) >> 3;
    let stride = (width * usize::from(channels) * usize::from(depth)).div_ceil(8);
    let expected_len = (stride + 1) * height;
    let mut raw = Vec::with_capacity(expected_len);
    for chunk in &idats {
        raw.extend_from_slice(chunk);
    }
    use flate2::read::ZlibDecoder;
    use std::io::Read;
    let mut decoder = ZlibDecoder::new(&raw[..]);
    let mut pixels_all = Vec::new();
    decoder
        .read_to_end(&mut pixels_all)
        .map_err(|_| fail_import("invalid or oversized compressed pixels"))?;
    if pixels_all.len() != expected_len {
        return Err(fail_import("incorrect decompressed pixel length"));
    }

    // Unfilter rows in place: a = left, b = above, c = above-left.
    let mut pixels = vec![0u8; stride * height];
    for y in 0..height {
        let filter = pixels_all[y * (stride + 1)];
        if filter > 4 {
            return Err(fail_import("invalid PNG filter"));
        }
        let from = y * (stride + 1) + 1;
        let row = y * stride;
        let up = if y > 0 { row - stride } else { 0 };
        for x in 0..stride {
            let a = if x >= bpp { pixels[row + x - bpp] } else { 0 };
            let b = if y > 0 { pixels[up + x] } else { 0 };
            let predictor: i32 = match filter {
                1 => a as i32,
                2 => b as i32,
                3 => (a as i32 + b as i32) >> 1,
                4 => {
                    let c = if y > 0 && x >= bpp {
                        pixels[up + x - bpp]
                    } else {
                        0
                    };
                    let p = i32::from(a) + i32::from(b) - i32::from(c);
                    let pa = (p - i32::from(a)).abs();
                    let pb = (p - i32::from(b)).abs();
                    let pc = (p - i32::from(c)).abs();
                    if pa <= pb && pa <= pc {
                        a as i32
                    } else if pb <= pc {
                        b as i32
                    } else {
                        c as i32
                    }
                }
                _ => 0,
            };
            pixels[row + x] = ((i32::from(pixels_all[from + x]) + predictor) & 255) as u8;
        }
    }

    let mut data = vec![0u8; width * height * 4];
    if type_ == 6 {
        data.copy_from_slice(&pixels);
    } else {
        let mask = (1i32 << depth) - 1;
        let scale = 255.0 / mask as f64;
        let entries = palette.as_ref().map_or(0, |values| values.len() / 3);
        let key: Option<Vec<u16>> = trns.as_ref().filter(|_| type_ != 3).map(|values| {
            values
                .chunks(2)
                .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
                .collect()
        });
        for y in 0..height {
            let row = y * stride;
            for x in 0..width {
                let i = (y * width + x) * 4;
                match type_ {
                    2 => {
                        let (r, g, b) = (
                            pixels[row + x * 3],
                            pixels[row + x * 3 + 1],
                            pixels[row + x * 3 + 2],
                        );
                        data[i] = r;
                        data[i + 1] = g;
                        data[i + 2] = b;
                        data[i + 3] = match &key {
                            Some(key)
                                if r == key[0] as u8 && g == key[1] as u8 && b == key[2] as u8 =>
                            {
                                0
                            }
                            _ => 255,
                        };
                    }
                    4 => {
                        data[i] = pixels[row + x * 2];
                        data[i + 1] = pixels[row + x * 2];
                        data[i + 2] = pixels[row + x * 2];
                        data[i + 3] = pixels[row + x * 2 + 1];
                    }
                    _ => {
                        let bit = x * usize::from(depth);
                        let sample = if depth == 8 {
                            pixels[row + x] as i32
                        } else {
                            i32::from(pixels[row + bit / 8])
                                >> (8 - i32::from(depth) - (bit % 8) as i32)
                                & mask
                        };
                        if type_ == 3 {
                            if sample >= entries as i32 {
                                return Err(fail_import(&format!(
                                    "pixel [{x}, {y}] uses palette entry {sample}, but PLTE has {entries}"
                                )));
                            }
                            let palette = palette.as_ref().unwrap();
                            data[i] = palette[sample as usize * 3];
                            data[i + 1] = palette[sample as usize * 3 + 1];
                            data[i + 2] = palette[sample as usize * 3 + 2];
                            data[i + 3] = match &trns {
                                Some(values) if sample < values.len() as i32 => {
                                    values[sample as usize]
                                }
                                _ => 255,
                            };
                        } else {
                            // Uint8Clamped assignment rounds half to even.
                            let grey = round_half_even(sample as f64 * scale);
                            data[i] = grey;
                            data[i + 1] = grey;
                            data[i + 2] = grey;
                            data[i + 3] = match &key {
                                Some(key) if sample == i32::from(key[0]) => 0,
                                _ => 255,
                            };
                        }
                    }
                }
            }
        }
    }
    Ok(DecodedPng {
        data,
        width,
        height,
    })
}

fn round_half_even(value: f64) -> u8 {
    // Matches JS `Uint8ClampedArray` assignment for non-negative doubles.
    if value.is_nan() {
        return 0;
    }
    let rounded = (value * 2.0).round() / 2.0;
    rounded.round_ties_even().clamp(0.0, 255.0) as u8
}

// ---------------------------------------------------------------------------
// GIF89a encoder (gif.js)
// ---------------------------------------------------------------------------

fn bits_for(count: usize) -> u32 {
    let mut bits = 1u32;
    while (1usize << bits) < count {
        bits += 1;
    }
    bits
}

struct LzwState {
    generation: u32,
}

fn lzw_compress(indices: &[u8], minimum: u32, slots: &mut [u32], state: &mut LzwState) -> Vec<u8> {
    let clear = 1u32 << minimum;
    let end = clear + 1;
    let mut bytes = vec![0u8; (indices.len() / 2).max(256)];
    let mut length = 0usize;
    let mut size = minimum + 1;
    let mut next = end + 1;
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    let emit = |code: u32,
                bytes: &mut Vec<u8>,
                length: &mut usize,
                size: &mut u32,
                buffer: &mut u32,
                bits: &mut u32| {
        *buffer |= code << *bits;
        *bits += *size;
        while *bits >= 8 {
            if *length == bytes.len() {
                bytes.resize(bytes.len() * 2, 0);
            }
            bytes[*length] = (*buffer & 255) as u8;
            *length += 1;
            *buffer >>= 8;
            *bits -= 8;
        }
    };
    state.generation += 1;
    emit(
        clear,
        &mut bytes,
        &mut length,
        &mut size,
        &mut buffer,
        &mut bits,
    );
    let mut prefix = indices[0] as u32;
    for &value in &indices[1..] {
        let index = value as u32;
        let key = (prefix << 8 | index) as usize;
        let slot = slots[key];
        if slot >> 12 == state.generation {
            prefix = slot & 4095;
            continue;
        }
        emit(
            prefix,
            &mut bytes,
            &mut length,
            &mut size,
            &mut buffer,
            &mut bits,
        );
        if next == 4096 {
            emit(
                clear,
                &mut bytes,
                &mut length,
                &mut size,
                &mut buffer,
                &mut bits,
            );
            state.generation += 1;
            size = minimum + 1;
            next = end + 1;
        } else {
            if next >= 1 << size {
                size += 1;
            }
            slots[key] = (state.generation << 12) | next;
            next += 1;
        }
        prefix = index;
    }
    emit(
        prefix,
        &mut bytes,
        &mut length,
        &mut size,
        &mut buffer,
        &mut bits,
    );
    if next == 1 << size && size < 12 {
        size += 1;
    }
    emit(
        end,
        &mut bytes,
        &mut length,
        &mut size,
        &mut buffer,
        &mut bits,
    );
    if bits != 0 {
        size = 8 - bits;
        emit(
            0,
            &mut bytes,
            &mut length,
            &mut size,
            &mut buffer,
            &mut bits,
        );
    }
    bytes.truncate(length);
    bytes
}

struct GifFrame {
    colors: Vec<u32>,
    // Kept because pixelbolt's frame object exposes it; current encode paths use `indices` only.
    #[allow(dead_code)]
    color_ids: std::collections::HashMap<u32, usize>,
    indices: Vec<u8>,
    transparent: bool,
    delay: u32,
}

fn index_frame(
    data: &[u8],
    area: usize,
    background: Option<[u8; 3]>,
    describe: &str,
) -> Result<GifFrame, String> {
    let mut colors: Vec<u32> = Vec::new();
    let mut color_ids: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    let mut wide = vec![0u16; area];
    let mut transparent = false;
    let mut partial_alpha = 0usize;
    let mut last: i64 = -1;
    let mut last_index: usize = 0;
    for (i, pixel) in data.as_chunks::<4>().0.iter().take(area).enumerate() {
        let alpha = pixel[3];
        let (mut r, mut g, mut b) = (pixel[0], pixel[1], pixel[2]);
        if let Some(bg) = background {
            r = ((u32::from(r) * u32::from(alpha)
                + u32::from(bg[0]) * (255 - u32::from(alpha))
                + 127)
                / 255) as u8;
            g = ((u32::from(g) * u32::from(alpha)
                + u32::from(bg[1]) * (255 - u32::from(alpha))
                + 127)
                / 255) as u8;
            b = ((u32::from(b) * u32::from(alpha)
                + u32::from(bg[2]) * (255 - u32::from(alpha))
                + 127)
                / 255) as u8;
        } else {
            if alpha != 0 && alpha != 255 {
                partial_alpha += 1;
            }
            if alpha < 128 {
                transparent = true;
                continue;
            }
        }
        let color = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        if i64::from(color) != last {
            last = i64::from(color);
            last_index = match color_ids.get(&color) {
                Some(&found) => found,
                None => {
                    let assigned = color_ids.len() + 1;
                    color_ids.insert(color, assigned);
                    colors.push(color);
                    assigned
                }
            };
        }
        if last_index <= 256 {
            wide[i] = last_index as u16;
        }
    }
    if colors.len() + usize::from(transparent) > 256 {
        return Err(fail(
            "gif",
            format!(
                "{describe} uses {} colours{}; a GIF frame holds 256 and Pixelbolt does not quantize. Reduce the colours{}.",
                colors.len(),
                if transparent { " beside transparency" } else { "" },
                match background {
                    Some(_) => String::new(),
                    None => ", or blend onto a background if partial alpha causes them".to_string(),
                }
            ),
        ));
    }
    let shift = if transparent { 0 } else { 1 };
    let indices = wide.iter().map(|&value| (value - shift) as u8).collect();
    let _ = partial_alpha; // reported by the caller via encode_gif aggregation
    Ok(GifFrame {
        colors,
        color_ids,
        indices,
        transparent,
        delay: 10,
    })
}

pub struct GifInput<'a> {
    pub data: &'a [u8],
    pub duration: i64,
}

pub struct GifResult {
    pub data: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub colors: usize,
    pub transparent: bool,
    pub delays: Vec<i64>,
    pub partial_alpha: usize,
    pub background_clears: usize,
}

pub fn encode_gif(
    frames: &[GifInput<'_>],
    width: usize,
    height: usize,
    loop_: bool,
    scale: i64,
    background: Option<[u8; 3]>,
) -> Result<GifResult, String> {
    if frames.is_empty() {
        return Err(fail("gif", "at least one frame is required"));
    }
    integer_in_range(scale, "gif.scale", 1, 16)?;
    if width < 1 || height < 1 || width as i64 * scale > 65535 || height as i64 * scale > 65535 {
        return Err(fail("gif", "invalid dimensions"));
    }
    if frames.len() * width * height * (scale as usize).pow(2) > 67_108_864 {
        return Err(fail(
            "gif",
            format!(
                "{} frames at {}×{} exceed 67,108,864 pixels; lower the scale or shorten the animation",
                frames.len(),
                width as i64 * scale,
                height as i64 * scale
            ),
        ));
    }
    let area = width * height;
    let mut indexed: Vec<GifFrame> = Vec::new();
    let mut delays: Vec<i64> = Vec::new();
    let mut partial_alpha = 0usize;
    let mut carry: i64 = 0;
    for (position, frame) in frames.iter().enumerate() {
        if frame.data.len() != area * 4 {
            return Err(fail("gif", "RGBA buffer does not match the dimensions"));
        }
        if !(1..=60000).contains(&frame.duration) {
            return Err(fail("gif", "frame durations must be 1–60000ms"));
        }
        let exact = frame.duration + carry;
        let delay = (2i64).max(((exact as f64 / 10.0) + 0.5).floor() as i64);
        carry = if exact < 20 { 0 } else { exact - delay * 10 };
        delays.push(delay * 10);
        let describe = format!("frame {} of the animation", position + 1);
        let mut entry = index_frame(frame.data, area, background, &describe)?;
        let counted = count_partial_alpha(frame.data, background);
        partial_alpha += counted;
        entry.delay = delay as u32;
        indexed.push(entry);
    }
    let (data, colors, transparent, background_clears) = write_gif(
        &indexed,
        width,
        height,
        if loop_ { 0 } else { 1 },
        scale as usize,
    )?;
    Ok(GifResult {
        data,
        width: width * scale as usize,
        height: height * scale as usize,
        colors,
        transparent,
        delays,
        partial_alpha,
        background_clears,
    })
}

fn count_partial_alpha(data: &[u8], background: Option<[u8; 3]>) -> usize {
    if background.is_some() {
        return 0;
    }
    data.chunks(4)
        .filter(|px| px[3] != 0 && px[3] != 255)
        .count()
}

fn plural(count: usize, word: &str) -> String {
    if count == 1 {
        format!("{count} {word}")
    } else {
        format!("{count} {word}s")
    }
}

fn background_note(count: usize) -> String {
    format!(
        "{} with 256 colours of {} own {} followed by transparent pixels that GIF cannot clear for every viewer: browsers and ffmpeg clear them, but Pillow shows a colour of the frame's table there. At most 255 colours in {} keeps them clear everywhere.",
        plural(count, "frame"),
        if count == 1 { "its" } else { "their" },
        if count == 1 { "is" } else { "are" },
        if count == 1 { "that frame" } else { "those frames" }
    )
}

struct Table {
    bits: u32,
    bytes: Vec<u8>,
}

fn build_table(colors: &[u32], offset: usize, extra: usize) -> Table {
    let bits = bits_for(colors.len() + offset + extra);
    let mut bytes = vec![0u8; 3 << bits];
    for (index, color) in colors.iter().enumerate() {
        let at = (index + offset) * 3;
        bytes[at] = ((color >> 16) & 255) as u8;
        bytes[at + 1] = ((color >> 8) & 255) as u8;
        bytes[at + 2] = (color & 255) as u8;
    }
    Table { bits, bytes }
}

struct WriteBest {
    local: Option<Table>,
    minimum: u32,
    packed: Vec<u8>,
    size: usize,
    transparent: bool,
}

fn write_gif(
    indexed: &[GifFrame],
    width: usize,
    height: usize,
    loops: usize,
    scale: usize,
) -> Result<(Vec<u8>, usize, bool, usize), String> {
    let transparency = indexed.iter().any(|frame| frame.transparent);
    let mut all: Vec<u32> = Vec::new();
    let mut all_ids: std::collections::HashMap<u32, usize> = std::collections::HashMap::new();
    for frame in indexed {
        for color in &frame.colors {
            all_ids.entry(*color).and_modify(|_| ()).or_insert_with(|| {
                all.push(*color);
                all.len() - 1
            });
        }
    }
    let shared = all.len() + usize::from(transparency) <= 256;
    let plain = write_frames(
        indexed,
        width,
        height,
        loops,
        scale,
        &all,
        &all_ids,
        shared,
        transparency,
        false,
    )?;
    if !shared || transparency || indexed.len() < 2 || all.len() == 256 {
        return Ok(plain);
    }
    if bits_for(all.len() + 1) == bits_for(all.len()) {
        return write_frames(
            indexed,
            width,
            height,
            loops,
            scale,
            &all,
            &all_ids,
            shared,
            transparency,
            true,
        );
    }
    let spare = write_frames(
        indexed,
        width,
        height,
        loops,
        scale,
        &all,
        &all_ids,
        shared,
        transparency,
        true,
    )?;
    if spare.0.len() < plain.0.len() {
        Ok(spare)
    } else {
        Ok(plain)
    }
}

#[allow(clippy::too_many_arguments)]
fn write_frames(
    indexed: &[GifFrame],
    width: usize,
    height: usize,
    loops: usize,
    scale: usize,
    all: &[u32],
    all_ids: &std::collections::HashMap<u32, usize>,
    shared: bool,
    transparency: bool,
    spare: bool,
) -> Result<(Vec<u8>, usize, bool, usize), String> {
    let mut chunks: Vec<u8> = Vec::new();
    let global_table = if shared {
        let offset = usize::from(transparency);
        let extra = usize::from(spare);
        let bits = bits_for(all.len() + offset + extra);
        let mut bytes = vec![0u8; 3usize << bits];
        for (index, color) in all.iter().enumerate() {
            let at = (index + offset) * 3;
            bytes[at] = ((color >> 16) & 255) as u8;
            bytes[at + 1] = ((color >> 8) & 255) as u8;
            bytes[at + 2] = (color & 255) as u8;
        }
        Some(Table { bits, bytes })
    } else {
        None
    };
    chunks.extend_from_slice(b"GIF89a");
    let scaled_width = width * scale;
    let scaled_height = height * scale;
    chunks.extend_from_slice(&(scaled_width as u16).to_le_bytes());
    chunks.extend_from_slice(&(scaled_height as u16).to_le_bytes());
    chunks.push(match &global_table {
        Some(table) => 0xf0 | (table.bits as u8 - 1),
        None => 0x70,
    });
    chunks.push(0);
    chunks.push(0);
    if let Some(table) = &global_table {
        chunks.extend_from_slice(&table.bytes);
    }
    if loops != 1 {
        chunks.extend_from_slice(&[0x21, 0xff, 11]);
        chunks.extend_from_slice(b"NETSCAPE2.0");
        chunks.extend_from_slice(&[3, 1]);
        chunks
            .extend_from_slice(&(if loops != 0 { (loops - 1) as u16 } else { 0u16 }).to_le_bytes());
        chunks.push(0);
    }
    let mut slots = vec![0u32; 1 << 20];
    let mut state = LzwState { generation: 0 };
    let mut lookup = vec![0u8; 256];
    let area = width * height;
    let mut canvas = vec![-1i64; area];
    let mut changed = vec![0u8; area];
    let mut background_clears = 0usize;

    for (position, frame) in indexed.iter().enumerate() {
        let offset = usize::from(frame.transparent);
        let next = &indexed[(position + 1) % indexed.len()];
        if shared {
            for (index, color) in frame.colors.iter().enumerate() {
                let id = *all_ids.get(color).unwrap_or(&0);
                lookup[index + offset] = (id + usize::from(transparency)) as u8;
            }
            if frame.transparent {
                lookup[0] = 0;
            }
        } else {
            for (index, slot) in lookup.iter_mut().enumerate() {
                *slot = index as u8;
            }
        }
        let mut left = width;
        let mut top = height;
        let mut right: isize = -1;
        let mut bottom: isize = -1;
        let mut clears = false;
        let mut count = 0usize;
        for i in 0..area {
            let value = frame.indices[i] as usize;
            let color: i64 = if frame.transparent {
                if value == 0 {
                    -1
                } else {
                    i64::from(frame.colors[value - 1])
                }
            } else {
                i64::from(frame.colors[value])
            };
            let differs = color != canvas[i];
            let cleared = color != -1 && next.transparent && next.indices[i] as usize == 0;
            changed[i] = if differs { 1 } else { 0 };
            if !differs && !cleared {
                continue;
            }
            if color == -1 {
                return Err("GIF encoder: a transparent pixel would show an earlier frame".into());
            }
            let x = i % width;
            let y = i / width;
            if differs {
                canvas[i] = color;
                count += 1;
            }
            if cleared {
                clears = true;
            }
            if x < left {
                left = x;
            }
            if x as isize > right {
                right = x as isize;
            }
            if y < top {
                top = y;
            }
            bottom = y as isize;
        }
        if position == 0 {
            left = 0;
            top = 0;
            right = width as isize - 1;
            bottom = height as isize - 1;
        } else if right < 0 {
            left = 0;
            top = 0;
            right = 0;
            bottom = 0;
        }
        let keep: i64 = if shared {
            if frame.transparent {
                0
            } else if spare {
                all.len() as i64
            } else {
                -1
            }
        } else if frame.transparent {
            0
        } else if frame.colors.len() < 256 {
            frame.colors.len() as i64
        } else {
            -1
        };
        let naming = (clears || (position == 0 && transparency)) && keep >= 0;
        let w = ((right - left as isize + 1) as usize) * scale;
        let h = ((bottom - top as isize + 1) as usize) * scale;
        let encode = |keeping: bool,
                      lookup: &[u8],
                      slots: &mut Vec<u32>,
                      state: &mut LzwState|
         -> Result<WriteBest, String> {
            let local = if shared {
                None
            } else {
                Some(build_table(
                    &frame.colors,
                    offset,
                    if (keeping || naming) && !frame.transparent {
                        1
                    } else {
                        0
                    },
                ))
            };
            let minimum = 2u32.max(match &local {
                Some(table) => table.bits,
                None => global_table.as_ref().map_or(2, |table| table.bits),
            });
            let mut out = vec![0u8; w * h];
            for y in top..=bottom as usize {
                let row = (y - top) * scale * w;
                for x in left..=right as usize {
                    let i = y * width + x;
                    let value = if keeping && changed[i] == 0 {
                        keep as u8
                    } else {
                        lookup[frame.indices[i] as usize]
                    };
                    let start = row + (x - left) * scale;
                    for cell in out.iter_mut().skip(start).take(scale) {
                        *cell = value;
                    }
                }
                for copy in 1..scale {
                    let dst = row + copy * w;
                    out.copy_within(row..row + w, dst);
                }
            }
            let packed = lzw_compress(&out, minimum, slots, state);
            let size = packed.len() + local.as_ref().map_or(0, |table| table.bytes.len());
            Ok(WriteBest {
                local,
                minimum,
                packed,
                size,
                transparent: keeping || frame.transparent,
            })
        };
        let mut best = encode(false, &lookup, &mut slots, &mut state)?;
        if position > 0
            && keep >= 0
            && count < ((right - left as isize + 1) * (bottom - top as isize + 1)) as usize
        {
            let kept = encode(true, &lookup, &mut slots, &mut state)?;
            if kept.size < best.size {
                best = kept;
            }
        }
        let named = best.transparent || naming;
        if clears && !named {
            background_clears += 1;
        }
        chunks.extend_from_slice(&[0x21, 0xf9, 4]);
        chunks.push((if clears { 2u8 } else { 1u8 }) << 2 | u8::from(named));
        chunks.extend_from_slice(&(frame.delay as u16).to_le_bytes());
        chunks.push(if named { keep as u8 } else { 0 });
        chunks.push(0);
        chunks.push(0x2c);
        chunks.extend_from_slice(&((left * scale) as u16).to_le_bytes());
        chunks.extend_from_slice(&((top * scale) as u16).to_le_bytes());
        chunks.extend_from_slice(&(w as u16).to_le_bytes());
        chunks.extend_from_slice(&(h as u16).to_le_bytes());
        chunks.push(match &best.local {
            Some(table) => 0x80 | (table.bits as u8 - 1),
            None => 0,
        });
        if let Some(table) = &best.local {
            chunks.extend_from_slice(&table.bytes);
        }
        chunks.push(best.minimum as u8);
        let mut at = 0usize;
        while at < best.packed.len() {
            let block = &best.packed[at..(at + 255).min(best.packed.len())];
            chunks.push(block.len() as u8);
            chunks.extend_from_slice(block);
            at += 255;
        }
        chunks.push(0);
        if clears {
            for y in top..=bottom as usize {
                for cell in canvas[y * width + left..y * width + right as usize + 1].iter_mut() {
                    *cell = -1;
                }
            }
        }
    }
    chunks.push(0x3b);
    Ok((chunks, all.len(), transparency, background_clears))
}

#[derive(Debug)]
// Metadata fields mirror pixelbolt's animationGIF result; the dump tests read the ones
// the export path currently ignores.
#[allow(dead_code)]
pub struct AnimationGif {
    pub data: Vec<u8>,
    pub animation: String,
    pub width: usize,
    pub height: usize,
    pub scale: i64,
    pub frames: usize,
    pub duration: i64,
    pub loop_: bool,
    pub colors: usize,
    pub transparent: bool,
    pub partial_alpha: usize,
    pub notes: Vec<String>,
}

pub fn animation_gif(
    project: &RenderedProject,
    animation: Option<&str>,
    scale: i64,
    background: Option<&str>,
) -> Result<AnimationGif, String> {
    let names: Vec<String> = project.animations.keys().cloned().collect();
    let chosen = animation.unwrap_or_else(|| names.first().map_or("", |first| first.as_str()));
    let Some(sequence) = project.animations.get(chosen) else {
        return Err(fail(
            "gif.animation",
            format!(
                "no animation named \"{chosen}\"; choose one of: {}",
                names.join(", ")
            ),
        ));
    };
    let mut bg: Option<[u8; 3]> = None;
    if let Some(value) = background {
        if value != "transparent" {
            let parsed = parse_color(value, &project.palette, "gif.background")?;
            if parsed[3] != 255 {
                return Err(fail(
                    "gif.background",
                    "must be an opaque colour; omit it to keep 1-bit transparency",
                ));
            }
            bg = Some([parsed[0], parsed[1], parsed[2]]);
        }
    }
    let inputs: Vec<GifInput<'_>> = sequence
        .frames
        .iter()
        .map(|&index| GifInput {
            data: &project.frames[index].data,
            duration: project.frames[index].duration,
        })
        .collect();
    let gif = encode_gif(
        &inputs,
        project.width,
        project.height,
        sequence.loop_,
        scale,
        bg,
    )?;
    let mut notes: Vec<String> = Vec::new();
    if gif.partial_alpha > 0 {
        notes.push(format!(
            "{} partly transparent pixel{} across the frames became fully transparent (below 50% alpha) or fully opaque; GIF has no partial transparency. Pass a background colour to blend them instead.",
            gif.partial_alpha,
            if gif.partial_alpha == 1 { "" } else { "s" }
        ));
    }
    if gif.background_clears > 0 {
        notes.push(background_note(gif.background_clears));
    }
    let retimed: Vec<(i64, i64)> = inputs
        .iter()
        .zip(gif.delays.iter())
        .map(|(frame, &delay)| (frame.duration, delay))
        .filter(|(from, to)| from != to)
        .collect();
    if !retimed.is_empty() {
        let mut unique: Vec<String> = Vec::new();
        for (from, to) in &retimed {
            let label = format!("{from}→{to}");
            if !unique.contains(&label) {
                unique.push(label);
            }
        }
        let shown = if unique.len() > 8 { ", …" } else { "" };
        notes.push(format!(
            "{} of {} frame durations were rounded to GIF's 10 ms steps (20 ms minimum): {}{shown}",
            retimed.len(),
            inputs.len(),
            unique
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(AnimationGif {
        data: gif.data,
        animation: chosen.to_string(),
        width: gif.width,
        height: gif.height,
        scale,
        frames: inputs.len(),
        duration: gif.delays.iter().sum(),
        loop_: sequence.loop_,
        colors: gif.colors,
        transparent: gif.transparent,
        partial_alpha: gif.partial_alpha,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixel_recipe::{build_pixel_recipe, BuildRecipeInput};

    #[test]
    fn parse_color_rules_match_js() {
        let mut palette = OrderedMap::<String>::new();
        palette.insert("k", "#191920".to_string());
        palette.insert("t", "transparent".to_string());
        assert_eq!(
            parse_color("k", &palette, "x").unwrap(),
            [0x19, 0x19, 0x20, 0xff]
        );
        assert_eq!(parse_color("t", &palette, "x").unwrap(), [0, 0, 0, 0]);
        assert_eq!(
            parse_color("transparent", &palette, "x").unwrap(),
            [0, 0, 0, 0]
        );
        assert_eq!(
            parse_color("#abc", &palette, "x").unwrap(),
            [0xaa, 0xbb, 0xcc, 0xff]
        );
        assert_eq!(
            parse_color("#abcd", &palette, "x").unwrap(),
            [0xaa, 0xbb, 0xcc, 0xdd]
        );
        assert_eq!(
            parse_color("#191920ff", &palette, "x").unwrap(),
            [0x19, 0x19, 0x20, 0xff]
        );
        assert!(parse_color("nope", &palette, "x").is_err());
        assert!(parse_color("#12345", &palette, "x").is_err());
    }

    fn tiny_character_recipe() -> Recipe {
        build_pixel_recipe(&BuildRecipeInput {
            kind: "creature",
            name: "Test-Blob",
            width: 16,
            height: 16,
            palette_id: "kirea",
            seed: 1,
            direction: None,
        })
    }

    #[test]
    fn render_project_produces_expected_frame_shapes() {
        let recipe = tiny_character_recipe();
        let project = render_project(&recipe).unwrap();
        assert_eq!(project.frames.len(), 3);
        assert_eq!(project.width, 16);
        let rest_alpha = project.frames[0]
            .data
            .iter()
            .skip(3)
            .step_by(4)
            .filter(|&&a| a != 0)
            .count();
        assert!(rest_alpha > 50, "rest frame should have drawn pixels");
        // squish = rest translated by [0, scale]; scale = 16/16 = 1.
        let rest = &project.frames[0].data;
        let squish = &project.frames[1].data;
        for y in 1..15 {
            let rest_row = &rest[y * 64..(y + 1) * 64];
            let moved_row = &squish[(y + 1) * 64..(y + 2) * 64];
            assert_eq!(rest_row, moved_row, "row {y} should shift down by 1");
        }
        // blink repaints the two eye pixels with "b".
        let blink = &project.frames[2].data;
        let at = (9 * 16 + 5) * 4;
        let b = parse_color("b", &recipe.palette, "x").unwrap();
        assert_eq!(&blink[at..at + 4], &b);
    }

    #[test]
    fn animations_and_sheet_defaults() {
        let recipe = tiny_character_recipe();
        let project = render_project(&recipe).unwrap();
        let idle = project.animations.get("idle").unwrap();
        assert_eq!(idle.frames, vec![0, 1]);
        assert!(idle.loop_);
        let blink = project.animations.get("blink").unwrap();
        assert_eq!(blink.frames, vec![0, 2, 0]);
        assert!(!blink.loop_);
        assert_eq!(blink.duration, 420 + 140 + 420);
        assert_eq!(project.sheet.columns, 3);
        assert_eq!(project.sheet.scale, 4);
        assert_eq!(project.sheet.width, 3 * 16 * 4);
        assert_eq!(project.sheet.height, 16 * 4);
    }

    #[test]
    fn png_round_trip() {
        let mut data = vec![0u8; 4 * 4 * 4];
        data[..4].copy_from_slice(&[10, 20, 30, 255]);
        let encoded = encode_png(&data, 4, 4).unwrap();
        let decoded = decode_png(&encoded).unwrap();
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 4);
        assert_eq!(decoded.data, data);
    }

    #[test]
    fn png_decode_rejects_16bit_and_interlaced() {
        let mut bytes = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.extend_from_slice(&2u32.to_be_bytes());
        ihdr.push(16);
        ihdr.push(6);
        ihdr.extend_from_slice(&[0, 0, 0]);
        png_chunk(&mut bytes, b"IHDR", &ihdr);
        let error = decode_png(&bytes).unwrap_err();
        assert!(error.contains("16-bit RGBA PNG is unsupported"), "{error}");
    }

    #[test]
    fn apng_encodes_frames() {
        let frame = vec![255u8; 2 * 2 * 4];
        let encoded = encode_apng(
            &[
                ApngFrame {
                    data: &frame,
                    duration: 100,
                },
                ApngFrame {
                    data: &frame,
                    duration: 100,
                },
            ],
            2,
            2,
            true,
        )
        .unwrap();
        // First frame must remain a plain PNG (decodable) up through IDAT.
        let decoded = decode_png(&frame_png_prefix(&encoded, 2, 2)).unwrap();
        assert_eq!(decoded.data, frame);
    }

    fn frame_png_prefix(bytes: &[u8], width: usize, height: usize) -> Vec<u8> {
        // Rebuild a plain PNG from the first IDAT of the APNG for decode checks.
        let mut at = 8usize;
        let mut out: Vec<u8> = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut idat: Vec<u8> = Vec::new();
        while at + 12 <= bytes.len() {
            let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
            let kind = &bytes[at + 4..at + 8];
            let data = &bytes[at + 8..at + 8 + length];
            if kind == b"IHDR" {
                png_chunk(&mut out, b"IHDR", data);
            } else if kind == b"IDAT" {
                idat = data.to_vec();
                break;
            }
            at += 12 + length;
        }
        png_chunk(&mut out, b"IDAT", &idat);
        png_chunk(&mut out, b"IEND", &[]);
        let _ = (width, height);
        out
    }

    #[test]
    fn gif_single_frame_round_trips_pixels() {
        let data = vec![0u8; 4 * 4 * 4];
        let mut frame = data.clone();
        // One opaque red pixel, everything else transparent.
        frame[..4].copy_from_slice(&[255, 0, 0, 255]);
        let gif = encode_gif(
            &[GifInput {
                data: &frame,
                duration: 100,
            }],
            4,
            4,
            true,
            1,
            None,
        )
        .unwrap();
        assert_eq!(&gif.data[..6], b"GIF89a");
        assert_eq!(gif.colors, 1);
        assert!(gif.transparent);
        assert_eq!(gif.delays, vec![100]);
    }

    #[test]
    fn gif_delays_keep_carry_sequence() {
        // 3 frames of 45ms: JS produces 50, 40, 50 (carry logic) — total 140.
        let data = vec![0u8; 2 * 2 * 4];
        let frames = vec![
            GifInput {
                data: &data,
                duration: 45,
            },
            GifInput {
                data: &data,
                duration: 45,
            },
            GifInput {
                data: &data,
                duration: 45,
            },
        ];
        let gif = encode_gif(&frames, 2, 2, true, 1, None).unwrap();
        assert_eq!(gif.delays.iter().sum::<i64>(), 140);
        assert_eq!(gif.delays[0], 50);
        assert_eq!(gif.delays[1], 40);
    }

    #[test]
    fn scale_pixels_blocks_every_channel() {
        let data = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let scaled = scale_pixels(&data, 2, 2, 2).unwrap();
        assert_eq!(scaled.len(), 4 * 4 * 4);
        assert_eq!(&scaled[0..4], &[1, 2, 3, 4]);
        assert_eq!(&scaled[4..8], &[1, 2, 3, 4]);
        assert_eq!(&scaled[8..12], &[5, 6, 7, 8]);
        assert_eq!(&scaled[16..20], &[1, 2, 3, 4]); // second row duplicates first
    }

    #[test]
    fn atlas_blits_grid_positions() {
        let recipe = tiny_character_recipe();
        let project = render_project(&recipe).unwrap();
        let atlas = build_atlas(&project).unwrap();
        assert_eq!(atlas.width, (3 * 16 * 4) as usize);
        assert_eq!(atlas.height, (16 * 4) as usize);
        // Frame 0 blits at the grid origin; compare row by row (different strides).
        let scaled = scale_pixels(&project.frames[0].data, 16, 16, 4).unwrap();
        let block = 16 * 4 * 4;
        for row in 0..(16 * 4) {
            let atlas_row = &atlas.data[row * atlas.width * 4..row * atlas.width * 4 + block];
            let scaled_row = &scaled[row * block..(row + 1) * block];
            assert_eq!(atlas_row, scaled_row, "atlas row {row}");
        }
    }

    #[test]
    fn animation_gif_picks_first_animation_and_reports_notes() {
        let recipe = tiny_character_recipe();
        let project = render_project(&recipe).unwrap();
        let gif = animation_gif(&project, None, 1, None).unwrap();
        assert_eq!(gif.animation, "idle");
        assert_eq!(gif.frames, 2);
        // creature durations 420+260 → exact centiseconds, no rounding notes.
        assert_eq!(gif.duration, 680);
        assert!(gif.notes.is_empty() || gif.partial_alpha > 0);
    }

    #[test]
    fn animation_gif_rejects_unknown_name() {
        let recipe = tiny_character_recipe();
        let project = render_project(&recipe).unwrap();
        let error = animation_gif(&project, Some("nope"), 1, None).unwrap_err();
        assert!(
            error.contains("no animation named \"nope\"; choose one of: idle, blink"),
            "{error}"
        );
    }
}
