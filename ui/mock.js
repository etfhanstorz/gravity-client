// Browser-only stand-in for the Rust side, so the UI can be previewed outside
// the app. Inside Gravity, Tauri provides window.__TAURI__ and this does nothing.
if (!window.__TAURI__) {
  const profiles = [
    { id: "survival", name: "Survival", game_version: "26.4", loader: "fabric", loader_version: "0.20.1", last_played: 1765380000, last_world: "New World" },
    { id: "26-2-lunar", name: "26.2 (Lunar)", game_version: "26.2", loader: "fabric", imported_from: "C:/Users/me/.lunarclient/profiles/26.2" },
  ];
  const mods = [
    { file: "sodium-fabric-0.7.jar", enabled: true, id: "sodium", name: "Sodium", version: "0.7.0", description: "Modern rendering engine and client-side optimization mod", authors: ["JellySquid"], size: 1210000 },
    { file: "iris-1.9.jar", enabled: true, id: "iris", name: "Iris", version: "1.9.2", description: "Shaders that work with Sodium", authors: ["coderbot", "IMS"], size: 2900000 },
    { file: "appleskin-fabric-mc26.2-3.0.10.jar", enabled: true, id: "appleskin", name: "AppleSkin", version: "3.0.10", description: "Food and saturation in the HUD", authors: ["squeek502"], size: 98000 },
    { file: "modmenu-15.0.jar", enabled: true, id: "modmenu", name: "Mod Menu", version: "15.0.0", description: "Adds a mod menu to view the list of mods you have installed", authors: ["Prospector"], size: 640000, pending: "disable" },
    { file: "Chunky-Fabric-1.5.3.jar.disabled", enabled: false, id: "chunky", name: "Chunky", version: "1.5.3", description: "Pre-generates chunks, quickly and efficiently", authors: ["pop4959"], size: 410000, pending: null },
    { file: "zoomify-2.14.jar.disabled", enabled: false, id: "zoomify", name: "Zoomify", version: "2.14.2", description: "A zoom mod with infinite customizability", authors: ["isxander"], size: 330000 },
  ];
  const settings = { ms_client_id: "", memory_mb: 4096, jvm_args: "-XX:+UseZGC", show_snapshots: false, after_launch: "keep", play_with_lunar: true, auto_update_mods: true, ai: { url: "http://ai.local/v1/ask", models_url: "http://ai.local:8820/v1/models", model: "gemma4:12b", think: false, max_bytes: 4000, has_token: true }, theme: null, saved_themes: [],
    stream: { port: 7420, https_port: 7443, fps: 60, bitrate_kbps: 10000, max_height: 720, pin: "482913" } };
  const colors = [8703084, 9228018, 15580224, 4361678, 16753920, 6618980];
  const hits = ["Sodium", "Iris Shaders", "Lithium", "Mod Menu", "Distant Horizons", "Zoomify", "Xaero's Minimap", "Entity Culling", "Continuity"].map((t, i) => ({
    project_id: "p" + i, slug: t.toLowerCase(), title: t, description: "A popular Fabric mod for Minecraft 26.4 that does useful things and makes the game feel better to play.",
    icon_url: "", downloads: 1e7 / (i + 1), follows: 40000 / (i + 1), author: "someone", display_categories: ["fabric", ["optimization", "utility", "decoration"][i % 3], "quilt"],
    date_modified: new Date(Date.now() - i * 4 * 864e5).toISOString(), gallery: [], color: colors[i % colors.length] }));
  const PUBLIC = new URLSearchParams(location.search).get("edition") === "public";
  // ?shots hides the update banner and ?page=discover opens a page, for README screenshots.
  const Q = new URLSearchParams(location.search);
  if (Q.has("shots")) { localStorage.setItem("mock-upd", "current"); localStorage.setItem("mock-issues-fixed", "true"); mods.forEach((m) => delete m.pending); }
  if (Q.get("page")) setTimeout(() => document.querySelector(`nav#side [data-page=${Q.get("page")}]`)?.click(), 700);
  const handlers = {
    get_settings: () => ({ ...settings, has_curseforge_key: localStorage.getItem("mock-cf-key") === "1" }),
    set_curseforge_key: () => { localStorage.setItem("mock-cf-key", "1"); return null; },
    // Preview only: made-up CurseForge results (the app asks CurseForge with your key).
    curseforge_search: (a) => {
      const names = { mod: ["Just Enough Items (JEI)", "Create", "Waystones", "Farmer's Delight", "Sophisticated Backpacks", "Xaero's Minimap"],
        modpack: ["All the Mods 10", "Prominence II", "Better MC", "RLCraft Dregora"], shader: ["BSL Shaders", "Complementary Unbound"],
        resourcepack: ["Faithful 32x", "Fresh Animations"], datapack: ["Terralith", "Incendium"] }[a.kind] || [];
      const hits = names.filter((n) => !a.query || n.toLowerCase().includes(a.query.toLowerCase())).map((n, i) => ({
        project_id: String(238222 + i), slug: n.toLowerCase().replace(/\W+/g, "-"), title: n, description: `${n} from CurseForge.`,
        icon_url: null, downloads: 4e8 / (i + 1), follows: 1000 - i * 90, author: "someone", display_categories: ["utility"],
        date_modified: "2026-12-01T00:00:00Z", gallery: [], categories: ["fabric"], versions: ["26.4"] }));
      return { hits, total_hits: hits.length, offset: 0 };
    },
    curseforge_project: (a) => ({ id: a.id, slug: "jei", title: "Just Enough Items (JEI)", description: "View items and recipes.", downloads: 4e8, followers: 1000,
      categories: ["utility"], updated: "2026-12-01T00:00:00Z", gallery: [], page_url: "https://www.curseforge.com/minecraft/mc-mods/jei" }),
    curseforge_installed: () => [],
    curseforge_install: (a) => a.projectId === "238223"
      ? Promise.reject("Create's author only allows downloads from CurseForge itself, so Gravity can't fetch it. Get it on its CurseForge page and put it in the profile's folder.")
      : ({ files: ["jei-26.4-fabric-32.2.0.2.jar"], added: ["mezz_config-26.4-fabric-0.7.3.jar"], note: null }),
    curseforge_modpack_install: () => ({ profile: profiles[0], note: "2 of the pack's files only download from CurseForge itself, so Gravity couldn't get them: OptiFine, Some Mod. Download them on CurseForge and put them in the profile's mods folder." }),
    lunar_sync_status: () => ({ state: "on", lunar: "C:\\Users\\you\\.lunarclient\\profiles\\lunar-basic\\mods" }),
    set_lunar_sync: (a) => ({ status: { state: a.on ? "on" : "off", lunar: "C:\\Users\\you\\.lunarclient\\profiles\\lunar-basic\\mods" }, added: a.on ? ["sodium.jar"] : [] }),
    lunar_sync_all: () => [],
    loader_versions: (a) => a.loader === "fabric" ? { versions: ["0.20.1"], recommended: "0.20.1" } : a.loader === "neoforge" ? { versions: ["26.4.0.16-beta", "26.4.0.12-beta"], recommended: "26.4.0.16-beta" } : { versions: ["67.0.0"], recommended: "67.0.0" },
    news_list: async () => {
      const j = await (await fetch("https://launchercontent.mojang.com/v2/news.json")).json();
      const n = await (await fetch("https://launchercontent.mojang.com/v2/javaPatchNotes.json")).json();
      const img = (i) => i ? "https://launchercontent.mojang.com" + i.url : null;
      return [...j.entries.filter((e) => e.newsType.includes("Java")).map((e) => ({ id: e.id, kind: "news", title: e.title, date: e.date, text: e.text, image: img(e.newsPageImage), link: e.readMoreLink })),
        ...n.entries.sort((a, b) => (a.date < b.date ? 1 : -1)).filter((e, i) => i < 25 || e.type === "release").map((e) => ({ id: e.id, kind: e.type === "release" ? "release" : "snapshot", title: e.title, date: e.date.slice(0, 10), text: e.shortText, image: img(e.image), version: e.version, content_path: e.contentPath }))]
        .sort((a, b) => b.date.localeCompare(a.date));
    },
    news_notes: () => "Today we're shipping a release candidate!\n### Changes\n- Worlds over 5GB can now be uploaded to Realms\n### Fixed bugs\n- MC-123 Something",
    ai_models: () => ["gemma4:12b", "llama3.3:8b", "qwen3:14b"],
    ai_ask: (a) => new Promise((r) => setTimeout(() => r(a.withLog || /crash|error|corrupt/i.test(a.question) ? { text: "Your world is fine. The log shows **BHomes** (`com.bhomes`) crashing while it registers its commands, so the world can't start and Minecraft calls it corrupted. Turn BHomes off on the Mods page and the world will open.", model: "qwen2.5:7b", sources: ["game log (profile 26.4a (Lunar), played in Lunar, 6 min ago)"] } : { text: "**Deep Freeze** (26.4) added:\n- Ice Caves biome\n- The **Frostbite** mob, which throws ice balls\n- Packed Ice Bricks and Snow Bricks\n\nYour profile is on `26.2`, so you'd need to update to try them.", model: "gemma4:12b", sources: ["Minecraft: Java Edition 26.4"] }), 900)),
    lunar_launch_profiles: () => ({ profiles: [{ id: "l1", name: "Minecraft 26", path: "26", kind: "lunar", game_version: "26.1" }, { id: "l2", name: "Lunar Basic", path: "lunar-basic", kind: "modpack", game_version: "26.2" }, { id: "l3", name: "Minecraft 1.21", path: "1.21", kind: "lunar", game_version: "1.21.11" }],
      picks: { survival: "l1", "26-2-lunar": "l2" } }),
    launch_game: () => "Minecraft 26",
    update_profile: () => null, save_settings: () => null, list_profiles: () => profiles,
    list_versions: () => ["26.4", "26.3", "26.2", "26.1.2", "26.1"].map((id) => ({ id, kind: "release" })),
    list_mods: () => mods, game_status: () => ({ running: false, changes_pending: false, launching: false }),
    // Preview only: localStorage "mock-allow" = waiting | approved | signed_in (default).
    list_accounts: () => (localStorage.getItem("mock-allow") || "signed_in") === "signed_in" ? [{ id: "a", name: "Steve", kind: "msa", active: true }] : [],
    allowlist_status: () => ({ state: localStorage.getItem("mock-allow") || "signed_in", since: Date.now() / 1000 - 86400, checked_at: Date.now() / 1000 - 720, name: "Steve", error: null }),
    allowlist_check: () => ({ state: localStorage.getItem("mock-allow") || "signed_in", since: Date.now() / 1000 - 86400, checked_at: Date.now() / 1000 - 720, name: "Steve", error: null }),
    allowlist_finish: () => { localStorage.setItem("mock-allow", "signed_in"); return { id: "a", name: "Steve", kind: "msa", active: true }; },
    vanilla_versions: async (a) => {
      const m = await (await fetch("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")).json();
      const fools = (v) => v.type === "snapshot" && /-(03-31|04-0[12])T/.test(v.releaseTime) && (v.id === "15w14a" || !/^[\d.]+-/.test(v.id)) && (!/^\d\dw\d\d[a-z]$/.test(v.id) || v.releaseTime >= "2026" || v.id === "15w14a");
      const old = (v) => v.type === "old_alpha" || v.type === "old_beta";
      return m.versions.filter((v) => fools(v) || old(v) || a.snapshots || v.type === "release")
        .map((v) => ({ id: v.id, kind: fools(v) ? "april_fools" : v.type, release_time: v.releaseTime, playable: true, note: null }));
    },
    vanilla_play: () => "vanilla-x",
    stream_status: () => ({ running: false, viewers: 0, pin: settings.stream.pin }),
    modrinth_search: async (a) => {
      // Preview only: real Modrinth results (the app does this in Rust).
      const kind = a.kind || "mod";
      const facets = [["versions:26.4"], ["project_type:" + kind]];
      if (kind === "mod") facets.push(["categories:fabric"]);
      if (a.category) facets.push(["categories:" + a.category]);
      const q = new URLSearchParams({ query: a.query || "", facets: JSON.stringify(facets), limit: 24, offset: a.offset || 0, index: a.sort || (a.query ? "relevance" : "downloads") });
      try { return await (await fetch("https://api.modrinth.com/v2/search?" + q)).json(); } catch { return { hits, total_hits: hits.length, offset: 0 }; }
    },
    modrinth_project: async (a) => {
      try { return await (await fetch("https://api.modrinth.com/v2/project/" + a.id)).json(); } catch {}
      const h = hits.find((x) => x.project_id === a.id); return { id: h.project_id, slug: h.slug, title: h.title, description: h.description, downloads: h.downloads, followers: h.follows, categories: [], updated: h.date_modified, gallery: [], color: h.color, client_side: "required", server_side: "unsupported", license: { id: "MIT" } };
    },
    modpack_search: async (a) => {
      const facets = [["project_type:modpack"], ["categories:fabric", "categories:forge", "categories:neoforge"]];
      if (a.category) facets.push(["categories:" + a.category]);
      const q = new URLSearchParams({ query: a.query || "", facets: JSON.stringify(facets), limit: 24, offset: a.offset || 0, index: a.query ? "relevance" : "follows" });
      return await (await fetch("https://api.modrinth.com/v2/search?" + q)).json();
    },
    modpack_picks: async () => {
      const r = await handlers.modpack_search({ category: "adventure" });
      const why = ["Tech and combat, like Homestead and Medieval MC", "Combat and quests, like Medieval MC and Better MC", "Adventure and magic, like Elysium Days"];
      return { based_on: "Based on 11 modpacks and 103 mods you play", made_at: 0,
        picks: r.hits.slice(0, 12).map((h, i) => ({ hit: h, score: 100 - i * 3, reason: why[i % 3], game_version: "1.21.1", loaders: ["fabric"] })) };
    },
    profile_worlds: () => ["New World", "Survival Island"],
    modrinth_install_kind: (a) => new Promise((r) => setTimeout(() => r({ files: ["pack.zip"], added: a.kind === "shader" ? ["iris-1.9.jar", "sodium-0.7.jar"] : [], note: a.kind === "resourcepack" ? "Turn it on in the game: Options > Resource Packs" : null }), 600)),
    modpack_install: (a) => new Promise((r) => setTimeout(() => r({ id: "pack", name: a.title, game_version: "1.21.1", loader: "fabric" }), 900)),
    // ?edition=public previews the public (GitHub) build.
    app_info: () => ({ edition: PUBLIC ? "public" : "personal", version: "0.6.1" }),
    app_update_status: () => PUBLIC
      ? (localStorage.getItem("mock-upd") === "current"
        ? { version: "0.6.1", built: 0, source: "GitHub", state: "current", changed: [], changed_count: 0, last_change: null }
        : { version: "0.6.1", built: 0, source: "GitHub", state: "ready", changed: [], changed_count: 0, last_change: null, new_version: "0.6.2", notes: "Fixes Discover on slow connections.\nAdds the Alpha & Beta filter." })
      : localStorage.getItem("mock-upd") === "current"
      ? { version: "0.6.1", built: Date.now() / 1000 - 60, source: "C:\\src\\gravity-client", state: "current", changed: [], changed_count: 0, last_change: null }
      : { version: "0.6.1", built: Date.now() / 1000 - 7200, source: "C:\\src\\gravity-client", state: "ready", changed: ["app/src/main.rs", "app/src/updater.rs (new)", "crates/gravity-core/src/compat.rs", "ui/app.js", "ui/index.html", "ui/style.css"], changed_count: 6, last_change: Date.now() / 1000 - 600 },
    app_update_start: () => { localStorage.setItem("mock-upd", "current"); return null; },
    check_updates: () => [{ new_file: "sodium-fabric-0.7.1.jar" }], modrinth_installed: () => ["AANobbMI"],
    mod_issues: () => JSON.parse(localStorage.getItem("mock-issues-fixed") || "false") ? [
      { severity: "warn", kind: "wrong_loader", file: "appleskin-fabric-mc26.2-3.0.10.jar", name: "AppleSkin", message: "AppleSkin is a NeoForge mod, so this Fabric profile skips it", fix: { type: "update", file: "appleskin-fabric-mc26.2-3.0.10.jar" }, fix_label: "Get the Fabric build" },
    ] : [
      { severity: "error", kind: "missing", file: "iris-1.9.jar", name: "Iris", message: "Iris needs mezz_config, which isn't installed", fix: { type: "add", id: "mezz_config", by: "iris-1.9.jar" }, fix_label: "Add mezz_config" },
      { severity: "error", kind: "outdated_dep", file: "iris-1.9.jar", name: "Iris", message: "Iris needs sodium 0.7.1 or newer, but you have 0.7.0", fix: { type: "update", file: "sodium-fabric-0.7.jar" }, fix_label: "Update Sodium" },
      { severity: "error", kind: "conflict", file: "modmenu-15.0.jar", name: "Mod Menu", message: "Mod Menu doesn't work with Sodium: turn one of them off", fix: null, fix_label: null },
      { severity: "warn", kind: "wrong_loader", file: "appleskin-fabric-mc26.2-3.0.10.jar", name: "AppleSkin", message: "AppleSkin is a NeoForge mod, so this Fabric profile skips it", fix: { type: "update", file: "appleskin-fabric-mc26.2-3.0.10.jar" }, fix_label: "Get the Fabric build" },
    ],
    auto_update_mods: () => ({ updated: ["sodium-fabric-0.7.jar → sodium-fabric-0.7.1.jar", "iris-1.9.jar → iris-1.9.3.jar"], fixed: [], failed: [], issues: handlers.mod_issues(), skipped: false }),
    fix_mods: (a) => new Promise((r) => setTimeout(() => {
      localStorage.setItem("mock-issues-fixed", "true");
      const done = a.fixes.filter((f) => f.type !== "update" || f.file.startsWith("sodium")).map((f) => f.type === "add" ? "Added mezz_config-26.4-fabric-0.7.3.jar (mezz_config)" : `Updated ${f.file} to sodium-fabric-0.7.1.jar`);
      const failed = a.fixes.some((f) => f.file?.startsWith("appleskin")) ? ["There's no other Fabric 26.4 build of appleskin-fabric-mc26.2-3.0.10.jar on Modrinth"] : [];
      r({ done, failed, issues: handlers.mod_issues() });
    }, 700)),
    lunar_scan: () => [{ name: "26.4a", path: "x", game_version: "26.4", supported: true, mods: 33, worlds: 2, has_options: true, already_imported: false },
                       { name: "vis", path: "y", game_version: "26.2", supported: true, mods: 44, worlds: 5, has_options: true, already_imported: true }],
    set_mod_enabled: (a) => { const m = mods.find((x) => x.file === a.file); m.enabled = a.enabled; m.file = a.enabled ? m.file.replace(/\.disabled$/, "") : m.file + ".disabled"; return { applied: true }; },
  };
  window.__TAURI__ = {
    core: { invoke: async (cmd, args) => { if (cmd in handlers) return handlers[cmd](args || {}); throw `${cmd} needs the Gravity app`; } },
    event: { listen: async () => () => {} },
    window: { getCurrentWindow: () => ({ minimize() {}, toggleMaximize() {}, close() {} }) },
  };
}
