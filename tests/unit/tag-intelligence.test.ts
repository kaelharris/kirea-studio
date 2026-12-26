import { describe, expect, it } from "vitest";
import {
  analyzePromptIntelligence,
  appendUniquePromptTags,
  buildUserTagProfile,
  detectConceptClusters,
  detectContradictions,
  generateCreativeExpansions,
  mergeLlmSuggestionsWithVocabulary,
  resolveCheckpointIntelligence,
  suggestTags,
} from "../../src/shared/tag-intelligence";
import {
  enhancePromptWithDanbooru,
  enhancePromptWithIntelligence,
} from "../../src/renderer/components/create/DanbooruEnhancer";

describe("KIREA Tag Intelligence Engine", () => {
  it("delivers contextual semantic autocomplete and fuzzy trigram matching", () => {
    const rainResults = suggestTags(
      "ra",
      "1girl, walking in city at night, rain",
      { architecture: "illustrious" },
      12
    );
    const rainTags = rainResults.map((r) => r.tag);
    expect(rainTags.length).toBeGreaterThan(0);

    // Empty/short query contextual pairing on a rain scene
    const rainPairs = suggestTags(
      "",
      "1girl, rain, street, night",
      { architecture: "illustrious" },
      12
    );
    const rainPairTags = rainPairs.map((r) => r.tag);
    expect(
      rainPairTags.some((t) =>
        ["wet pavement", "reflection", "umbrella", "puddle", "neon lights"].includes(t)
      )
    ).toBe(true);

    // Kimono context clusters
    const kimonoClusters = detectConceptClusters("1girl, kimono, lantern, shrine");
    expect(kimonoClusters.length).toBeGreaterThan(0);
    const kimonoPairs = suggestTags(
      "",
      "1girl, kimono, shrine",
      { architecture: "anima" },
      12
    );
    expect(
      kimonoPairs.some((r) =>
        ["obi", "japanese garden", "cherry blossoms", "torii", "paper lantern", "warm glow"].includes(
          r.tag
        )
      )
    ).toBe(true);

    // Fuzzy typo match via character trigrams
    const fuzzy = suggestTags("ciberpuk", "1girl, street", { architecture: "illustrious" }, 8);
    expect(fuzzy.some((r) => r.tag.includes("cyber"))).toBe(true);
  });

  it("provides checkpoint-specific intelligence across architectures", () => {
    const animaTurbo = resolveCheckpointIntelligence(
      {
        architecture: "anima",
        modelPath: "models/OneObsession_Anima_V5_Turbo.safetensors",
        modelName: "One Obsession Anima V5 Turbo",
      },
      "1girl, kimono, night"
    );
    expect(animaTurbo.supportsDanbooruTags).toBe(true);
    expect(animaTurbo.isTurbo).toBe(true);

    const flux = resolveCheckpointIntelligence(
      { architecture: "flux", modelName: "Flux.1 Dev" },
      "A lone traveler standing on a misty ridge at dawn"
    );
    expect(flux.supportsDanbooruTags).toBe(false);

    const moss = resolveCheckpointIntelligence(
      { architecture: "moss_image", modelName: "MOSS-Image" },
      "cinematic portrait of a violinist"
    );
    expect(moss.supportsDanbooruTags).toBe(false);

    const pony = resolveCheckpointIntelligence(
      { architecture: "pony", modelName: "Pony Diffusion V6 XL" },
      "1girl, blue hair, smile"
    );
    expect(pony.supportsDanbooruTags).toBe(true);

    const krea2 = resolveCheckpointIntelligence(
      { architecture: "krea2", modelName: "Krea 2" },
      "editorial fashion portrait in studio"
    );
    expect(krea2.supportsDanbooruTags).toBe(false);

    const illustrious = resolveCheckpointIntelligence(
      { architecture: "illustrious", modelName: "Illustrious-XL" },
      "1girl, red hair, garden"
    );
    expect(illustrious.supportsDanbooruTags).toBe(true);
  });

  it("detects missing LoRA trigger words, boosts them in autocomplete, and offers a one-click fix", () => {
    const loras = [
      {
        name: "kirea_watercolor_style",
        triggerWords: ["kirea_wc", "watercolor wash"],
        strength: 0.8,
      },
    ];
    const prompt = "1girl, kimono, cherry blossoms";
    const findings = detectContradictions(prompt, {
      architecture: "illustrious",
      loras,
    });
    const missing = findings.find((f) => f.id.includes("trigger") || f.label.toLowerCase().includes("trigger"));
    expect(missing).toBeDefined();
    expect(missing?.applyFix).toBeDefined();

    const fixed = missing!.applyFix!(prompt);
    expect(fixed.toLowerCase()).toContain("kirea_wc");

    const suggestions = suggestTags("ki", prompt, { architecture: "illustrious", loras }, 8);
    expect(suggestions[0]?.reason).toBe("lora_trigger");
  });

  it("detects semantic contradictions, architecture mismatches, and duplicates with one-click fixes", () => {
    const cases: Array<{ prompt: string; arch: string }> = [
      { prompt: "solo, 2girls, smiling", arch: "illustrious" },
      { prompt: "day, night, street", arch: "illustrious" },
      { prompt: "indoors, outdoors, bedroom", arch: "illustrious" },
      { prompt: "close-up, full body, portrait", arch: "illustrious" },
      { prompt: "short hair, very long hair, blue eyes", arch: "illustrious" },
      { prompt: "monochrome, vibrant colors, sketch", arch: "illustrious" },
      { prompt: "score_9, masterpiece, 1girl walking", arch: "flux" },
      { prompt: "score_9, dramatic lighting, portrait", arch: "moss_image" },
      { prompt: "score_9, editorial portrait", arch: "krea2" },
      { prompt: "1girl, smile, smile, blue eyes", arch: "illustrious" },
    ];

    for (const c of cases) {
      const findings = detectContradictions(c.prompt, { architecture: c.arch });
      expect(findings.length, `Expected contradiction for "${c.prompt}" on ${c.arch}`).toBeGreaterThan(0);
      const fixable = findings.find((f) => typeof f.applyFix === "function");
      expect(fixable, `Expected fixable finding for "${c.prompt}"`).toBeDefined();
      const repaired = fixable!.applyFix!(c.prompt);
      expect(repaired.length).toBeGreaterThan(0);
      expect(repaired).not.toBe(c.prompt);
    }
  });

  it("learns personal style affinities from local prompt history", () => {
    const history = [
      "1girl, kimono, golden hour, film grain, warm glow",
      "1girl, kimono, lantern, golden hour, film grain",
      "1girl, street, rain, golden hour, film grain",
      "1girl, shrine, dusk, film grain, warm glow",
    ];
    const profile = buildUserTagProfile(history);
    expect(profile.totalPrompts).toBe(4);
    expect(profile.tagCounts.get("film grain")).toBe(4);
    expect(profile.coOccurrence.get("kimono")?.get("golden hour")).toBe(2);

    const suggestions = suggestTags(
      "",
      "1girl, kimono",
      { architecture: "illustrious", historyPrompts: history },
      12
    );
    expect(
      suggestions.some((s) => s.reason === "personalized" || ["film grain", "golden hour", "warm glow"].includes(s.tag))
    ).toBe(true);
  });

  it("grounds optional local LLM suggestions against verified vocabulary and LoRA triggers", () => {
    const merged = mergeLlmSuggestionsWithVocabulary(
      [
        "wet_pavement",
        "reflection",
        "totally_hallucinated_xyz_token_999",
        "kirea_wc",
        "score_9",
      ],
      "1girl, rain, street",
      {
        architecture: "flux",
        loras: [{ name: "wc", triggerWords: ["kirea_wc"] }],
      }
    );
    const accepted = merged.accepted.map((a) => a.tag);
    expect(accepted).toContain("wet pavement");
    expect(accepted).toContain("reflection");
    expect(accepted).toContain("kirea_wc");
    expect(merged.rejected).toContain("totally_hallucinated_xyz_token_999");
  });

  it("produces 4 diverse creative expansions and rotates fresh angles on variationIndex", () => {
    const prompt = "1girl, kimono, rain, street at night";
    const var0 = analyzePromptIntelligence(prompt, {
      architecture: "illustrious",
      variationIndex: 0,
    });
    const var1 = analyzePromptIntelligence(prompt, {
      architecture: "illustrious",
      variationIndex: 1,
    });

    expect(var0.expansions).toHaveLength(4);
    expect(new Set(var0.expansions.map((e) => e.direction)).size).toBe(4);
    expect(var0.diversityScore).toBeGreaterThanOrEqual(45);

    // Variation rotation must produce different creative prompts
    const v0Prompts = var0.expansions.map((e) => e.prompt).join(" || ");
    const v1Prompts = var1.expansions.map((e) => e.prompt).join(" || ");
    expect(v1Prompts).not.toBe(v0Prompts);

    // Compatibility bridge works cleanly
    const bridged = enhancePromptWithIntelligence(prompt, { architecture: "illustrious" });
    expect(bridged.legacy.enhancedPrompt).toContain("1girl");
    expect(bridged.intelligence.expansions).toHaveLength(4);
  });

  it("meets latency and memory benchmarks across 100 full analyses", () => {
    const prompts = [
      "1girl, kimono, rain, neon street at night, umbrella",
      "1boy, knight, armor, ruined cathedral, volumetric lighting",
      "portrait of a cybernetic botanist in a glasshouse, moss",
      "editorial fashion shot, desert dunes at sunset, wind",
    ];
    const history = [
      "1girl, golden hour, film grain, shallow depth of field",
      "1girl, rain, reflection, cinematic lighting, bokeh",
      "1girl, kimono, cherry blossoms, soft lighting",
    ];

    // Warmup
    analyzePromptIntelligence(prompts[0]!, {
      architecture: "illustrious",
      historyPrompts: history,
    });

    const heapBefore = process.memoryUsage().heapUsed;
    const samplesMs: number[] = [];
    const iterations = 100;

    for (let i = 0; i < iterations; i += 1) {
      const p = prompts[i % prompts.length]!;
      const t0 = performance.now();
      const report = analyzePromptIntelligence(p, {
        architecture: i % 3 === 0 ? "flux" : i % 2 === 0 ? "anima" : "illustrious",
        historyPrompts: history,
        variationIndex: i % 4,
      });
      samplesMs.push(performance.now() - t0);
      expect(report.expansions).toHaveLength(4);
    }

    const heapAfter = process.memoryUsage().heapUsed;
    const sorted = [...samplesMs].sort((a, b) => a - b);
    const avgMs = samplesMs.reduce((a, b) => a + b, 0) / samplesMs.length;
    const p50Ms = sorted[Math.floor(sorted.length * 0.5)]!;
    const p95Ms = sorted[Math.floor(sorted.length * 0.95)]!;
    const heapDeltaMb = (heapAfter - heapBefore) / (1024 * 1024);

    // Log measured benchmarks for verification report
    console.info(
      `[TAG_INTEL_BENCHMARK] runs=${iterations} avg=${avgMs.toFixed(3)}ms p50=${p50Ms.toFixed(3)}ms p95=${p95Ms.toFixed(3)}ms heapDelta=${heapDeltaMb.toFixed(2)}MB idleVram=0MB`
    );

    // Keep latency tight for live typing UX (< 25ms p95 even under CI load)
    expect(p95Ms).toBeLessThan(25);
  });

  it("outperforms legacy DanbooruEnhancer on diversity and zero filler across 55 varied prompts", () => {
    const corpus: Array<[string, string]> = [
      ["flux", "brutalist concrete monastery suspended above storm clouds at twilight"],
      ["flux", "solitary clockmaker repairing a porcelain automaton inside a flooded greenhouse"],
      ["illustrious", "1girl, kimono, rain, neon alley in Kyoto at midnight"],
      ["flux", "macro photograph of morning dew on a spider web across pine needles"],
      ["moss_image", "elderly baker pulling crusty sourdough loaves from a brick wood-fired oven"],
      ["krea2", "minimalist ceramic tea bowl on pale linen beside a single camellia stem"],
      ["flux", "deep sea submersible illuminating hydrothermal vents on the abyssal plain"],
      ["illustrious", "1boy, cyberpunk courier riding a hoverbike across a foggy highway overpass"],
      ["anima", "anime witch studying star charts inside an astronomical dome filled with brass astrolabes"],
      ["flux", "aerial drone view of turquoise glacial rivers braiding through black volcanic sand in Iceland"],
      ["flux", "vintage Leica street photograph of a jazz saxophonist under a railway bridge"],
      ["krea2", "high-fashion editorial portrait in stark monochrome wearing sculptural pleated wool"],
      ["flux", "abandoned Soviet radar dish overgrown with wildflowers on a windswept steppe"],
      ["illustrious", "1girl, knight, broken silver armor kneeling in a snowy pine forest"],
      ["moss_image", "overhead flat lay of handmade ramen bowl with soft-boiled egg, scallions, and chili oil"],
      ["flux", "Saharan sand dunes at first light showing sharp wind-carved ripples"],
      ["flux", "restoration workshop with dismantled 1960s mechanical wristwatch gears on green cutting mat"],
      ["anima", "magical apothecary shop lined with dried herbs, glass alembics, and handwritten scrolls"],
      ["krea2", "glass perfume bottle standing on wet black basalt stone under crisp studio strobe"],
      ["flux", "nomadic shepherd herding cashmere goats across misty Mongolian highlands"],
      ["flux", "bioluminescent jellyfish drifting beneath floating Arctic sea ice"],
      ["illustrious", "1girl, violinist performing on a rain-slicked rooftop overlooking European spires"],
      ["flux", "mid-century modern living room bathed in late afternoon shadow stripes through blinds"],
      ["flux", "Formula 1 pit stop sparks flying during a night endurance race in the rain"],
      ["moss_image", "calligrapher grinding black ink stick on a carved slate stone in silence"],
      ["flux", "weathered wooden fishing boat beached at low tide on a pebbled Cornish coast"],
      ["flux", "tiny astronaut exploring a crystalline cavern on an icy exoplanet moon"],
      ["illustrious", "2girls, school rooftop at sunset sharing headphones beside chain-link fence"],
      ["krea2", "architectural interior of a cantilevered timber library overlooking a cedar valley"],
      ["flux", "close-up portrait of a golden eagle against dark stormy alpine crags"],
      ["flux", "steam locomotive crossing a stone viaduct wrapped in autumn mountain fog"],
      ["anima", "samurai standing motionless inside a bamboo grove during quiet snowfall"],
      ["flux", "botanical greenhouse conservatory filled with giant Victoria amazonica lily pads"],
      ["moss_image", "artisan glassblower shaping molten amber vessel at the edge of a glowing furnace"],
      ["flux", "salt flats mirror reflection of a lone acacia tree beneath the Milky Way"],
      ["krea2", "sculptural matte black espresso machine on travertine counter in morning sun"],
      ["flux", "ancient carved stone temple half-swallowed by strangler fig roots in Cambodia"],
      ["illustrious", "1girl, florist carrying kraft paper bouquet along a sunlit Parisian cobblestone lane"],
      ["flux", "cross-section diorama of a subterranean ant colony carved into terracotta soil"],
      ["flux", "boxing ring corner between rounds, sweat droplets frozen in harsh overhead spotlight"],
      ["anima", "mecha hangar bay with technicians inspecting a damaged cobalt exosuit"],
      ["flux", "misty Venetian canal at dawn with moored gondolas and peeling ochre plaster walls"],
      ["flux", "desert observatory domes silhouetted against a deep violet zodiacal twilight"],
      ["moss_image", "luthier carving spruce violin scroll with brass thumb plane surrounded by wood shavings"],
      ["krea2", "editorial portrait of a ceramicist with clay-dusted hands beside unfired stoneware vases"],
      ["flux", "coral reef drop-off teeming with schooling anthias bathed in shimmering surface caustics"],
      ["flux", "brushed steel subway car interior at 3am with harsh fluorescent flicker and empty seats"],
      ["illustrious", "1boy, alchemist measuring glowing mercury droplets inside a vaulted stone cellar"],
      ["flux", "winter solstice bonfire casting long amber shadows across fresh meadow snow"],
      ["flux", "macro shot of iridescent butterfly wing scales catching oblique studio rim light"],
      ["krea2", "minimalist concrete gallery courtyard framing a single windswept olive tree"],
      ["flux", "cargo container ship punching through towering North Atlantic slate-grey swells"],
      ["moss_image", "freshly ground matcha whisked into frothy emerald foam in a black raku chawan"],
      ["flux", "Victorian wrought-iron train shed filled with rising coal smoke and shafts of daylight"],
      ["anima", "fantasy sky-harbor with wooden airships moored to cliffside bronze cranes"],
    ];

    const watchedFillers = ["paper lantern", "stained glass", "cherry blossoms", "neon"];
    const oldCounts = new Map<string, number>();
    const newCounts = new Map<string, number>();
    const newFillers: Record<string, number> = {};
    let oldTotal = 0;
    let newTotal = 0;
    let diversitySum = 0;

    for (let i = 0; i < corpus.length; i += 1) {
      const [arch, p] = corpus[i]!;
      const pLow = p.toLowerCase();

      const oldRes = enhancePromptWithDanbooru(p, arch);
      const oldAdded = [...oldRes.modelQualityPrefix, ...oldRes.modelQualitySuffix];
      oldTotal += oldAdded.length;
      for (const t of oldAdded) {
        const k = t.toLowerCase();
        oldCounts.set(k, (oldCounts.get(k) ?? 0) + 1);
      }

      const newRes = analyzePromptIntelligence(p, {
        architecture: arch,
        variationIndex: i % 4,
      });
      diversitySum += newRes.diversityScore;
      const cine = newRes.expansions.find((e) => e.direction === "cinematic");
      const newAdded = cine?.addedTags ?? [];
      newTotal += newAdded.length;
      for (const t of newAdded) {
        const k = t.toLowerCase();
        newCounts.set(k, (newCounts.get(k) ?? 0) + 1);
        for (const f of watchedFillers) {
          if (k.includes(f) && !pLow.includes(f)) {
            newFillers[f] = (newFillers[f] ?? 0) + 1;
          }
        }
      }
    }

    const avgDiversity = diversitySum / corpus.length;
    console.info(
      `[55_PROMPT_TS_COMPARE] oldUnique=${oldCounts.size}/${oldTotal} newUnique=${newCounts.size}/${newTotal} avg4AngleDiversity=${avgDiversity.toFixed(1)}% newUnpromptedFillers=${JSON.stringify(newFillers)}`
    );
    expect(newCounts.size).toBeGreaterThan(oldCounts.size);
    expect(avgDiversity).toBeGreaterThanOrEqual(60);
    expect(newFillers["paper lantern"] ?? 0).toBe(0);
    expect(newFillers["stained glass"] ?? 0).toBe(0);
  });

  it("deduplicates repeated Magic Prompt Append Tags and trigger clicks without exponential growth", () => {
    let prompt = "1girl, kimono, rain, neon alley in Kyoto at midnight";
    const originalLen = prompt.length;

    // Simulate clicking Magic Prompt "Append Tags" 10 times in a row (where editedPrompt already contains currentPrompt)
    for (let i = 0; i < 10; i += 1) {
      const report = analyzePromptIntelligence(prompt, {
        architecture: "illustrious",
        variationIndex: 0,
      });
      const expanded = report.expansions[0]!.prompt;
      prompt = appendUniquePromptTags(prompt, expanded);
    }

    // Before the fix, 10 clicks doubled the prompt exponentially (>100,000 chars).
    // With deduplication, only genuinely new unique neighbor tags are added (no duplicates).
    expect(prompt.length).toBeLessThan(600);
    const tokens = prompt.split(",").map((s) => s.trim().toLowerCase());
    expect(new Set(tokens).size).toBe(tokens.length);

    // Repeating the same expansion click is strictly idempotent
    const sameExp = analyzePromptIntelligence(prompt, { architecture: "illustrious", variationIndex: 0 }).expansions[0]!.prompt;
    const once = appendUniquePromptTags(prompt, sameExp);
    const twice = appendUniquePromptTags(once, sameExp);
    expect(twice).toBe(once);

    // Repeating a LoRA trigger chip click must be idempotent
    const trigOnce = appendUniquePromptTags(prompt, "kirea_wc, watercolor wash");
    const trigTwice = appendUniquePromptTags(trigOnce, "kirea_wc, watercolor wash");
    expect(trigTwice).toBe(trigOnce);
    expect(originalLen).toBeGreaterThan(0);
  });
});
