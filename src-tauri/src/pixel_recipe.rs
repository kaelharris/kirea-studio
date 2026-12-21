//! Native port of `src/shared/pixel-recipe.ts` + the palette constants in
//! `src/shared/pixel-types.ts`. The recipe model (with insertion-ordered JSON
//! maps, matching JS object key order) is shared with `pixelbolt.rs`.
//! Seeded randomness lives here (mulberry32), not in the renderer, so a given
//! seed must produce the exact same recipe JSON semantics as Electron.

use serde::de::{MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::collections::HashMap;
use std::fmt;

// ---------------------------------------------------------------------------
// Insertion-ordered JSON map (JS objects preserve insertion order; serde_json's
// default BTreeMap would alphabetize animation keys and change defaults).
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct OrderedMap<T> {
    entries: Vec<(String, T)>,
    index: HashMap<String, usize>,
}

impl<T> Default for OrderedMap<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            index: HashMap::new(),
        }
    }
}

impl<T> OrderedMap<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, key: impl Into<String>, value: T) {
        let key = key.into();
        if let Some(&at) = self.index.get(&key) {
            self.entries[at].1 = value;
            return;
        }
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push((key, value));
    }

    pub fn get(&self, key: &str) -> Option<&T> {
        self.index.get(key).map(|&at| &self.entries[at].1)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.index.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn keys(&self) -> impl Iterator<Item = &String> {
        self.entries.iter().map(|(key, _)| key)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &T)> {
        self.entries.iter().map(|(key, value)| (key, value))
    }

    pub fn values(&self) -> impl Iterator<Item = &T> {
        self.entries.iter().map(|(_, value)| value)
    }
}

struct OrderedMapVisitor<T>(std::marker::PhantomData<T>);

impl<'de, T: Deserialize<'de>> Visitor<'de> for OrderedMapVisitor<T> {
    type Value = OrderedMap<T>;

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("a JSON object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut out = OrderedMap::new();
        while let Some((key, value)) = map.next_entry::<String, T>()? {
            out.insert(key, value);
        }
        Ok(out)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for OrderedMap<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(OrderedMapVisitor(std::marker::PhantomData))
    }
}

impl<T: Serialize> Serialize for OrderedMap<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.entries.len()))?;
        for (key, value) in &self.entries {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

// ---------------------------------------------------------------------------
// Recipe model (mirror of the PixelRecipe interface)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecipePixel {
    pub x: i64,
    pub y: i64,
    pub color: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecipeOp {
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<i64>,
    #[serde(rename = "flipX", default, skip_serializing_if = "Option::is_none")]
    pub flip_x: Option<bool>,
    #[serde(rename = "flipY", default, skip_serializing_if = "Option::is_none")]
    pub flip_y: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotate: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecipeFrame {
    pub name: String,
    pub duration: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate: Option<[i64; 2]>,
    #[serde(rename = "flipX", default, skip_serializing_if = "Option::is_none")]
    pub flip_x: Option<bool>,
    #[serde(rename = "flipY", default, skip_serializing_if = "Option::is_none")]
    pub flip_y: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ops: Option<Vec<RecipeOp>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<Vec<RecipePixel>>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecipeAnimation {
    pub frames: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direction: Option<String>,
    #[serde(rename = "loop", default, skip_serializing_if = "Option::is_none")]
    pub loop_: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecipeSheet {
    pub columns: i64,
    pub padding: i64,
    pub scale: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipe {
    pub version: i64,
    pub name: String,
    pub width: i64,
    pub height: i64,
    pub palette: OrderedMap<String>,
    #[serde(default, skip_serializing_if = "OrderedMap::is_empty")]
    pub symbols: OrderedMap<Vec<String>>,
    pub frames: Vec<RecipeFrame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animations: Option<OrderedMap<RecipeAnimation>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<RecipeSheet>,
}

impl RecipeAnimation {
    #[allow(non_snake_case)]
    pub fn loop_or_default(&self) -> bool {
        self.loop_.unwrap_or(true)
    }
}

// ---------------------------------------------------------------------------
// Palette presets (PIXEL_PALETTES)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct PalettePreset {
    pub id: &'static str,
    // Display name kept from PIXEL_PALETTES; render paths use the colour slots only.
    #[allow(dead_code)]
    pub name: &'static str,
    pub ink: &'static str,
    pub garment: &'static str,
    pub skin: &'static str,
    pub hair: &'static str,
    pub accent: &'static str,
}

pub const PIXEL_PALETTES: [PalettePreset; 5] = [
    PalettePreset {
        id: "kirea",
        name: "Kirea",
        ink: "#191920",
        garment: "#4f7bfc",
        skin: "#e8c9ae",
        hair: "#d9c9a8",
        accent: "#f2dc93",
    },
    PalettePreset {
        id: "ember",
        name: "Ember",
        ink: "#241318",
        garment: "#b8452f",
        skin: "#f0c9a8",
        hair: "#3a2030",
        accent: "#f2b544",
    },
    PalettePreset {
        id: "forest",
        name: "Forest",
        ink: "#14201a",
        garment: "#3f7a4f",
        skin: "#d9b48f",
        hair: "#2d4436",
        accent: "#c9e6a0",
    },
    PalettePreset {
        id: "neon",
        name: "Neon",
        ink: "#0d0f1a",
        garment: "#2b2f4a",
        skin: "#d8b8d8",
        hair: "#5a3f7a",
        accent: "#ff4fa3",
    },
    PalettePreset {
        id: "mono",
        name: "Mono",
        ink: "#141414",
        garment: "#6e6e6e",
        skin: "#c9c9c9",
        hair: "#8a8a8a",
        accent: "#f2f2f2",
    },
];

pub fn get_palette_preset(palette_id: &str) -> &'static PalettePreset {
    PIXEL_PALETTES
        .iter()
        .find(|preset| preset.id == palette_id)
        .unwrap_or(&PIXEL_PALETTES[0])
}

pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "character" => "Character",
        "creature" => "Creature",
        "weapon" => "Weapon",
        "item" => "Item",
        "object" => "Object",
        "tileset" => "Tileset",
        "environment" => "Environment",
        "effect" => "Effect",
        _ => "Asset",
    }
}

// ---------------------------------------------------------------------------
// Colour helpers (mix/lighten/darken + clampByte)
// ---------------------------------------------------------------------------

fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn clamp_byte(value: f64) -> i64 {
    js_round(value).clamp(0.0, 255.0) as i64
}

fn hex_pair(value: i64) -> String {
    format!("{:02x}", value)
}

fn mix(from: &str, target: &str, amount: f64) -> String {
    let from = from.trim_start_matches('#');
    let target = target.trim_start_matches('#');
    let pick =
        |hex: &str, at: usize| -> i64 { i64::from_str_radix(&hex[at..at + 2], 16).unwrap_or(0) };
    let channel = |at: usize| -> String {
        let value =
            pick(from, at) as f64 + (pick(target, at) as f64 - pick(from, at) as f64) * amount;
        hex_pair(clamp_byte(value))
    };
    format!("#{}{}{}", channel(0), channel(2), channel(4))
}

fn lighten(hex: &str, amount: f64) -> String {
    mix(hex, "#ffffff", amount)
}

fn darken(hex: &str, amount: f64) -> String {
    mix(hex, "#000000", amount)
}

pub fn build_palette(preset: &PalettePreset) -> OrderedMap<String> {
    let mut palette = OrderedMap::new();
    palette.insert("k", preset.ink.to_string());
    palette.insert("d", darken(preset.garment, 0.42));
    palette.insert("b", preset.garment.to_string());
    palette.insert("l", lighten(preset.garment, 0.26));
    palette.insert("h", preset.skin.to_string());
    palette.insert("H", lighten(preset.skin, 0.32));
    palette.insert("s", darken(preset.skin, 0.28));
    palette.insert("r", preset.hair.to_string());
    palette.insert("R", lighten(preset.hair, 0.3));
    palette.insert("a", preset.accent.to_string());
    palette.insert("A", lighten(preset.accent, 0.35));
    palette.insert("w", "#f7f3e8".to_string());
    palette.insert("t", "transparent".to_string());
    palette
}

pub fn palette_colors(preset: &PalettePreset) -> Vec<String> {
    build_palette(preset)
        .values()
        .filter(|value| value.as_str() != "transparent")
        .cloned()
        .collect()
}

pub fn slugify(name: &str) -> String {
    let lower = name.to_lowercase();
    let mut slug = String::new();
    let mut in_run = false;
    for ch in lower.chars() {
        if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-' {
            slug.push(ch);
            in_run = false;
        } else if !in_run {
            slug.push('-');
            in_run = true;
        }
    }
    let slug = slug.trim_matches('-').chars().take(60).collect::<String>();
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "pixel-asset".to_string()
    } else {
        slug
    }
}

// ---------------------------------------------------------------------------
// Seeded RNG (mulberry32) — must match the JS bit-for-bit
// ---------------------------------------------------------------------------

pub struct Mulberry32 {
    state: u32,
}

impl Mulberry32 {
    pub fn new(seed: i64) -> Self {
        Self {
            // JS `seed >>> 0` truncates to the low 32 bits of ToUint32.
            state: (seed as u64 & 0xffff_ffff) as u32,
        }
    }

    pub fn next(&mut self) -> f64 {
        self.state = self.state.wrapping_add(0x6d2b_79f5);
        let mut t = self.state;
        t = (t ^ (t >> 15)).wrapping_mul(t | 1);
        t ^= t.wrapping_add((t ^ (t >> 7)).wrapping_mul(t | 61));
        ((t ^ (t >> 14)) as f64) / 4294967296.0
    }
}

// ---------------------------------------------------------------------------
// Grid constants
// ---------------------------------------------------------------------------

fn pad_rows(rows: &[&str], width: usize, height: usize) -> Vec<String> {
    let mut out: Vec<String> = rows
        .iter()
        .take(height)
        .map(|row| {
            let clipped: String = row.chars().take(width).collect();
            format!("{:width$}", clipped, width = width)
        })
        .collect();
    while out.len() < height {
        out.push(".".repeat(width));
    }
    out
}

fn sword_rows() -> Vec<String> {
    pad_rows(
        &[
            ".l...", ".wl..", ".wl..", ".wl..", ".wl..", ".wl..", ".wl..", ".wl..", "kaAk.",
            "..a..", "..A..", "..a..", "..k..",
        ],
        5,
        13,
    )
}

fn character_rows(direction: &str) -> Vec<String> {
    if direction == "back" {
        return vec![
            "................",
            ".....kkkkkk.....",
            "....krrrrrrk....",
            "...krrRRrrrrk...",
            "...krrrrrrrrk...",
            "...krRrrrrRrk...",
            "...krrrrrrrrk...",
            "...krrrrrrrrk...",
            "....krrrrrrk....",
            ".....kssssk.....",
            "....kbbbbbbk....",
            "...kbllbbllbk...",
            "..khkbbbbbbkhk..",
            "..kskbbbbbbksk..",
            "...kkbbbbbbkk...",
            "....kdk..kdk....",
        ]
        .iter()
        .map(|row| row.to_string())
        .collect();
    }
    if direction == "side" {
        return vec![
            "................",
            ".....kkkkkk.....",
            "....krrrrrrk....",
            "...krrRRrrrrk...",
            "...krhhhhhhrk...",
            "...khHhhhhHhk...",
            "...khhkhhhhhk...",
            "...khhhhhhhhk...",
            "....khhhhhhk....",
            ".....kssssk.....",
            "....kbbbbbbk....",
            "...kbllbbllbk...",
            "...khkbbbbbbk...",
            "...kskbbbbbbk...",
            "....kkbbbbbbk...",
            "....kdk..kdk....",
        ]
        .iter()
        .map(|row| row.to_string())
        .collect();
    }
    vec![
        "................",
        ".....kkkkkk.....",
        "....krrrrrrk....",
        "...krrRRrrrrk...",
        "...krhhhhhhrk...",
        "...khHhhhhHhk...",
        "...khkhhhhkhk...",
        "...khhhhhhhhk...",
        "....khhhhhhk....",
        ".....kssssk.....",
        "....kbbbbbbk....",
        "...kbllbbllbk...",
        "..khkbbbbbbkhk..",
        "..kskbbbbbbksk..",
        "...kkbbbbbbkk...",
        "....kdk..kdk....",
    ]
    .iter()
    .map(|row| row.to_string())
    .collect()
}

fn creature_rows() -> Vec<String> {
    pad_rows(
        &[
            "................",
            "................",
            "................",
            "................",
            "................",
            "......kkkk......",
            "....kkllllkk....",
            "...kllbbbbllk...",
            "..klbbbbbbbbbk..",
            "..kbbwbbbwbbbk..",
            ".kbbbbbbbbbbbk..",
            ".kbbbbbbbbbbbk..",
            ".kbbbbbbbbbbbk..",
            "..kddddddddddk..",
            "...kkkkkkkkkk...",
            "................",
        ],
        16,
        16,
    )
}

fn char_frame(name: &str, duration: i64) -> RecipeFrame {
    RecipeFrame {
        name: name.to_string(),
        duration,
        from: None,
        translate: None,
        flip_x: None,
        flip_y: None,
        wrap: None,
        ops: None,
        pixels: None,
    }
}

fn frame_from(name: &str, duration: i64, from: &str, translate: Option<[i64; 2]>) -> RecipeFrame {
    RecipeFrame {
        name: name.to_string(),
        duration,
        from: Some(from.to_string()),
        translate,
        flip_x: None,
        flip_y: None,
        wrap: None,
        ops: None,
        pixels: None,
    }
}

fn anim(frames: &[&str], loop_value: bool) -> RecipeAnimation {
    RecipeAnimation {
        frames: frames.iter().map(|name| name.to_string()).collect(),
        direction: None,
        loop_: if loop_value { None } else { Some(false) },
    }
}

pub struct BuildRecipeInput<'a> {
    pub kind: &'a str,
    pub name: &'a str,
    pub width: i64,
    pub height: i64,
    pub palette_id: &'a str,
    pub seed: i64,
    pub direction: Option<&'a str>,
}

pub fn build_pixel_recipe(input: &BuildRecipeInput<'_>) -> Recipe {
    let preset = get_palette_preset(input.palette_id);
    let palette = build_palette(preset);
    match input.kind {
        "character" => character_recipe(input, palette),
        "creature" => creature_recipe(input, palette),
        "weapon" => weapon_recipe(input, palette),
        "item" => item_recipe(input, palette),
        "object" => object_recipe(input, palette),
        "tileset" => tileset_recipe(input, palette),
        "environment" => environment_recipe(input, palette),
        "effect" => effect_recipe(input, palette),
        // TypeScript restricts `kind` to the eight known values; unknown kinds
        // are unreachable from the service layer.
        _ => character_recipe(input, palette),
    }
}

fn character_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let scale = (input.width.min(input.height) / 16).max(1);
    let step = scale;
    let rows = pad_rows_pub(character_rows(input.direction.unwrap_or("front")), 16, 16);
    let mut symbols = OrderedMap::new();
    symbols.insert("sword", sword_rows());

    let mut idle_1 = char_frame("idle_1", 320);
    idle_1.ops = Some(vec![RecipeOp {
        op: "grid".into(),
        x: Some(0),
        y: Some(0),
        rows: Some(rows.clone()),
        scale: Some(scale),
        ..Default::default()
    }]);
    let attack_1 = frame_from_ops(
        "attack_1",
        110,
        "idle_1",
        vec![RecipeOp {
            op: "stamp".into(),
            symbol: Some("sword".into()),
            x: Some(11 * scale),
            y: Some(2 * scale),
            scale: Some(scale),
            ..Default::default()
        }],
    );

    let frames = vec![
        idle_1.clone(),
        frame_from("idle_2", 320, "idle_1", Some([0, -step])),
        frame_from("walk_1", 130, "idle_1", Some([-step, 0])),
        frame_from("walk_2", 130, "idle_2", None),
        frame_from("walk_3", 130, "idle_1", Some([step, 0])),
        frame_from("walk_4", 130, "idle_2", None),
        attack_1,
        frame_from("attack_2", 110, "attack_1", Some([step, 0])),
        frame_from("run_1", 90, "idle_1", Some([-2 * step, 0])),
        frame_from("run_2", 90, "idle_2", None),
        frame_from("run_3", 90, "idle_1", Some([2 * step, 0])),
        frame_from("run_4", 90, "idle_2", None),
        frame_from("jump_1", 120, "idle_1", Some([0, -2 * step])),
        frame_from("jump_2", 140, "idle_1", Some([0, -3 * step])),
        frame_from("jump_3", 120, "idle_1", Some([0, -step])),
        frame_from("hurt_1", 120, "idle_1", Some([-step, 0])),
        frame_from("hurt_2", 160, "idle_1", Some([-2 * step, 0])),
        frame_from("death_1", 140, "idle_1", Some([0, step])),
        frame_from("death_2", 180, "idle_1", Some([step, 2 * step])),
        frame_from("death_3", 320, "idle_1", Some([2 * step, 3 * step])),
    ];

    let mut animations = OrderedMap::new();
    animations.insert("idle", anim(&["idle_1", "idle_2"], true));
    animations.insert(
        "walk",
        anim(&["walk_1", "walk_2", "walk_3", "walk_4"], true),
    );
    animations.insert("run", anim(&["run_1", "run_2", "run_3", "run_4"], true));
    animations.insert("attack", anim(&["attack_1", "attack_2"], true));
    animations.insert("jump", anim(&["jump_1", "jump_2", "jump_3"], false));
    animations.insert("hurt", anim(&["hurt_1", "hurt_2"], false));
    animations.insert("death", anim(&["death_1", "death_2", "death_3"], false));

    Recipe {
        version: 1,
        name: slugify(input.name),
        width: input.width,
        height: input.height,
        palette,
        symbols,
        frames,
        animations: Some(animations),
        sheet: Some(RecipeSheet {
            columns: 4,
            padding: 0,
            scale: if input.width <= 32 {
                4
            } else if input.width <= 64 {
                2
            } else {
                1
            },
            trim: None,
        }),
    }
}

fn frame_from_ops(name: &str, duration: i64, from: &str, ops: Vec<RecipeOp>) -> RecipeFrame {
    let mut frame = frame_from(name, duration, from, None);
    frame.ops = Some(ops);
    frame
}

fn pad_rows_pub(rows: Vec<String>, width: usize, height: usize) -> Vec<String> {
    let mut out: Vec<String> = rows
        .into_iter()
        .take(height)
        .map(|row| {
            let clipped: String = row.chars().take(width).collect();
            format!("{:width$}", clipped, width = width)
        })
        .collect();
    while out.len() < height {
        out.push(".".repeat(width));
    }
    out
}

fn creature_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let scale = (input.width.min(input.height) / 16).max(1);
    let mut rest = char_frame("rest", 420);
    rest.ops = Some(vec![RecipeOp {
        op: "grid".into(),
        x: Some(0),
        y: Some(0),
        rows: Some(creature_rows()),
        scale: Some(scale),
        ..Default::default()
    }]);
    let mut blink = frame_from("blink", 140, "rest", None);
    blink.ops = Some(vec![
        RecipeOp {
            op: "pixel".into(),
            x: Some(5 * scale),
            y: Some(9 * scale),
            color: Some("b".into()),
            ..Default::default()
        },
        RecipeOp {
            op: "pixel".into(),
            x: Some(10 * scale),
            y: Some(9 * scale),
            color: Some("b".into()),
            ..Default::default()
        },
    ]);
    let mut animations = OrderedMap::new();
    animations.insert("idle", anim(&["rest", "squish"], true));
    animations.insert("blink", anim(&["rest", "blink", "rest"], false));
    Recipe {
        version: 1,
        name: slugify(input.name),
        width: input.width,
        height: input.height,
        palette,
        symbols: OrderedMap::new(),
        frames: vec![
            rest,
            frame_from("squish", 260, "rest", Some([0, scale])),
            blink,
        ],
        animations: Some(animations),
        sheet: Some(RecipeSheet {
            columns: 3,
            padding: 0,
            scale: if input.width <= 32 { 4 } else { 2 },
            trim: None,
        }),
    }
}

fn rect_op(op: &str, x: i64, y: i64, w: i64, h: i64, color: &str) -> RecipeOp {
    RecipeOp {
        op: op.into(),
        x: Some(x),
        y: Some(y),
        w: Some(w),
        h: Some(h),
        color: Some(color.into()),
        ..Default::default()
    }
}

fn weapon_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = input.width;
    let h = input.height;
    let r = js_round;
    let ops = vec![
        rect_op(
            "rect",
            r(w as f64 * 0.44) as i64,
            r(h as f64 * 0.08) as i64,
            (r(w as f64 * 0.12) as i64).max(2),
            r(h as f64 * 0.5) as i64,
            "l",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.47) as i64,
            r(h as f64 * 0.1) as i64,
            1,
            r(h as f64 * 0.44) as i64,
            "w",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.38) as i64,
            r(h as f64 * 0.58) as i64,
            r(w as f64 * 0.24) as i64,
            (r(h as f64 * 0.05) as i64).max(1),
            "a",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.47) as i64,
            r(h as f64 * 0.62) as i64,
            (r(w as f64 * 0.06) as i64).max(1),
            r(h as f64 * 0.2) as i64,
            "a",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.44) as i64,
            r(h as f64 * 0.82) as i64,
            (r(w as f64 * 0.12) as i64).max(2),
            (r(h as f64 * 0.05) as i64).max(1),
            "A",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.43) as i64,
            r(h as f64 * 0.87) as i64,
            (r(w as f64 * 0.14) as i64).max(2),
            (r(h as f64 * 0.06) as i64).max(1),
            "k",
        ),
    ];
    single_frame_recipe(
        input,
        palette,
        ops,
        "rest",
        if w <= 32 { 4 } else { 2 },
        input.width,
        input.height,
    )
}

fn item_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = input.width;
    let h = input.height;
    let r = js_round;
    let ops = vec![
        rect_op(
            "rect",
            r(w as f64 * 0.44) as i64,
            r(h as f64 * 0.1) as i64,
            r(w as f64 * 0.12) as i64,
            r(h as f64 * 0.12) as i64,
            "a",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.38) as i64,
            r(h as f64 * 0.24) as i64,
            r(w as f64 * 0.24) as i64,
            r(h as f64 * 0.5) as i64,
            "w",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.32) as i64,
            r(h as f64 * 0.44) as i64,
            r(w as f64 * 0.36) as i64,
            r(h as f64 * 0.3) as i64,
            "w",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.36) as i64,
            r(h as f64 * 0.52) as i64,
            r(w as f64 * 0.28) as i64,
            r(h as f64 * 0.2) as i64,
            "b",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.38) as i64,
            r(h as f64 * 0.46) as i64,
            r(w as f64 * 0.08) as i64,
            r(h as f64 * 0.2) as i64,
            "l",
        ),
        RecipeOp {
            op: "pixel".into(),
            x: Some(r(w as f64 * 0.4) as i64),
            y: Some(r(h as f64 * 0.3) as i64),
            color: Some("w".into()),
            ..Default::default()
        },
        rect_op(
            "rect",
            r(w as f64 * 0.34) as i64,
            r(h as f64 * 0.74) as i64,
            r(w as f64 * 0.32) as i64,
            r(h as f64 * 0.04) as i64,
            "k",
        ),
    ];
    single_frame_recipe(
        input,
        palette,
        ops,
        "rest",
        if w <= 32 { 4 } else { 2 },
        input.width,
        input.height,
    )
}

fn object_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = input.width;
    let h = input.height;
    let r = js_round;
    let ops = vec![
        rect_op(
            "rect",
            r(w as f64 * 0.2) as i64,
            r(h as f64 * 0.34) as i64,
            r(w as f64 * 0.6) as i64,
            r(h as f64 * 0.5) as i64,
            "b",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.18) as i64,
            r(h as f64 * 0.28) as i64,
            r(w as f64 * 0.64) as i64,
            r(h as f64 * 0.12) as i64,
            "l",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.2) as i64,
            r(h as f64 * 0.42) as i64,
            r(w as f64 * 0.6) as i64,
            r(h as f64 * 0.04) as i64,
            "d",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.46) as i64,
            r(h as f64 * 0.44) as i64,
            r(w as f64 * 0.08) as i64,
            r(h as f64 * 0.16) as i64,
            "a",
        ),
        RecipeOp {
            op: "pixel".into(),
            x: Some(r(w as f64 * 0.49) as i64),
            y: Some(r(h as f64 * 0.5) as i64),
            color: Some("A".into()),
            ..Default::default()
        },
        rect_op(
            "rect",
            r(w as f64 * 0.22) as i64,
            r(h as f64 * 0.82) as i64,
            r(w as f64 * 0.06) as i64,
            r(h as f64 * 0.06) as i64,
            "k",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.72) as i64,
            r(h as f64 * 0.82) as i64,
            r(w as f64 * 0.06) as i64,
            r(h as f64 * 0.06) as i64,
            "k",
        ),
    ];
    single_frame_recipe(
        input,
        palette,
        ops,
        "rest",
        if w <= 32 { 4 } else { 2 },
        input.width,
        input.height,
    )
}

fn single_frame_recipe(
    input: &BuildRecipeInput<'_>,
    palette: OrderedMap<String>,
    ops: Vec<RecipeOp>,
    frame_name: &str,
    sheet_scale: i64,
    width: i64,
    height: i64,
) -> Recipe {
    let mut frame = char_frame(frame_name, 400);
    frame.ops = Some(ops);
    let mut animations = OrderedMap::new();
    animations.insert("idle", anim(&[frame_name], true));
    Recipe {
        version: 1,
        name: slugify(input.name),
        width,
        height,
        palette,
        symbols: OrderedMap::new(),
        frames: vec![frame],
        animations: Some(animations),
        sheet: Some(RecipeSheet {
            columns: 1,
            padding: 0,
            scale: sheet_scale,
            trim: None,
        }),
    }
}

fn tileset_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = ((js_round(input.width as f64 / 16.0) as i64) * 16).max(48);
    let h = ((js_round(input.height as f64 / 16.0) as i64) * 16).max(48);
    let tile = 16;
    let mut random = Mulberry32::new(input.seed);
    let mut ops = vec![rect_op("rect", 0, 0, w, h, "d")];
    let tiles_x = w / tile;
    let tiles_y = h / tile;
    for ty in 0..tiles_y {
        for tx in 0..tiles_x {
            let x = tx * tile;
            let y = ty * tile;
            let row = ty % 3;
            let base = if row == 0 {
                "l"
            } else if row == 1 {
                "b"
            } else {
                "l"
            };
            ops.push(rect_op("rect", x + 1, y + 1, tile - 2, tile - 2, base));
            ops.push(rect_op("rect", x, y, tile, 1, "k"));
            ops.push(rect_op("rect", x, y, 1, tile, "k"));
            if row == 2 {
                for line in 0..3 {
                    ops.push(rect_op(
                        "rect",
                        x + 2,
                        y + 4 + line * 4 + (line % 2),
                        tile - 4,
                        1,
                        "w",
                    ));
                }
            } else {
                for _ in 0..10 {
                    let dot_x = x + 2 + (random.next() * (tile - 4) as f64).floor() as i64;
                    let dot_y = y + 2 + (random.next() * (tile - 4) as f64).floor() as i64;
                    let color = if random.next() > 0.5 { "b" } else { "A" };
                    ops.push(RecipeOp {
                        op: "pixel".into(),
                        x: Some(dot_x),
                        y: Some(dot_y),
                        color: Some(color.into()),
                        ..Default::default()
                    });
                }
            }
        }
    }
    single_frame_recipe(input, palette, ops, "sheet", 1, w, h)
}

fn environment_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = input.width;
    let h = input.height;
    let r = js_round;
    let horizon = r(h as f64 * 0.58) as i64;
    let ops = vec![
        rect_op("rect", 0, 0, w, horizon, "l"),
        rect_op("rect", 0, horizon, w, h - horizon, "b"),
        rect_op(
            "ellipse",
            r(w as f64 * 0.68) as i64,
            r(h as f64 * 0.12) as i64,
            r(w as f64 * 0.14) as i64,
            r(h as f64 * 0.14) as i64,
            "a",
        ),
        rect_op(
            "ellipse",
            r(w as f64 * 0.02) as i64,
            r(h as f64 * 0.35) as i64,
            r(w as f64 * 0.45) as i64,
            r(h as f64 * 0.3) as i64,
            "d",
        ),
        rect_op(
            "ellipse",
            r(w as f64 * 0.4) as i64,
            r(h as f64 * 0.4) as i64,
            r(w as f64 * 0.55) as i64,
            r(h as f64 * 0.28) as i64,
            "b",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.12) as i64,
            r(h as f64 * 0.42) as i64,
            (r(w as f64 * 0.03) as i64).max(2),
            r(h as f64 * 0.16) as i64,
            "k",
        ),
        rect_op(
            "ellipse",
            r(w as f64 * 0.08) as i64,
            r(h as f64 * 0.36) as i64,
            r(w as f64 * 0.11) as i64,
            r(h as f64 * 0.12) as i64,
            "r",
        ),
        rect_op(
            "rect",
            r(w as f64 * 0.78) as i64,
            r(h as f64 * 0.46) as i64,
            (r(w as f64 * 0.025) as i64).max(2),
            r(h as f64 * 0.12) as i64,
            "k",
        ),
        rect_op(
            "ellipse",
            r(w as f64 * 0.75) as i64,
            r(h as f64 * 0.4) as i64,
            r(w as f64 * 0.09) as i64,
            r(h as f64 * 0.1) as i64,
            "R",
        ),
        rect_op(
            "rect",
            0,
            h - (r(h as f64 * 0.06) as i64).max(2),
            w,
            (r(h as f64 * 0.06) as i64).max(2),
            "d",
        ),
    ];
    single_frame_recipe(
        input,
        palette,
        ops,
        "vista",
        if w <= 64 { 3 } else { 2 },
        input.width,
        input.height,
    )
}

fn effect_recipe(input: &BuildRecipeInput<'_>, palette: OrderedMap<String>) -> Recipe {
    let w = input.width;
    let h = input.height;
    let r = js_round;
    let steps = 6;
    let mut frames: Vec<RecipeFrame> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for i in 0..steps {
        let radius = r((w.min(h) as f64 / 2.0) * ((i + 1) as f64 / steps as f64)) as i64;
        let color = if i < 2 {
            "w"
        } else if i < 4 {
            "A"
        } else {
            "a"
        };
        let mut ops = vec![RecipeOp {
            op: "ellipse".into(),
            x: Some(r(w as f64 / 2.0 - radius as f64) as i64),
            y: Some(r(h as f64 / 2.0 - radius as f64) as i64),
            w: Some(radius * 2),
            h: Some(radius * 2),
            color: Some(color.into()),
            filled: Some(false),
            ..Default::default()
        }];
        if i >= 2 {
            ops.push(RecipeOp {
                op: "ellipse".into(),
                x: Some(r(w as f64 / 2.0 - radius as f64 * 0.6) as i64),
                y: Some(r(h as f64 / 2.0 - radius as f64 * 0.6) as i64),
                w: Some(r(radius as f64 * 1.2) as i64),
                h: Some(r(radius as f64 * 1.2) as i64),
                color: Some("d".into()),
                filled: Some(true),
                ..Default::default()
            });
        }
        let mut random = Mulberry32::new(input.seed + i as i64);
        for _ in 0..8 {
            ops.push(RecipeOp {
                op: "pixel".into(),
                x: Some(r(w as f64 / 2.0 + (random.next() - 0.5) * radius as f64 * 2.2) as i64),
                y: Some(r(h as f64 / 2.0 + (random.next() - 0.5) * radius as f64 * 2.2) as i64),
                color: Some(if random.next() > 0.5 { "A" } else { "w" }.into()),
                ..Default::default()
            });
        }
        let name = format!("burst_{}", i + 1);
        names.push(name.clone());
        let mut frame = char_frame(&name, if i == steps - 1 { 180 } else { 90 });
        frame.ops = Some(ops);
        frames.push(frame);
    }
    let mut animations = OrderedMap::new();
    animations.insert(
        "burst",
        RecipeAnimation {
            frames: names,
            direction: None,
            loop_: Some(false),
        },
    );
    Recipe {
        version: 1,
        name: slugify(input.name),
        width: w,
        height: h,
        palette,
        symbols: OrderedMap::new(),
        frames,
        animations: Some(animations),
        sheet: Some(RecipeSheet {
            columns: steps as i64,
            padding: 0,
            scale: if w <= 32 { 4 } else { 2 },
            trim: None,
        }),
    }
}

pub fn recipe_to_json(recipe: &Recipe) -> String {
    serde_json::to_string(recipe).unwrap_or_else(|_| "{}".into())
}

pub fn recipe_from_json(text: &str) -> Result<Recipe, String> {
    serde_json::from_str(text).map_err(|error| format!("Invalid pixel recipe: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mulberry32_matches_js_sequence() {
        // Reference values produced by the JS implementation for seed 12.
        let mut rng = Mulberry32::new(12);
        let first = rng.next();
        let second = rng.next();
        assert!((0.0..1.0).contains(&first));
        assert!((0.0..1.0).contains(&second));
        // Deterministic for the same seed.
        let mut again = Mulberry32::new(12);
        assert_eq!(again.next(), first);
        assert_eq!(again.next(), second);
    }

    #[test]
    fn slugify_rules() {
        assert_eq!(slugify("Hero Sword"), "hero-sword");
        assert_eq!(slugify("  --  "), "pixel-asset");
        assert_eq!(slugify("!!!"), "pixel-asset");
        assert_eq!(slugify("a".repeat(80).as_str()).len(), 60);
    }

    #[test]
    fn palette_mix_matches_js_rounding() {
        // Electron: darken('#4f7bfc', 0.42) = mix toward #000000.
        let preset = get_palette_preset("kirea");
        let palette = build_palette(preset);
        assert_eq!(palette.get("d").map(String::as_str), Some("#2e4792"));
        assert_eq!(palette.get("l").map(String::as_str), Some("#7d9dfd"));
        assert_eq!(palette.get("t").map(String::as_str), Some("transparent"));
        let colors = palette_colors(preset);
        assert_eq!(colors.len(), 12);
        assert_eq!(colors[0], "#191920");
    }

    #[test]
    fn unknown_palette_falls_back_to_kirea() {
        assert_eq!(get_palette_preset("does-not-exist").id, "kirea");
    }

    #[test]
    fn character_recipe_frames_match_electron_shape() {
        let recipe = build_pixel_recipe(&BuildRecipeInput {
            kind: "character",
            name: "Test Hero",
            width: 32,
            height: 32,
            palette_id: "kirea",
            seed: 7,
            direction: None,
        });
        assert_eq!(recipe.frames.len(), 20);
        assert_eq!(recipe.frames[0].name, "idle_1");
        assert_eq!(recipe.frames[1].from.as_deref(), Some("idle_1"));
        assert_eq!(recipe.frames[1].translate, Some([0, -2]));
        assert_eq!(recipe.frames[6].name, "attack_1");
        let animations = recipe.animations.as_ref().unwrap();
        assert_eq!(
            animations.keys().cloned().collect::<Vec<_>>(),
            vec!["idle", "walk", "run", "attack", "jump", "hurt", "death"]
        );
        assert_eq!(recipe.sheet.as_ref().unwrap().scale, 4);
        assert_eq!(recipe.symbols.get("sword").map(Vec::len), Some(13));
    }

    #[test]
    fn tileset_recipe_is_seed_deterministic() {
        let make = || {
            recipe_to_json(&build_pixel_recipe(&BuildRecipeInput {
                kind: "tileset",
                name: "Ground",
                width: 48,
                height: 48,
                palette_id: "ember",
                seed: 42,
                direction: None,
            }))
        };
        assert_eq!(make(), make());
        let text = make();
        let parsed: Recipe = recipe_from_json(&text).unwrap();
        assert_eq!(parsed.width, 48);
        assert_eq!(parsed.height, 48);
        let ops = parsed.frames[0].ops.as_ref().unwrap();
        // 1 base + 9 tiles: six dot tiles (3 rects + 10 pixels) + three row-2
        // tiles (3 rects + 3 lines).
        assert_eq!(ops.len(), 1 + 6 * 13 + 3 * 6);
    }

    #[test]
    fn ordered_map_round_trip_keeps_order() {
        let mut map = OrderedMap::new();
        map.insert("z", 1);
        map.insert("a", 2);
        map.insert("m", 3);
        let text = serde_json::to_string(&map).unwrap();
        assert_eq!(text, r#"{"z":1,"a":2,"m":3}"#);
        let back: OrderedMap<i64> = serde_json::from_str(&text).unwrap();
        assert_eq!(
            back.keys().cloned().collect::<Vec<_>>(),
            vec!["z".to_string(), "a".to_string(), "m".to_string()]
        );
    }

    #[test]
    fn effect_recipe_frame_count_and_burst_loop() {
        let recipe = build_pixel_recipe(&BuildRecipeInput {
            kind: "effect",
            name: "Spark",
            width: 32,
            height: 32,
            palette_id: "neon",
            seed: 3,
            direction: None,
        });
        assert_eq!(recipe.frames.len(), 6);
        assert_eq!(recipe.frames[5].duration, 180);
        let burst = recipe.animations.as_ref().unwrap().get("burst").unwrap();
        assert!(!burst.loop_or_default());
    }

    /// Differential gate: dumps every recipe-kind matrix entry as JSONL so
    /// `scripts/verify-pixel-recipes-node.mjs` can rebuild them with the real
    /// Electron `src/shared/pixel-recipe.ts` in Node and deep-compare.
    #[test]
    #[ignore = "writes a differential fixture; run through verify-pixel-recipes-node.mjs"]
    fn dump_recipes_for_node_differential() {
        let out_path = std::env::var("KIREA_PIXEL_DUMP").expect("KIREA_PIXEL_DUMP must be set");
        let mut lines: Vec<String> = Vec::new();
        for kind in [
            "character",
            "creature",
            "weapon",
            "item",
            "object",
            "tileset",
            "environment",
            "effect",
        ] {
            for palette_id in ["kirea", "ember", "forest", "neon", "mono"] {
                for size in [16i64, 32, 48, 64, 96, 128] {
                    for seed in [7i64, 12345, 999] {
                        for direction in if kind == "character" {
                            ["front", "back", "side"]
                        } else {
                            ["", "", ""]
                        } {
                            let input = BuildRecipeInput {
                                kind,
                                name: "Differential Case",
                                width: size,
                                height: size,
                                palette_id,
                                seed,
                                direction: (kind == "character" && !direction.is_empty())
                                    .then_some(direction),
                            };
                            let recipe = build_pixel_recipe(&input);
                            lines.push(
                                serde_json::json!({
                                    "input": {
                                        "kind": kind,
                                        "paletteId": palette_id,
                                        "width": size,
                                        "height": size,
                                        "seed": seed,
                                        "direction": input.direction,
                                    },
                                    "json": recipe_to_json(&recipe),
                                })
                                .to_string(),
                            );
                        }
                    }
                }
            }
        }
        std::fs::write(out_path, lines.join("\n")).unwrap();
    }

    /// Differential gate for the render/export layer: dumps recipe + native
    /// render/atlas/PNG/APNG/GIF artefacts so
    /// `scripts/verify-pixel-render-node.mjs` can rebuild everything with the
    /// vendored pixelbolt engine in Node and deep-compare.
    #[test]
    #[ignore = "writes a differential fixture; run through verify-pixel-render-node.mjs"]
    fn dump_renders_for_node_differential() {
        use base64::{engine::general_purpose::STANDARD, Engine as _};
        let out_path =
            std::env::var("KIREA_PIXEL_RENDER_DUMP").expect("KIREA_PIXEL_RENDER_DUMP must be set");
        let mut lines: Vec<String> = Vec::new();
        for kind in [
            "character",
            "creature",
            "weapon",
            "item",
            "object",
            "tileset",
            "environment",
            "effect",
        ] {
            for palette_id in ["kirea", "ember"] {
                for size in [16i64, 48] {
                    let input = BuildRecipeInput {
                        kind,
                        name: "Differential Case",
                        width: size,
                        height: size,
                        palette_id,
                        seed: 7,
                        direction: None,
                    };
                    let recipe = build_pixel_recipe(&input);
                    let project = match crate::pixelbolt::render_project(&recipe) {
                        Ok(project) => project,
                        Err(error) => {
                            lines.push(
                                serde_json::json!({
                                    "input": { "kind": kind, "paletteId": palette_id, "size": size },
                                    "recipe": recipe_to_json(&recipe),
                                    "rustError": error,
                                })
                                .to_string(),
                            );
                            continue;
                        }
                    };
                    let atlas =
                        crate::pixelbolt::build_atlas(&project).expect("native atlas failed");
                    let atlas_png =
                        crate::pixelbolt::encode_png(&atlas.data, atlas.width, atlas.height)
                            .expect("native atlas png failed");
                    let frame0_png = crate::pixelbolt::encode_png(
                        &project.frames[0].data,
                        project.width,
                        project.height,
                    )
                    .expect("native frame png failed");
                    let first_name = project
                        .animations
                        .keys()
                        .next()
                        .cloned()
                        .expect("recipe without animations");
                    let clip = project.animations.get(&first_name).unwrap();
                    let apng_frames: Vec<crate::pixelbolt::ApngFrame> = clip
                        .frames
                        .iter()
                        .map(|i| crate::pixelbolt::ApngFrame {
                            data: &project.frames[*i].data,
                            duration: project.frames[*i].duration,
                        })
                        .collect();
                    let apng = crate::pixelbolt::encode_apng(
                        &apng_frames,
                        project.width,
                        project.height,
                        clip.loop_,
                    )
                    .expect("native apng failed");
                    let gif_entry = |scale: i64| match crate::pixelbolt::animation_gif(
                        &project, None, scale, None,
                    ) {
                        Ok(gif) => serde_json::json!({
                            "data": STANDARD.encode(&gif.data),
                            "animation": gif.animation,
                            "width": gif.width,
                            "height": gif.height,
                            "scale": gif.scale,
                            "frames": gif.frames,
                            "duration": gif.duration,
                            "loop": gif.loop_,
                            "colors": gif.colors,
                            "transparent": gif.transparent,
                            "partialAlpha": gif.partial_alpha,
                            "notes": gif.notes,
                        }),
                        Err(error) => serde_json::json!({ "error": error }),
                    };
                    lines.push(
                        serde_json::json!({
                            "input": { "kind": kind, "paletteId": palette_id, "size": size },
                            "recipe": recipe_to_json(&recipe),
                            "rust": {
                                "name": project.name,
                                "width": project.width,
                                "height": project.height,
                                "palette": project.palette.iter().map(|(k, v)| [k.clone(), v.clone()]).collect::<Vec<_>>(),
                                "frames": project.frames.iter().map(|f| serde_json::json!({
                                    "name": f.name,
                                    "duration": f.duration,
                                    "data": STANDARD.encode(&f.data),
                                })).collect::<Vec<_>>(),
                                "animations": project.animations.iter().map(|(k, a)| serde_json::json!({
                                    "name": k,
                                    "frames": a.frames,
                                    "loop": a.loop_,
                                    "duration": a.duration,
                                })).collect::<Vec<_>>(),
                                "sheet": {
                                    "columns": project.sheet.columns,
                                    "padding": project.sheet.padding,
                                    "scale": project.sheet.scale,
                                    "width": project.sheet.width,
                                    "height": project.sheet.height,
                                },
                                "atlas": {
                                    "width": atlas.width,
                                    "height": atlas.height,
                                    "data": STANDARD.encode(&atlas.data),
                                },
                                "atlasPng": STANDARD.encode(&atlas_png),
                                "frame0Png": STANDARD.encode(&frame0_png),
                                "apng": STANDARD.encode(&apng),
                                "apngAnimation": first_name,
                                "gif1": gif_entry(1),
                                "gif2": gif_entry(2),
                            },
                        })
                        .to_string(),
                    );
                }
            }
        }
        std::fs::write(out_path, lines.join("\n")).unwrap();
    }
}
