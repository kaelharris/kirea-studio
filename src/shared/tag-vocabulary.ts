/**
 * KIREA Tag Intelligence Engine — Verified Canonical Tag Ontology
 *
 * Organized by semantic category, concept cluster, synonyms, and verified
 * co-occurrence neighbors. Pure local data (0 MB VRAM, instant startup).
 */

export type IntelTagCategory =
  | "character"
  | "clothing"
  | "action"
  | "environment"
  | "lighting"
  | "camera"
  | "style"
  | "mood"
  | "quality"
  | "composition";

export type ConceptCluster =
  | "rain_noir"
  | "sunlit_garden"
  | "cyber_city"
  | "editorial_studio"
  | "fantasy_realm"
  | "traditional_jp"
  | "winter_alpine"
  | "portrait_glamour"
  | "action_dynamic"
  | "cozy_indoors"
  | "architectural_vista"
  | "sunset_coastal"
  | "dark_gothic"
  | "painterly_fineart"
  | "sci_fi_mecha";

export interface VocabEntry {
  tag: string;
  category: IntelTagCategory;
  /** Natural-language / alternate spellings for semantic retrieval */
  synonyms?: string[];
  /** Concept clusters this tag belongs to */
  clusters?: ConceptCluster[];
  /** Strongly co-occurring canonical tags */
  neighbors?: string[];
  /** Optional architecture bias: tags preferred for booru vs natural-language models */
  syntax?: "both" | "booru" | "natural";
  /** Relative popularity prior (0.1..1.0) */
  weight?: number;
}

const e = (
  tag: string,
  category: IntelTagCategory,
  extra?: Partial<Omit<VocabEntry, "tag" | "category">>
): VocabEntry => ({
  tag,
  category,
  syntax: "both",
  weight: 0.7,
  ...extra,
});

export const VERIFIED_TAG_VOCABULARY: VocabEntry[] = [
  // ==================== CHARACTER ====================
  e("1girl", "character", { synonyms: ["girl", "anime girl", "woman", "female"], weight: 1.0, neighbors: ["solo", "looking at viewer"] }),
  e("1boy", "character", { synonyms: ["boy", "anime boy", "man", "male"], weight: 0.95, neighbors: ["solo"] }),
  e("1woman", "character", { synonyms: ["mature woman", "lady"], weight: 0.9 }),
  e("1man", "character", { synonyms: ["gentleman", "adult man"], weight: 0.85 }),
  e("solo", "character", { synonyms: ["alone", "single subject"], weight: 0.95, neighbors: ["1girl", "1boy"] }),
  e("2girls", "character", { synonyms: ["two girls", "duo", "pair of girls"], weight: 0.8 }),
  e("2boys", "character", { synonyms: ["two boys"], weight: 0.7 }),
  e("couple", "character", { synonyms: ["lovers", "pair"], weight: 0.78, neighbors: ["1boy", "1girl", "holding hands"] }),
  e("multiple girls", "character", { synonyms: ["group of girls"], weight: 0.65 }),
  e("long hair", "character", { synonyms: ["flowing hair"], weight: 0.92, neighbors: ["wind", "floating hair"] }),
  e("very long hair", "character", { synonyms: ["waist-length hair", "extra long hair"], weight: 0.8 }),
  e("medium hair", "character", { synonyms: ["shoulder-length hair"], weight: 0.8 }),
  e("short hair", "character", { synonyms: ["cropped hair", "pixie cut"], weight: 0.86 }),
  e("bob cut", "character", { synonyms: ["bob hair"], weight: 0.78 }),
  e("ponytail", "character", { synonyms: ["tied hair"], weight: 0.84 }),
  e("high ponytail", "character", { synonyms: ["tall ponytail"], weight: 0.74, clusters: ["action_dynamic"] }),
  e("twintails", "character", { synonyms: ["twin tails", "pigtails"], weight: 0.8 }),
  e("braid", "character", { synonyms: ["braided hair", "plait"], weight: 0.78 }),
  e("floating hair", "character", { synonyms: ["windswept hair", "drifting hair"], clusters: ["action_dynamic", "fantasy_realm"], neighbors: ["wind", "dynamic pose"] }),
  e("messy hair", "character", { synonyms: ["tousled hair", "unkempt hair"], clusters: ["rain_noir", "cozy_indoors"] }),
  e("wavy hair", "character", { synonyms: ["soft curls"], clusters: ["portrait_glamour"] }),
  e("bangs", "character", { synonyms: ["fringe"], weight: 0.82 }),
  e("hair over one eye", "character", { synonyms: ["covered eye"], clusters: ["dark_gothic", "rain_noir"] }),
  e("black hair", "character", { weight: 0.9 }),
  e("blonde hair", "character", { synonyms: ["blonde", "golden hair"], weight: 0.9 }),
  e("brown hair", "character", { synonyms: ["brunette"], weight: 0.88 }),
  e("red hair", "character", { synonyms: ["red-haired", "crimson hair", "auburn hair"], weight: 0.86 }),
  e("blue hair", "character", { weight: 0.82 }),
  e("white hair", "character", { synonyms: ["ivory hair"], weight: 0.84, clusters: ["fantasy_realm", "winter_alpine"] }),
  e("silver hair", "character", { synonyms: ["platinum hair"], weight: 0.85, clusters: ["fantasy_realm", "dark_gothic"] }),
  e("pink hair", "character", { weight: 0.78 }),
  e("purple hair", "character", { synonyms: ["violet hair"], weight: 0.76 }),
  e("green hair", "character", { synonyms: ["emerald hair"], weight: 0.74 }),
  e("blue eyes", "character", { weight: 0.88 }),
  e("red eyes", "character", { synonyms: ["crimson eyes"], clusters: ["dark_gothic"], weight: 0.84 }),
  e("green eyes", "character", { synonyms: ["emerald eyes"], weight: 0.82 }),
  e("amber eyes", "character", { synonyms: ["golden eyes", "yellow eyes"], weight: 0.84 }),
  e("purple eyes", "character", { synonyms: ["violet eyes"], weight: 0.78 }),
  e("brown eyes", "character", { weight: 0.82 }),
  e("heterochromia", "character", { synonyms: ["mismatched eyes"], weight: 0.72 }),
  e("expressive eyes", "character", { synonyms: ["detailed eyes", "luminous eyes"], neighbors: ["catchlight", "close-up"] }),
  e("looking at viewer", "character", { synonyms: ["eye contact", "looking at camera"], weight: 0.92 }),
  e("looking away", "character", { synonyms: ["averted gaze", "candid gaze"], weight: 0.84, clusters: ["rain_noir", "portrait_glamour"] }),
  e("looking back", "character", { synonyms: ["over the shoulder"], clusters: ["action_dynamic", "sunset_coastal"] }),
  e("gentle smile", "character", { synonyms: ["soft smile", "warm smile"], clusters: ["sunlit_garden", "cozy_indoors"] }),
  e("smile", "character", { synonyms: ["smiling"], weight: 0.88 }),
  e("serious", "character", { synonyms: ["stoic", "focused expression"], clusters: ["rain_noir", "action_dynamic", "dark_gothic"] }),
  e("melancholic", "character", { synonyms: ["wistful", "pensive expression"], clusters: ["rain_noir", "winter_alpine"] }),
  e("blush", "character", { synonyms: ["blushing"], weight: 0.8 }),
  e("wink", "character", { weight: 0.72 }),
  e("freckles", "character", { clusters: ["portrait_glamour", "sunlit_garden"] }),
  e("pointy ears", "character", { synonyms: ["elf ears"], clusters: ["fantasy_realm"], neighbors: ["fantasy", "magic"] }),
  e("glasses", "character", { synonyms: ["eyeglasses", "spectacles"], clusters: ["cozy_indoors", "editorial_studio"] }),
  e("sunglasses", "character", { clusters: ["cyber_city", "sunset_coastal", "editorial_studio"] }),

  // ==================== CLOTHING ====================
  e("white dress", "clothing", { clusters: ["sunlit_garden", "sunset_coastal"], neighbors: ["lace", "flowing fabric"] }),
  e("black dress", "clothing", { clusters: ["dark_gothic", "editorial_studio", "portrait_glamour"] }),
  e("red dress", "clothing", { clusters: ["portrait_glamour", "dark_gothic"] }),
  e("sundress", "clothing", { synonyms: ["summer dress"], clusters: ["sunlit_garden", "sunset_coastal"] }),
  e("dress", "clothing", { weight: 0.88 }),
  e("kimono", "clothing", { clusters: ["traditional_jp"], neighbors: ["obi", "japanese garden", "cherry blossoms"] }),
  e("yukata", "clothing", { clusters: ["traditional_jp"], neighbors: ["obi", "lanterns", "summer festival"] }),
  e("obi", "clothing", { clusters: ["traditional_jp"], neighbors: ["kimono", "yukata"] }),
  e("school uniform", "clothing", { synonyms: ["uniform"], weight: 0.85, neighbors: ["pleated skirt", "classroom"] }),
  e("sailor suit", "clothing", { synonyms: ["serafuku"], weight: 0.78 }),
  e("pleated skirt", "clothing", { weight: 0.8 }),
  e("coat", "clothing", { synonyms: ["overcoat", "wool coat"], clusters: ["rain_noir", "winter_alpine"], neighbors: ["scarf", "rain"] }),
  e("trench coat", "clothing", { clusters: ["rain_noir", "cyber_city"], neighbors: ["wet pavement", "umbrella", "neon lights"] }),
  e("leather jacket", "clothing", { clusters: ["cyber_city", "action_dynamic"], neighbors: ["motorcycle", "neon lights"] }),
  e("techwear", "clothing", { synonyms: ["cyberpunk outfit", "tactical streetwear"], clusters: ["cyber_city", "sci_fi_mecha"], neighbors: ["neon lights", "hologram"] }),
  e("armor", "clothing", { synonyms: ["plate armor", "knight armor"], clusters: ["fantasy_realm", "action_dynamic"], neighbors: ["sword", "cape", "battlefield"] }),
  e("cape", "clothing", { synonyms: ["cloak", "mantle"], clusters: ["fantasy_realm", "dark_gothic"], neighbors: ["wind", "flowing fabric"] }),
  e("hoodie", "clothing", { clusters: ["cozy_indoors", "cyber_city"] }),
  e("sweater", "clothing", { synonyms: ["knit sweater"], clusters: ["cozy_indoors", "winter_alpine"], neighbors: ["warm lighting", "coffee"] }),
  e("scarf", "clothing", { clusters: ["winter_alpine", "rain_noir"], neighbors: ["snow", "coat"] }),
  e("suit", "clothing", { synonyms: ["tailored suit", "formal wear"], clusters: ["editorial_studio", "rain_noir"] }),
  e("corset", "clothing", { clusters: ["dark_gothic", "fantasy_realm"] }),
  e("gothic lolita", "clothing", { clusters: ["dark_gothic"], neighbors: ["lace", "frills", "cathedral"] }),
  e("ribbon", "clothing", { weight: 0.78 }),
  e("lace trim", "clothing", { synonyms: ["lace", "frills"], clusters: ["dark_gothic", "sunlit_garden"] }),
  e("gloves", "clothing", { weight: 0.74 }),
  e("boots", "clothing", { weight: 0.78 }),
  e("thighhighs", "clothing", { synonyms: ["thigh highs"], weight: 0.78 }),
  e("hijab", "clothing", { weight: 0.75 }),
  e("flowing fabric", "clothing", { synonyms: ["billowing cloth"], clusters: ["fantasy_realm", "action_dynamic", "sunset_coastal"], neighbors: ["wind", "dynamic pose"] }),

  // ==================== ACTION & POSE ====================
  e("standing", "action", { weight: 0.85 }),
  e("sitting", "action", { weight: 0.84 }),
  e("walking", "action", { weight: 0.8 }),
  e("running", "action", { clusters: ["action_dynamic"], neighbors: ["motion blur", "wind"] }),
  e("leaning against wall", "action", { clusters: ["rain_noir", "cyber_city", "editorial_studio"] }),
  e("leaning on railing", "action", { clusters: ["sunset_coastal", "cyber_city"] }),
  e("dynamic pose", "action", { synonyms: ["action pose"], clusters: ["action_dynamic"], neighbors: ["dynamic angle", "motion blur", "floating hair"] }),
  e("contrapposto", "action", { clusters: ["editorial_studio", "portrait_glamour"] }),
  e("holding umbrella", "action", { synonyms: ["umbrella"], clusters: ["rain_noir", "traditional_jp"], neighbors: ["rain", "wet pavement", "reflection"] }),
  e("holding sword", "action", { synonyms: ["katana", "sword"], clusters: ["fantasy_realm", "action_dynamic", "traditional_jp"], neighbors: ["sparks", "cape"] }),
  e("holding cup", "action", { synonyms: ["coffee cup", "tea cup"], clusters: ["cozy_indoors"], neighbors: ["cafe", "steam", "warm lighting"] }),
  e("holding flowers", "action", { synonyms: ["bouquet"], clusters: ["sunlit_garden", "portrait_glamour"] }),
  e("holding hands", "action", { neighbors: ["couple"] }),
  e("casting spell", "action", { synonyms: ["magic circle", "glowing runes"], clusters: ["fantasy_realm"], neighbors: ["glowing particles", "dramatic lighting"] }),
  e("wind", "action", { synonyms: ["breeze", "gust"], clusters: ["sunset_coastal", "action_dynamic", "fantasy_realm"], neighbors: ["floating hair", "flowing fabric"] }),

  // ==================== ENVIRONMENT ====================
  e("garden", "environment", { synonyms: ["flower garden", "botanical garden"], clusters: ["sunlit_garden"], neighbors: ["flowers", "sunbeams", "dappled sunlight"] }),
  e("flowers", "environment", { synonyms: ["blossoms", "petals"], clusters: ["sunlit_garden"], neighbors: ["falling petals", "botanical"] }),
  e("cherry blossoms", "environment", { synonyms: ["sakura"], clusters: ["traditional_jp", "sunlit_garden"], neighbors: ["falling petals", "kimono", "spring"] }),
  e("falling petals", "environment", { clusters: ["traditional_jp", "sunlit_garden"], neighbors: ["cherry blossoms", "wind"] }),
  e("rain", "environment", { synonyms: ["rainy", "rainy day", "downpour"], clusters: ["rain_noir"], neighbors: ["wet pavement", "puddle", "reflection", "umbrella", "overcast"] }),
  e("wet pavement", "environment", { synonyms: ["wet street", "rain-slicked asphalt"], clusters: ["rain_noir", "cyber_city"], neighbors: ["puddle", "reflection", "neon lights"] }),
  e("puddle", "environment", { synonyms: ["puddles"], clusters: ["rain_noir"], neighbors: ["reflection", "rain"] }),
  e("reflection", "environment", { synonyms: ["reflections", "mirror water"], clusters: ["rain_noir", "cyber_city", "sunset_coastal"], neighbors: ["wet pavement", "puddle"] }),
  e("cityscape", "environment", { synonyms: ["city", "skyline", "urban"], clusters: ["cyber_city", "architectural_vista"], neighbors: ["skyscraper", "street"] }),
  e("neon lights", "environment", { synonyms: ["neon", "neon signs", "glowing signs"], clusters: ["cyber_city", "rain_noir"], neighbors: ["night", "wet pavement", "cyberpunk"] }),
  e("alleyway", "environment", { synonyms: ["back alley", "narrow street"], clusters: ["rain_noir", "cyber_city"], neighbors: ["neon lights", "wet pavement", "steam"] }),
  e("street", "environment", { synonyms: ["sidewalk", "crosswalk"], clusters: ["rain_noir", "cyber_city", "traditional_jp"] }),
  e("rooftop", "environment", { clusters: ["cyber_city", "sunset_coastal", "architectural_vista"], neighbors: ["skyline", "sunset", "wind"] }),
  e("forest", "environment", { synonyms: ["woods", "woodland"], clusters: ["fantasy_realm", "sunlit_garden"], neighbors: ["dappled sunlight", "moss", "mist"] }),
  e("ancient ruins", "environment", { synonyms: ["ruins", "ruined temple", "stone arches"], clusters: ["fantasy_realm", "architectural_vista"], neighbors: ["moss", "mist", "sunbeams"] }),
  e("cathedral", "environment", { synonyms: ["gothic church", "stained glass"], clusters: ["dark_gothic", "architectural_vista"], neighbors: ["sunbeams", "candlelight", "volumetric lighting"] }),
  e("castle", "environment", { clusters: ["fantasy_realm", "dark_gothic"], neighbors: ["mist", "dramatic sky"] }),
  e("japanese garden", "environment", { clusters: ["traditional_jp"], neighbors: ["lanterns", "koi pond", "cherry blossoms", "stone path"] }),
  e("shrine", "environment", { synonyms: ["torii", "temple"], clusters: ["traditional_jp"], neighbors: ["lanterns", "incense", "autumn leaves"] }),
  e("lanterns", "environment", { synonyms: ["paper lanterns"], clusters: ["traditional_jp", "fantasy_realm"], neighbors: ["warm lighting", "night"] }),
  e("beach", "environment", { synonyms: ["shore", "coast", "ocean"], clusters: ["sunset_coastal"], neighbors: ["waves", "sunset", "horizon"] }),
  e("cliffside", "environment", { synonyms: ["cliff"], clusters: ["sunset_coastal", "architectural_vista"], neighbors: ["ocean", "wind", "wide shot"] }),
  e("snow", "environment", { synonyms: ["snowfall", "snowy"], clusters: ["winter_alpine"], neighbors: ["frost", "breath vapor", "cold blue light", "scarf"] }),
  e("mountains", "environment", { synonyms: ["alpine", "peaks"], clusters: ["winter_alpine", "architectural_vista"], neighbors: ["mist", "wide shot"] }),
  e("cafe", "environment", { synonyms: ["coffee shop", "bistro"], clusters: ["cozy_indoors"], neighbors: ["warm lighting", "window light", "coffee"] }),
  e("library", "environment", { synonyms: ["bookshelves", "study"], clusters: ["cozy_indoors", "dark_gothic"], neighbors: ["warm lighting", "dust motes", "window light"] }),
  e("bedroom", "environment", { clusters: ["cozy_indoors"], neighbors: ["window light", "curtains", "soft lighting"] }),
  e("classroom", "environment", { clusters: ["cozy_indoors", "sunlit_garden"], neighbors: ["window light", "curtains", "afternoon light"] }),
  e("couch", "environment", { synonyms: ["sofa"], clusters: ["cozy_indoors"] }),
  e("indoors", "environment", { synonyms: ["interior", "room"], weight: 0.85 }),
  e("outdoors", "environment", { synonyms: ["exterior", "outside"], weight: 0.86 }),
  e("starry sky", "environment", { synonyms: ["stars", "milky way", "night sky"], clusters: ["fantasy_realm", "winter_alpine"], neighbors: ["night", "moonlight"] }),
  e("moonlight", "environment", { synonyms: ["full moon", "moon"], clusters: ["dark_gothic", "fantasy_realm", "rain_noir"], neighbors: ["night", "rim light"] }),
  e("sunset", "environment", { synonyms: ["golden hour", "dusk"], clusters: ["sunset_coastal", "architectural_vista"], neighbors: ["warm lighting", "long shadows", "orange sky"] }),
  e("twilight", "environment", { synonyms: ["blue hour", "dusk"], clusters: ["rain_noir", "cyber_city", "architectural_vista"], neighbors: ["cool ambient light", "cityscape"] }),
  e("night", "environment", { synonyms: ["midnight", "nocturnal"], clusters: ["rain_noir", "cyber_city", "dark_gothic"], weight: 0.9 }),
  e("day", "environment", { synonyms: ["daytime", "bright day"], clusters: ["sunlit_garden"], weight: 0.85 }),
  e("clear sky", "environment", { synonyms: ["blue sky", "sunny sky"], clusters: ["sunlit_garden", "sunset_coastal"] }),
  e("overcast", "environment", { synonyms: ["cloudy sky", "overcast sky"], clusters: ["rain_noir", "winter_alpine"] }),
  e("mist", "environment", { synonyms: ["fog", "haze", "atmospheric mist"], clusters: ["fantasy_realm", "winter_alpine", "rain_noir", "dark_gothic"], neighbors: ["volumetric lighting", "depth"] }),
  e("steam", "environment", { clusters: ["cozy_indoors", "rain_noir", "cyber_city"] }),
  e("dust motes", "environment", { clusters: ["cozy_indoors", "fantasy_realm", "dark_gothic"], neighbors: ["sunbeams", "window light"] }),
  e("glowing particles", "environment", { synonyms: ["embers", "fireflies", "sparkles"], clusters: ["fantasy_realm", "cyber_city", "action_dynamic"] }),
  e("simple background", "environment", { synonyms: ["clean backdrop", "minimal background"], clusters: ["editorial_studio"] }),
  e("detailed background", "environment", { synonyms: ["rich background", "intricate background"], clusters: ["architectural_vista", "fantasy_realm"] }),
  e("studio backdrop", "environment", { synonyms: ["seamless backdrop"], clusters: ["editorial_studio", "portrait_glamour"], neighbors: ["softbox lighting", "rim light"] }),
  e("starship bridge", "environment", { synonyms: ["spaceship interior", "cockpit"], clusters: ["sci_fi_mecha"], neighbors: ["hologram", "rim light"] }),
  e("hologram", "environment", { synonyms: ["holographic UI", "holo display"], clusters: ["cyber_city", "sci_fi_mecha"] }),

  // ==================== LIGHTING ====================
  e("cinematic lighting", "lighting", { synonyms: ["filmic lighting"], weight: 0.92 }),
  e("dramatic lighting", "lighting", { clusters: ["dark_gothic", "action_dynamic", "rain_noir"], neighbors: ["chiaroscuro", "rim light"] }),
  e("chiaroscuro", "lighting", { synonyms: ["high contrast shadow"], clusters: ["dark_gothic", "editorial_studio", "painterly_fineart"] }),
  e("soft lighting", "lighting", { synonyms: ["diffused light"], clusters: ["sunlit_garden", "cozy_indoors", "portrait_glamour"] }),
  e("softbox lighting", "lighting", { synonyms: ["studio lighting", "key light"], clusters: ["editorial_studio", "portrait_glamour"] }),
  e("rim light", "lighting", { synonyms: ["rim illumination", "edge light"], clusters: ["cyber_city", "action_dynamic", "editorial_studio"], weight: 0.9 }),
  e("backlighting", "lighting", { synonyms: ["backlit", "contre-jour"], clusters: ["sunset_coastal", "sunlit_garden", "fantasy_realm"] }),
  e("volumetric lighting", "lighting", { synonyms: ["god rays", "light shafts"], clusters: ["fantasy_realm", "dark_gothic", "architectural_vista"], neighbors: ["sunbeams", "mist"] }),
  e("sunbeams", "lighting", { synonyms: ["crepuscular rays", "sun rays"], clusters: ["sunlit_garden", "fantasy_realm", "cozy_indoors"] }),
  e("dappled sunlight", "lighting", { synonyms: ["filtered sunlight"], clusters: ["sunlit_garden"], neighbors: ["trees", "garden", "leaves"] }),
  e("golden hour lighting", "lighting", { synonyms: ["warm sunset light"], clusters: ["sunset_coastal", "sunlit_garden"], neighbors: ["sunset", "long shadows"] }),
  e("blue hour lighting", "lighting", { synonyms: ["cool ambient light", "cold blue light"], clusters: ["rain_noir", "winter_alpine", "sunset_coastal"] }),
  e("warm lighting", "lighting", { synonyms: ["tungsten glow", "amber light"], clusters: ["cozy_indoors", "traditional_jp"], neighbors: ["lanterns", "cafe"] }),
  e("neon reflections", "lighting", { synonyms: ["cyberpunk glow"], clusters: ["cyber_city", "rain_noir"], neighbors: ["neon lights", "wet pavement"] }),
  e("candlelight", "lighting", { clusters: ["dark_gothic", "cozy_indoors"] }),
  e("subsurface scattering", "lighting", { synonyms: ["skin glow", "translucent light"], clusters: ["portrait_glamour", "sunlit_garden"], syntax: "natural" }),
  e("window light", "lighting", { clusters: ["cozy_indoors", "portrait_glamour"] }),
  e("atmospheric lighting", "lighting", { clusters: ["rain_noir", "fantasy_realm", "architectural_vista"] }),
  e("catchlight", "lighting", { synonyms: ["eye reflections"], clusters: ["portrait_glamour"], neighbors: ["expressive eyes", "close-up"] }),
  e("sunlight", "lighting", { clusters: ["sunlit_garden"], weight: 0.85 }),

  // ==================== CAMERA & COMPOSITION ====================
  e("portrait", "camera", { synonyms: ["head and shoulders"], clusters: ["portrait_glamour", "editorial_studio"], weight: 0.9 }),
  e("close-up", "camera", { synonyms: ["close up", "macro face"], clusters: ["portrait_glamour"], neighbors: ["expressive eyes", "shallow depth of field"] }),
  e("upper body", "camera", { synonyms: ["waist up", "bust shot"], weight: 0.86 }),
  e("cowboy shot", "camera", { synonyms: ["thigh up", "three-quarter shot"], weight: 0.8 }),
  e("full body", "camera", { synonyms: ["full length", "head to toe"], weight: 0.88 }),
  e("wide shot", "camera", { synonyms: ["establishing shot", "environmental shot"], clusters: ["architectural_vista", "fantasy_realm", "sunset_coastal"] }),
  e("low angle", "camera", { synonyms: ["from below", "heroic angle"], clusters: ["action_dynamic", "architectural_vista"] }),
  e("high angle", "camera", { synonyms: ["from above", "bird's eye"], weight: 0.78 }),
  e("dutch angle", "camera", { synonyms: ["tilted frame"], clusters: ["action_dynamic", "cyber_city", "rain_noir"] }),
  e("dynamic angle", "camera", { clusters: ["action_dynamic"], neighbors: ["dynamic pose", "foreshortening"] }),
  e("from behind", "camera", { synonyms: ["back view"], clusters: ["sunset_coastal", "architectural_vista"] }),
  e("profile", "camera", { synonyms: ["from side", "side view"], clusters: ["portrait_glamour", "editorial_studio"] }),
  e("depth of field", "camera", { synonyms: ["dof", "shallow depth of field"], weight: 0.9 }),
  e("bokeh", "camera", { synonyms: ["blurred highlights"], clusters: ["rain_noir", "cyber_city", "portrait_glamour"] }),
  e("blurry background", "camera", { synonyms: ["soft background"], weight: 0.82 }),
  e("85mm lens", "camera", { synonyms: ["85mm", "portrait lens"], clusters: ["editorial_studio", "portrait_glamour"], syntax: "natural" }),
  e("35mm lens", "camera", { synonyms: ["35mm", "street lens"], clusters: ["rain_noir", "cyber_city", "sunset_coastal"], syntax: "natural" }),
  e("24mm wide angle", "camera", { synonyms: ["wide angle lens"], clusters: ["architectural_vista"], syntax: "natural" }),
  e("anamorphic lens flare", "camera", { synonyms: ["lens flare"], clusters: ["cyber_city", "sci_fi_mecha", "sunset_coastal"] }),
  e("film grain", "camera", { synonyms: ["35mm film grain", "analog grain"], clusters: ["rain_noir", "editorial_studio", "sunset_coastal"] }),
  e("motion blur", "camera", { clusters: ["action_dynamic", "cyber_city"] }),
  e("rule of thirds", "composition", { clusters: ["architectural_vista", "sunset_coastal", "editorial_studio"] }),
  e("leading lines", "composition", { clusters: ["architectural_vista", "cyber_city", "rain_noir"] }),
  e("negative space", "composition", { clusters: ["editorial_studio", "winter_alpine"] }),
  e("symmetrical composition", "composition", { synonyms: ["symmetry"], clusters: ["architectural_vista", "dark_gothic"] }),
  e("atmospheric perspective", "composition", { clusters: ["architectural_vista", "fantasy_realm", "winter_alpine"] }),
  e("foreshortening", "composition", { clusters: ["action_dynamic"] }),

  // ==================== STYLE & MEDIUM ====================
  e("anime", "style", { syntax: "booru", weight: 0.92 }),
  e("clean linework", "style", { synonyms: ["crisp lineart", "clean lines"], clusters: ["traditional_jp"], syntax: "both" }),
  e("cel shading", "style", { synonyms: ["anime shading"], syntax: "both" }),
  e("painterly", "style", { synonyms: ["oil painting", "brushwork"], clusters: ["painterly_fineart", "fantasy_realm"] }),
  e("watercolor", "style", { synonyms: ["watercolour", "soft wash"], clusters: ["painterly_fineart", "sunlit_garden"] }),
  e("ink wash", "style", { synonyms: ["sumi-e"], clusters: ["traditional_jp", "painterly_fineart"] }),
  e("concept art", "style", { clusters: ["fantasy_realm", "sci_fi_mecha", "architectural_vista"] }),
  e("editorial photography", "style", { synonyms: ["fashion editorial", "magazine shot"], clusters: ["editorial_studio", "portrait_glamour"], syntax: "natural" }),
  e("photorealistic", "style", { synonyms: ["realistic", "lifelike"], clusters: ["editorial_studio"], syntax: "natural" }),
  e("monochrome", "style", { synonyms: ["black and white", "grayscale"], clusters: ["rain_noir", "editorial_studio"] }),
  e("vibrant colors", "style", { synonyms: ["colorful", "rich saturation"], clusters: ["cyber_city", "sunlit_garden"] }),
  e("muted palette", "style", { synonyms: ["desaturated tones", "earthy tones"], clusters: ["rain_noir", "winter_alpine"] }),
  e("teal and orange", "style", { clusters: ["cyber_city", "action_dynamic"] }),
  e("cyberpunk", "style", { clusters: ["cyber_city"], neighbors: ["neon lights", "techwear", "rain"] }),
  e("fantasy", "style", { clusters: ["fantasy_realm"] }),
  e("gothic", "style", { clusters: ["dark_gothic"] }),
  e("minimalist", "style", { clusters: ["editorial_studio", "architectural_vista"] }),
  e("retro anime", "style", { synonyms: ["90s anime", "vintage cel"], clusters: ["rain_noir", "cyber_city"] }),

  // ==================== MOOD ====================
  e("melancholic mood", "mood", { clusters: ["rain_noir", "winter_alpine"] }),
  e("serene", "mood", { synonyms: ["calm", "peaceful"], clusters: ["sunlit_garden", "traditional_jp", "cozy_indoors"] }),
  e("mysterious", "mood", { synonyms: ["enigmatic"], clusters: ["dark_gothic", "fantasy_realm", "rain_noir"] }),
  e("cozy atmosphere", "mood", { synonyms: ["intimate", "warm mood"], clusters: ["cozy_indoors"] }),
  e("epic scale", "mood", { synonyms: ["grandiose", "monumental"], clusters: ["architectural_vista", "fantasy_realm", "sci_fi_mecha"] }),
  e("tense atmosphere", "mood", { clusters: ["action_dynamic", "rain_noir", "dark_gothic"] }),
  e("dreamy", "mood", { synonyms: ["ethereal", "nostalgic"], clusters: ["sunlit_garden", "sunset_coastal", "painterly_fineart"] }),

  // ==================== QUALITY (Architecture-gated) ====================
  e("masterpiece", "quality", { syntax: "booru", weight: 0.9 }),
  e("best quality", "quality", { syntax: "booru", weight: 0.9 }),
  e("high quality", "quality", { syntax: "booru", weight: 0.85 }),
  e("very aesthetic", "quality", { syntax: "booru", weight: 0.85 }),
  e("absurdres", "quality", { syntax: "booru", weight: 0.82 }),
  e("highres", "quality", { syntax: "booru", weight: 0.82 }),
  e("sharp focus", "quality", { syntax: "both", weight: 0.85 }),
  e("intricate details", "quality", { syntax: "both", weight: 0.84 }),
  e("extremely detailed", "quality", { syntax: "booru", weight: 0.8 }),
  e("score_9", "quality", { syntax: "booru", weight: 0.78 }),
  e("score_8_up", "quality", { syntax: "booru", weight: 0.78 }),
  e("score_7_up", "quality", { syntax: "booru", weight: 0.75 }),
  e("score_7", "quality", { syntax: "booru", weight: 0.72 }),
  e("source_anime", "quality", { syntax: "booru", weight: 0.76 }),
  e("rating_safe", "quality", { syntax: "booru", weight: 0.74 }),
  e("natural skin texture", "quality", { syntax: "natural", clusters: ["editorial_studio", "portrait_glamour"] }),
  e("high dynamic range", "quality", { syntax: "natural", clusters: ["architectural_vista", "sunset_coastal"] }),

  // Balanced cross-domain expansion: sci-fi, painterly, textures, materials, optics, botanical, minimalist
  e("brushed metal", "style", { syntax: "natural", clusters: ["sci_fi_mecha", "editorial_studio"], synonyms: ["anodized aluminum", "titanium"] }),
  e("weathered concrete", "environment", { syntax: "natural", clusters: ["architectural_vista", "dark_gothic"], synonyms: ["brutalist concrete", "raw concrete"] }),
  e("brutalist architecture", "environment", { syntax: "natural", clusters: ["architectural_vista"], synonyms: ["brutalism", "monolithic concrete"] }),
  e("oxidized copper", "style", { syntax: "natural", clusters: ["fantasy_realm", "architectural_vista"], synonyms: ["verdigris", "patina"] }),
  e("porcelain texture", "style", { syntax: "natural", clusters: ["editorial_studio", "painterly_fineart"], synonyms: ["ceramic glaze", "bisque porcelain"] }),
  e("botanical specimen", "environment", { syntax: "natural", clusters: ["sunlit_garden", "painterly_fineart"], synonyms: ["herbarium", "pressed leaves"] }),
  e("macro photography", "camera", { syntax: "natural", clusters: ["sunlit_garden", "editorial_studio"], synonyms: ["extreme close-up", "macro lens"] }),
  e("50mm lens", "camera", { syntax: "natural", clusters: ["editorial_studio", "portrait_glamour", "cozy_indoors"] }),
  e("tilt-shift lens", "camera", { syntax: "natural", clusters: ["architectural_vista", "cyber_city"] }),
  e("shallow depth of field", "camera", { syntax: "natural", clusters: ["portrait_glamour", "cozy_indoors", "editorial_studio"], weight: 0.85 }),
  e("overhead flat lay", "composition", { syntax: "natural", clusters: ["cozy_indoors", "editorial_studio"], synonyms: ["top-down view", "flatlay"] }),
  e("industrial machinery", "environment", { syntax: "natural", clusters: ["sci_fi_mecha"], synonyms: ["hydraulic pipes", "turbine"] }),
  e("carbon fiber", "style", { syntax: "natural", clusters: ["sci_fi_mecha", "action_dynamic"] }),
  e("atmospheric haze", "lighting", { syntax: "natural", clusters: ["architectural_vista", "winter_alpine", "sci_fi_mecha"], synonyms: ["aerial haze", "distant mist"] }),
  e("hard directional light", "lighting", { syntax: "natural", clusters: ["editorial_studio", "architectural_vista", "dark_gothic"], synonyms: ["raking light", "harsh shadow"] }),
  e("overcast diffused light", "lighting", { syntax: "natural", clusters: ["winter_alpine", "rain_noir", "editorial_studio"], synonyms: ["flat soft light"] }),
  e("bioluminescent", "lighting", { syntax: "natural", clusters: ["fantasy_realm", "sci_fi_mecha"], synonyms: ["phosphorescent", "organic glow"] }),
  e("gouache painting", "style", { syntax: "natural", clusters: ["painterly_fineart"], synonyms: ["opaque watercolor"] }),
  e("impasto brushwork", "style", { syntax: "natural", clusters: ["painterly_fineart"], synonyms: ["thick oil paint", "palette knife"] }),
  e("linocut print", "style", { syntax: "natural", clusters: ["painterly_fineart"], synonyms: ["woodcut", "relief print"] }),
  e("oil painting", "style", { syntax: "natural", clusters: ["painterly_fineart", "dark_gothic"], synonyms: ["classical oil", "canvas texture"] }),
  e("desert dunes", "environment", { syntax: "natural", clusters: ["sunset_coastal", "architectural_vista"], synonyms: ["arid sand", "sahara"] }),
  e("underwater caustics", "lighting", { syntax: "natural", clusters: ["fantasy_realm", "sunset_coastal"], synonyms: ["light ripples", "submerged"] }),
  e("storm clouds", "environment", { syntax: "natural", clusters: ["architectural_vista", "winter_alpine", "action_dynamic"], synonyms: ["cumulonimbus", "thunderhead"] }),
  e("steam rising", "environment", { syntax: "natural", clusters: ["cozy_indoors", "sci_fi_mecha", "rain_noir"], synonyms: ["rising vapor", "hot steam"] }),
  e("minimalist composition", "composition", { syntax: "natural", clusters: ["editorial_studio", "architectural_vista", "painterly_fineart"], synonyms: ["sparse framing"] }),
  e("high contrast", "mood", { syntax: "natural", clusters: ["dark_gothic", "editorial_studio", "rain_noir"], synonyms: ["stark contrast"] }),
  e("desaturated tones", "mood", { syntax: "natural", clusters: ["winter_alpine", "architectural_vista", "rain_noir"], synonyms: ["bleached palette"] }),
  e("earthy palette", "mood", { syntax: "natural", clusters: ["cozy_indoors", "painterly_fineart", "sunset_coastal"], synonyms: ["ochre and umber", "terracotta tones"] }),
  e("analog film grain", "quality", { syntax: "natural", clusters: ["editorial_studio", "rain_noir", "sunset_coastal"], synonyms: ["35mm film", "kodak grain"] }),
  e("chromatic subtlety", "quality", { syntax: "natural", clusters: ["painterly_fineart", "editorial_studio"] }),
  e("mechanical clockwork", "environment", { syntax: "natural", clusters: ["sci_fi_mecha", "fantasy_realm"], synonyms: ["brass gears", "escapement"] }),
  e("starfield backdrop", "environment", { syntax: "natural", clusters: ["sci_fi_mecha", "winter_alpine"], synonyms: ["deep space", "nebula"] }),
  e("ceramic glaze", "style", { syntax: "natural", clusters: ["cozy_indoors", "editorial_studio"] }),
  e("frosted glass", "style", { syntax: "natural", clusters: ["editorial_studio", "architectural_vista", "winter_alpine"] }),
  e("cracked stone", "environment", { syntax: "natural", clusters: ["dark_gothic", "architectural_vista", "fantasy_realm"] }),
  e("velvet texture", "style", { syntax: "natural", clusters: ["dark_gothic", "editorial_studio"] }),
  e("wood grain", "style", { syntax: "natural", clusters: ["cozy_indoors", "traditional_jp", "painterly_fineart"] }),
];

/** Fast lookup map by lowercase canonical tag and synonym. */
export const VOCAB_BY_TAG = new Map<string, VocabEntry>();
export const SYNONYM_TO_TAG = new Map<string, VocabEntry>();

for (const entry of VERIFIED_TAG_VOCABULARY) {
  const key = entry.tag.toLowerCase();
  VOCAB_BY_TAG.set(key, entry);
  SYNONYM_TO_TAG.set(key, entry);
  if (entry.synonyms) {
    for (const syn of entry.synonyms) {
      const sKey = syn.toLowerCase();
      if (!SYNONYM_TO_TAG.has(sKey)) {
        SYNONYM_TO_TAG.set(sKey, entry);
      }
    }
  }
}

export interface ContradictionRule {
  id: string;
  severity: "error" | "warning";
  label: string;
  groupA: string[];
  groupB: string[];
  explanation: string;
}

export const CONTRADICTION_RULES: ContradictionRule[] = [
  {
    id: "subject-count-solo-multi",
    severity: "error",
    label: "Solo vs multiple subjects",
    groupA: ["solo"],
    groupB: ["2girls", "2boys", "multiple girls", "couple", "group"],
    explanation: "`solo` conflicts with multi-subject tags and can cause merged or missing characters.",
  },
  {
    id: "time-day-night",
    severity: "warning",
    label: "Daytime vs night",
    groupA: ["day", "daytime", "clear sky", "sunlight", "dappled sunlight"],
    groupB: ["night", "midnight", "starry sky", "moonlight"],
    explanation: "Daytime and night lighting tokens compete for global exposure and sky color.",
  },
  {
    id: "setting-indoor-outdoor",
    severity: "warning",
    label: "Indoors vs outdoors",
    groupA: ["indoors", "interior", "bedroom", "classroom", "library"],
    groupB: ["outdoors", "exterior", "beach", "forest", "cityscape", "mountains"],
    explanation: "Mixing explicit indoor and outdoor tags confuses scene framing unless a window is specified.",
  },
  {
    id: "framing-closeup-fullbody",
    severity: "error",
    label: "Close-up vs full body",
    groupA: ["close-up", "close up", "portrait"],
    groupB: ["full body", "full length", "wide shot", "establishing shot"],
    explanation: "Close-up/portrait and full-body/wide framing fight over camera distance.",
  },
  {
    id: "hair-length-short-long",
    severity: "error",
    label: "Short vs long hair",
    groupA: ["short hair", "bob cut", "pixie cut"],
    groupB: ["long hair", "very long hair"],
    explanation: "Short and very long hair descriptions produce inconsistent hair silhouettes.",
  },
  {
    id: "bg-simple-detailed",
    severity: "warning",
    label: "Simple vs detailed background",
    groupA: ["simple background", "minimal background", "studio backdrop"],
    groupB: ["detailed background", "rich background", "intricate background"],
    explanation: "Simple backdrop and detailed background pull composition in opposite directions.",
  },
  {
    id: "color-mono-vibrant",
    severity: "error",
    label: "Monochrome vs vibrant color",
    groupA: ["monochrome", "black and white", "grayscale"],
    groupB: ["vibrant colors", "colorful", "neon lights", "teal and orange"],
    explanation: "Monochrome conflicts with vivid color tags and produces muddy partial desaturation.",
  },
  {
    id: "weather-rain-clear",
    severity: "warning",
    label: "Rain vs clear sky",
    groupA: ["rain", "downpour", "overcast"],
    groupB: ["clear sky", "blue sky", "sunny sky"],
    explanation: "Rain and clear blue sky conflict unless explicitly aiming for a sunshower.",
  },
  {
    id: "gaze-viewer-away",
    severity: "warning",
    label: "Eye contact conflict",
    groupA: ["looking at viewer", "looking at camera"],
    groupB: ["looking away", "averted gaze", "from behind"],
    explanation: "Conflicting gaze directions can distort eyes or head pose.",
  },
  {
    id: "pose-sit-stand",
    severity: "error",
    label: "Conflicting body poses",
    groupA: ["sitting"],
    groupB: ["standing", "running", "walking"],
    explanation: "A single subject cannot simultaneously sit and stand/run.",
  },
];

/** Concept-cluster expansion kits (verified vocabulary only, zero randomness) */
export const CLUSTER_DIRECTIONS: Record<
  ConceptCluster,
  {
    atmospheric: string[];
    cinematic: string[];
    creativeTwist: string[];
  }
> = {
  rain_noir: {
    atmospheric: ["wet pavement", "reflection", "overcast", "mist", "melancholic mood"],
    cinematic: ["35mm lens", "bokeh", "leading lines", "film grain", "blue hour lighting"],
    creativeTwist: ["neon reflections", "dutch angle", "steam", "trench coat"],
  },
  sunlit_garden: {
    atmospheric: ["dappled sunlight", "falling petals", "serene", "warm lighting"],
    cinematic: ["backlighting", "depth of field", "sunbeams", "dreamy"],
    creativeTwist: ["subsurface scattering", "watercolor", "rule of thirds"],
  },
  cyber_city: {
    atmospheric: ["neon lights", "wet pavement", "steam", "hologram"],
    cinematic: ["anamorphic lens flare", "35mm lens", "low angle", "leading lines"],
    creativeTwist: ["teal and orange", "dutch angle", "retro anime", "glowing particles"],
  },
  editorial_studio: {
    atmospheric: ["softbox lighting", "rim light", "studio backdrop", "negative space"],
    cinematic: ["85mm lens", "sharp focus", "chiaroscuro", "rule of thirds"],
    creativeTwist: ["editorial photography", "film grain", "natural skin texture"],
  },
  fantasy_realm: {
    atmospheric: ["mist", "glowing particles", "volumetric lighting", "mysterious"],
    cinematic: ["epic scale", "wide shot", "atmospheric perspective", "low angle"],
    creativeTwist: ["painterly", "backlighting", "dust motes", "floating hair"],
  },
  traditional_jp: {
    atmospheric: ["lanterns", "falling petals", "warm lighting", "serene"],
    cinematic: ["clean linework", "depth of field", "atmospheric perspective"],
    creativeTwist: ["ink wash", "cherry blossoms", "reflection", "moonlight"],
  },
  winter_alpine: {
    atmospheric: ["snow", "mist", "blue hour lighting", "melancholic mood"],
    cinematic: ["wide shot", "atmospheric perspective", "negative space"],
    creativeTwist: ["muted palette", "moonlight", "starry sky", "rim light"],
  },
  portrait_glamour: {
    atmospheric: ["soft lighting", "catchlight", "bokeh", "subsurface scattering"],
    cinematic: ["85mm lens", "depth of field", "rim light", "expressive eyes"],
    creativeTwist: ["film grain", "window light", "chiaroscuro", "dreamy"],
  },
  action_dynamic: {
    atmospheric: ["wind", "floating hair", "glowing particles", "tense atmosphere"],
    cinematic: ["dynamic angle", "foreshortening", "motion blur", "low angle"],
    creativeTwist: ["dutch angle", "teal and orange", "dramatic lighting", "rim light"],
  },
  cozy_indoors: {
    atmospheric: ["warm lighting", "window light", "dust motes", "cozy atmosphere"],
    cinematic: ["soft lighting", "depth of field", "35mm lens"],
    creativeTwist: ["steam", "serene", "film grain", "muted palette"],
  },
  architectural_vista: {
    atmospheric: ["mist", "volumetric lighting", "epic scale", "twilight"],
    cinematic: ["24mm wide angle", "leading lines", "symmetrical composition", "high dynamic range"],
    creativeTwist: ["atmospheric perspective", "blue hour lighting", "minimalist"],
  },
  sunset_coastal: {
    atmospheric: ["golden hour lighting", "wind", "reflection", "dreamy"],
    cinematic: ["backlighting", "35mm lens", "rule of thirds", "anamorphic lens flare"],
    creativeTwist: ["flowing fabric", "from behind", "film grain", "high dynamic range"],
  },
  dark_gothic: {
    atmospheric: ["chiaroscuro", "candlelight", "mist", "mysterious"],
    cinematic: ["dramatic lighting", "symmetrical composition", "volumetric lighting"],
    creativeTwist: ["moonlight", "muted palette", "lace trim", "painterly"],
  },
  painterly_fineart: {
    atmospheric: ["dreamy", "soft lighting", "dust motes", "serene"],
    cinematic: ["rule of thirds", "atmospheric perspective", "negative space"],
    creativeTwist: ["painterly", "watercolor", "muted palette", "chiaroscuro"],
  },
  sci_fi_mecha: {
    atmospheric: ["hologram", "glowing particles", "rim light", "epic scale"],
    cinematic: ["anamorphic lens flare", "low angle", "leading lines"],
    creativeTwist: ["teal and orange", "concept art", "motion blur", "dramatic lighting"],
  },
};
