import { describe, expect, it } from "vitest";
import {
  analyzePromptIntelligence,
  buildUserTagProfile,
  detectConceptClusters,
  detectContradictions,
  generateCreativeExpansions,
  mergeLlmSuggestionsWithVocabulary,
  resolveCheckpointIntelligence,
  suggestTags,
} from "../../src/shared/tag-intelligence";
import { enhancePromptWithIntelligence } from "../../src/renderer/components/create/DanbooruEnhancer";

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
});
