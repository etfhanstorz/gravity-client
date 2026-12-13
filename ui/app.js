// Gravity Client UI. Talks to the Rust side through Tauri commands/events.
const T = window.__TAURI__;
const invoke = T.core.invoke;
const listen = T.event.listen;
const $ = (id) => document.getElementById(id);
const esc = escapeHtml;

const state = {
  settings: null,
  profiles: [],
  versions: [],
  selected: localStorage.getItem("gravity-profile") || null,
  status: { running: false, changes_pending: false, launching: false },
  disc: { q: "", offset: 0, installed: new Set() },
  mods: [],
};

// ---------- helpers ----------
function toast(msg, kind = "") {
  const el = document.createElement("div");
  el.className = "toast " + kind; el.textContent = msg;
  $("toasts").appendChild(el);
  setTimeout(() => el.remove(), kind === "bad" ? 9000 : 3500);
}
async function call(cmd, args, quiet) {
  try { return await invoke(cmd, args); }
  catch (e) { if (!quiet) toast(String(e), "bad"); throw e; }
}
const fmtNum = (n) => n >= 1e6 ? (n / 1e6).toFixed(1) + "M" : n >= 1e3 ? (n / 1e3).toFixed(0) + "k" : String(n);
const profile = () => state.profiles.find((p) => p.id === state.selected);
const LOADER_ICON = {
  fabric: `<svg class="li" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3"><path d="M3 4.5h10M3 11.5h10"/><rect x="4.5" y="4.5" width="7" height="7" rx="1"/><path d="M4.5 7h7M4.5 9h7"/></svg>`,
  forge: `<svg class="li" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M2 5h9.5c0 2-1.5 3-3.5 3v2.5h2.5v2h-7v-2H6V8C3.8 8 2 6.8 2 5z"/><path d="M11.5 5H14"/></svg>`,
  neoforge: `<svg class="li" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M1.5 6h8.5c0 1.8-1.3 2.7-3 2.7v2h2v2H3v-2h2v-2C3 8.7 1.5 7.7 1.5 6z"/><path d="M13 1.5v3M11.5 3h3"/></svg>`,
  vanilla: `<svg class="li" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round"><path d="M8 1.8l5.5 3v6.4L8 14.2l-5.5-3V4.8z"/><path d="M2.5 4.8 8 7.8l5.5-3M8 7.8v6.4"/></svg>`,
};
const loaderName = (l) => ({ fabric: "Fabric", forge: "Forge", neoforge: "NeoForge" }[l] || "Vanilla");

// ---------- window + nav ----------
const win = T.window.getCurrentWindow();
$("win-min").onclick = () => win.minimize();
$("win-max").onclick = () => win.toggleMaximize();
$("win-close").onclick = () => win.close();

function go(page) {
  document.querySelectorAll(".page").forEach((p) => p.classList.toggle("active", p.id === "page-" + page));
  document.querySelectorAll("nav#side button").forEach((b) => b.classList.toggle("active", b.dataset.page === page));
  ({ ai: loadAi, play: renderHero, mods: loadMods, discover: () => state.disc.offset === 0 && search(), profiles: renderProfiles, stream: loadStream,
     lunar: () => !$("lunar-list").children.length && scanLunar(), accounts: loadAccounts, vanilla: loadVanilla, settings: loadSettingsForm }[page] || (() => {}))();
}
document.querySelectorAll("[data-page]").forEach((b) => b.addEventListener("click", () => go(b.dataset.page)));
document.querySelectorAll("[data-goto]").forEach((b) => b.addEventListener("click", () => go(b.dataset.goto)));

// ---------- profiles ----------
async function loadProfiles() {
  state.profiles = await call("list_profiles");
  await loadLunarLaunch();
  if (!profile()) state.selected = state.profiles[0]?.id || null;
  renderPickers(); renderHero();
}
function select(id) {
  state.selected = id; localStorage.setItem("gravity-profile", id);
  renderPickers(); renderHero();
  if ($("page-mods").classList.contains("active")) loadMods();
  if ($("page-discover").classList.contains("active")) { state.disc.offset = 0; search(); }
}
function renderPickers() {
  const opts = state.profiles.map((p) => `<option value="${esc(p.id)}">${esc(p.name)} · ${esc(p.game_version)}</option>`).join("")
    || `<option value="">No profiles yet</option>`;
  for (const id of ["profile-pick", "mods-profile", "disc-profile"]) {
    const el = $(id); el.innerHTML = opts; el.value = state.selected || ""; el.onchange = () => select(el.value);
  }
}
// Official artwork for a Minecraft version, from Mojang's launcher news feed.
let artLoad = null;
async function versionArt(v) {
  if (!state.news.items.length) {
    artLoad ||= call("news_list", {}, true).then((x) => (state.news.items = x)).catch(() => []);
    await artLoad;
  }
  const items = state.news.items.filter((n) => n.image);
  if (!items.length) return null;
  const line = (x) => (x || "").split(/[.-]/).slice(0, 2).join(".");
  const notes = items.filter((n) => n.version);
  const r = notes.find((n) => n.version === v)
    || notes.find((n) => n.kind === "release" && v.startsWith(n.version + "."))
    || notes.filter((n) => n.kind === "release" && line(n.version) === line(v)).sort((a, b) => (a.date < b.date ? 1 : -1))[0];
  const news = items.filter((n) => n.kind === "news");
  if (!r) return news[0] || items[0];
  // Patch-note pictures are small squares; the news post from the same week
  // has the wide artwork, so prefer that.
  const day = (d) => new Date(d).getTime() / 864e5;
  const wide = r.kind === "release" && news.find((n) => Math.abs(day(n.date) - day(r.date)) <= 4);
  return wide ? { image: wide.image, title: r.title } : r;
}
async function renderHero() {
  const p = profile();
  const cont = $("continue-btn");
  const where = p && (p.last_server ? "server:" + p.last_server : p.last_world && !state.settings?.play_with_lunar ? "world:" + p.last_world : null);
  cont.classList.toggle("hidden", !where || state.status.running);
  if (where) { cont.textContent = "Continue: " + where.split(":").slice(1).join(":"); cont.onclick = () => launch(where); }
  $("side-art-name").textContent = p ? p.name : "No profile yet";
  $("side-art-ver").textContent = p ? `${p.game_version} · ${loaderName(p.loader)}` : "";
  $("side-art").onclick = () => go("play");
  $("hero-name").textContent = p ? p.name : "Make a profile to start";
  $("hero-meta").innerHTML = p
    ? `<span class="pill accent">Minecraft ${esc(p.game_version)}</span><span class="pill">${LOADER_ICON[p.loader] || LOADER_ICON.vanilla}${loaderName(p.loader)}${p.loader_version ? " " + esc(p.loader_version) : ""}</span>${p.imported_from ? '<span class="pill">From Lunar</span>' : ""}`
    : `<span class="pill">Profiles page → New profile, or bring one over from Lunar</span>`;
  versionArt(p?.game_version || "").then((a) => {
    if (profile()?.id !== p?.id) return;
    const el = $("hero-art"), banner = $("hero-banner");
    if (!a) { el.classList.remove("on"); banner.classList.remove("on"); $("side-art").title = "Go to the Play page"; return; }
    const img = new Image();
    img.onload = () => { el.style.backgroundImage = `url("${a.image}")`; el.classList.add("on"); banner.style.backgroundImage = `url("${a.image}")`; banner.classList.add("on"); $("side-art").title = `${a.title}. Click for the Play page`; };
    img.src = a.image;
  });
  if (p) {
    try { const mods = await call("list_mods", { profileId: p.id }, true); $("tile-mods").textContent = `${mods.filter((m) => m.enabled).length} on / ${mods.length}`; } catch {}
  }
}

async function renderProfiles() {
  if (!state.versions.length) await loadVersions();
  if (state.settings?.play_with_lunar && !state.lunarLaunch) await loadLunarLaunch();
  $("profile-list").innerHTML = state.profiles.map((p) => `
    <div class="card profile ${p.id === state.selected ? "selected" : ""}" data-id="${esc(p.id)}">
      <div class="pbanner" data-v="${esc(p.game_version)}"><span class="ver">${esc(p.game_version)}</span></div>
      <div class="row between"><div class="t">${esc(p.name)}</div>${p.id === state.selected ? '<span class="pill accent">In use</span>' : ""}</div>
      <div class="row wrap"><span class="pill">${LOADER_ICON[p.loader] || LOADER_ICON.vanilla}${loaderName(p.loader)}</span>${p.imported_from ? '<span class="pill">From Lunar</span>' : ""}
        <span class="pill">${p.last_played ? "Played " + new Date(p.last_played * 1000).toLocaleDateString() : "Never played"}</span></div>
      ${state.settings?.play_with_lunar && state.lunarLaunch && !state.preview ? `<label class="field"><span>Plays in Lunar profile</span><select data-k="lunar_profile">
        <option value="">Automatic${lunarPickName(p) ? " (" + esc(lunarPickName(p)) + ")" : ""}</option>
        ${state.lunarLaunch.profiles.map((l) => `<option value="${esc(l.id)}" ${p.lunar_profile === l.id ? "selected" : ""}>${esc(l.name)}${l.game_version ? " · " + esc(l.game_version) : ""}</option>`).join("")}
      </select></label>` : ""}
      ${p.imported_from ? `<div class="sync-row" data-sync data-personal>
        <label class="switch"><input type="checkbox" data-k="lunar_sync" ${p.lunar_sync !== false ? "checked" : ""}><span></span></label>
        <div class="grow"><div>Share mods with Lunar</div><div class="small muted" data-sync-status>Checking…</div></div>
      </div>` : ""}
      <label class="field"><span>Memory override (MB)</span><input type="number" min="1024" step="512" data-k="memory_mb" value="${p.memory_mb ?? ""}" placeholder="Use default"></label>
      <div class="row wrap">
        <button class="btn sm primary" data-a="select">Use</button>
        <button class="btn sm" data-a="folder">Open folder</button>
        <button class="btn sm danger" data-a="delete">Delete</button>
      </div>
    </div>`).join("") || `<div class="empty">No profiles yet.</div>`;
  $("profile-list").querySelectorAll(".pbanner").forEach(async (b) => {
    const a = await versionArt(b.dataset.v);
    if (a) { b.style.backgroundImage = `url("${a.image}")`; b.title = a.title; }
  });
  $("profile-list").querySelectorAll(".profile").forEach((card) => {
    const id = card.dataset.id;
    card.querySelector('[data-a="select"]').onclick = () => { select(id); toast(`${state.profiles.find((x) => x.id === id)?.name || "Profile"} is selected.`, "ok"); };
    card.querySelector('[data-a="folder"]').onclick = () => call("open_profile_folder", { profileId: id, sub: null });
    card.querySelector('[data-a="delete"]').onclick = async () => {
      if (!confirm("Move this profile to Gravity's trash folder?")) return;
      await call("delete_profile", { id }); await loadProfiles(); renderProfiles();
    };
    const lsel = card.querySelector('[data-k="lunar_profile"]');
    if (lsel) lsel.onchange = async (e) => {
      const p = state.profiles.find((x) => x.id === id);
      p.lunar_profile = e.target.value || null;
      await call("update_profile", { profile: p }); await loadLunarLaunch(); renderProfiles(); renderHero(); toast("Saved", "ok");
    };
    const sync = card.querySelector('[data-k="lunar_sync"]');
    if (sync) {
      const st = card.querySelector("[data-sync-status]");
      const show = (s) => {
        const folder = (s.lunar || "").replace(/[\\/]mods$/, "").split(/[\\/]/).pop();
        st.innerHTML = s.state === "on" ? `Same mods folder as Lunar's <b>${esc(folder)}</b>: adding, removing or switching off a mod changes both.`
          : s.state === "missing" ? `<span style="color:var(--warn)">Lunar's <b>${esc(folder)}</b> profile folder is gone.</span>`
          : `Gravity keeps its own copy. Lunar's <b>${esc(folder)}</b> isn't changed.`;
        sync.checked = s.state === "on";
      };
      call("lunar_sync_status", { profileId: id }, true).then(show).catch(() => (st.textContent = ""));
      sync.onchange = async () => {
        sync.disabled = true; st.textContent = sync.checked ? "Linking with Lunar…" : "Making Gravity's own copy…";
        try {
          const r = await call("set_lunar_sync", { profileId: id, on: sync.checked }, true);
          show(r.status); await loadProfiles();
          toast(sync.checked ? `Mods shared with Lunar${r.added.length ? ` · ${r.added.length} added to Lunar` : ""}` : "Mods no longer shared with Lunar", "ok");
        } catch (e) { toast(String(e), "bad"); call("lunar_sync_status", { profileId: id }, true).then(show); }
        finally { sync.disabled = false; }
      };
    }
    card.querySelector('[data-k="memory_mb"]').onchange = async (e) => {
      const p = state.profiles.find((x) => x.id === id);
      p.memory_mb = e.target.value ? +e.target.value : null;
      await call("update_profile", { profile: p }); toast("Saved", "ok");
    };
  });
}
async function loadVersions() {
  try {
    state.versions = await call("list_versions", { snapshots: !!state.settings?.show_snapshots });
    $("np-version").innerHTML = state.versions.map((v) => `<option>${esc(v.id)}</option>`).join("");
    loadLoaderBuilds();
  } catch {}
}
// Loader builds for the chosen version (Forge/NeoForge list every build).
let lvSeq = 0;
async function loadLoaderBuilds() {
  const loader = $("np-loader").value, game = $("np-version").value, sel = $("np-lv"), seq = ++lvSeq;
  $("np-lv-wrap").classList.toggle("hidden", loader === "vanilla");
  sel.innerHTML = `<option value="">Newest stable</option>`;
  if (loader === "vanilla" || !game) return;
  sel.disabled = true;
  try {
    const r = await call("loader_versions", { gameVersion: game, loader }, true);
    if (seq !== lvSeq) return;
    if (!r.versions.length) { sel.innerHTML = `<option value="">${loaderName(loader)} has no builds for ${esc(game)}</option>`; return; }
    const beta = /beta|alpha/i.test(r.recommended || "");
    sel.innerHTML = `<option value="">${beta ? "Newest beta" : "Newest stable"}${r.recommended ? " · " + esc(r.recommended) : ""}</option>` +
      r.versions.slice(0, 60).map((v) => `<option value="${esc(v)}">${esc(v)}</option>`).join("");
  } catch { /* offline: keep "Newest stable" */ } finally { if (seq === lvSeq) sel.disabled = false; }
}
$("np-loader").onchange = loadLoaderBuilds;
$("np-version").addEventListener("change", loadLoaderBuilds);
$("np-create").onclick = async () => {
  const name = $("np-name").value.trim() || "Profile " + (state.profiles.length + 1);
  if (/has no builds/.test($("np-lv").selectedOptions[0]?.textContent || "")) return toast(`${loaderName($("np-loader").value)} doesn't support Minecraft ${$("np-version").value}`, "bad");
  const p = await call("create_profile", { name, gameVersion: $("np-version").value, loader: $("np-loader").value, loaderVersion: $("np-lv").value || null });
  $("np-name").value = ""; await loadProfiles(); select(p.id); renderProfiles(); toast(`Made ${p.name}`, "ok");
};

// ---------- lunar launching ----------
state.lunarLaunch = null;
async function loadLunarLaunch() {
  if (!state.settings?.play_with_lunar) return;
  try { state.lunarLaunch = await call("lunar_launch_profiles", {}, true); } catch { state.lunarLaunch = { profiles: [], picks: {} }; }
}
function lunarPickName(p) {
  const L = state.lunarLaunch; if (!L || !p) return null;
  return L.profiles.find((l) => l.id === L.picks[p.id])?.name || null;
}

// ---------- launching ----------
async function launch(quickPlay = null) {
  const p = profile();
  if (!p) return go("profiles");
  $("play-btn").disabled = true;
  $("play-progress").classList.remove("hidden");
  if (state.settings?.play_with_lunar) {
    $("play-progress").classList.add("hidden");
    try {
      const name = await call("launch_game", { profileId: p.id, quickPlay: quickPlay?.startsWith("server:") ? quickPlay : null });
      $("play-label").textContent = "Starting in Lunar…";
      toast(`Lunar Client is starting ${name}. The game window opens in a moment.`, "ok");
      setTimeout(refreshStatus, 6000);
    } catch { refreshStatus(); }
    return;
  }
  try { await call("launch_game", { profileId: p.id, quickPlay }); }
  catch { $("play-progress").classList.add("hidden"); }
  finally { refreshStatus(); }
}
$("play-btn").onclick = () => launch();
$("stop-btn").onclick = () => call("stop_game", { force: false });
$("restart-btn").onclick = $("mods-restart").onclick = async () => { await call("restart_with_changes"); toast("Saving and restarting Minecraft…"); };

async function refreshStatus() {
  const s = state.status = await call("game_status", {}, true);
  const busy = s.running || s.launching;
  $("play-btn").disabled = busy;
  const viaLunar = state.settings?.play_with_lunar && !state.preview;
  $("play-label").textContent = s.running ? "Running" : s.launching ? "Starting…" : viaLunar ? "Play in Lunar" : "Play";
  const pn = profile()?.name;
  $("play-btn").title = (pn ? `Play ${pn}` : "Play") + (viaLunar ? ". Starts Minecraft through Lunar Client, with your Lunar sign-in. Change this in Settings." : "");
  $("stop-btn").classList.toggle("hidden", !s.running);
  $("profile-pick").disabled = busy;
  $("mods-banner").classList.toggle("hidden", !(s.running && s.profile_id === state.selected));
  $("restart-banner").classList.toggle("hidden", !(s.running && s.changes_pending));
  if (!s.launching) $("play-progress").classList.add("hidden");
  renderHero();
}

const progressNames = { mods: "Mods", install: "Preparing", libraries: "Libraries", assets: "Assets", java: "Java", lunar: "Importing" };
listen("progress", ({ payload: p }) => {
  const pct = p.total ? Math.round((p.done / p.total) * 100) : 0;
  if (p.task === "lunar") { $("lunar-msg").textContent = p.message; $("lunar-bar").style.width = pct + "%"; return; }
  $("play-progress").classList.remove("hidden");
  $("progress-msg").textContent = `${progressNames[p.task] || p.task}: ${p.message}`;
  $("progress-bar").style.width = pct + "%";
});
listen("game-changed", refreshStatus);
listen("launch-error", ({ payload }) => toast(String(payload), "bad"));
listen("game-exit", ({ payload }) => {
  if (payload.code && payload.code !== 0) toast(`Minecraft closed with code ${payload.code}. Open the Play page to see the game output.`, "bad");
  loadProfiles();
});
const log = $("log");
listen("game-log", ({ payload }) => {
  const line = document.createElement("div");
  if (/ERROR|Exception|FATAL/.test(payload.line)) line.className = "e"; else if (/WARN/.test(payload.line)) line.className = "w";
  line.textContent = payload.line;
  const stick = log.scrollTop + log.clientHeight >= log.scrollHeight - 30;
  log.appendChild(line);
  while (log.childElementCount > 1500) log.firstChild.remove();
  if (stick) log.scrollTop = log.scrollHeight;
});
$("log-clear").onclick = () => (log.innerHTML = "");

// ---------- mods ----------
const ICONS = {
  trash: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/></svg>`,
  dl: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 4v11m0 0l-4-4m4 4l4-4M5 20h14"/></svg>`,
  heart: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 20s-7-4.4-7-10a4 4 0 017-2.6A4 4 0 0119 10c0 5.6-7 10-7 10z"/></svg>`,
  clock: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="8"/><path d="M12 8v4l3 2"/></svg>`,
  check: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6"><path d="M5 12l5 5 9-10"/></svg>`,
};
const hue = (s) => [...String(s)].reduce((h, c) => (h * 31 + c.charCodeAt(0)) % 360, 7);
const fmtSize = (b) => b >= 1048576 ? (b / 1048576).toFixed(1) + " MB" : Math.max(1, Math.round(b / 1024)) + " KB";
const ago = (iso) => {
  if (!iso) return ""; const d = (Date.now() - new Date(iso)) / 864e5;
  return d < 1 ? "today" : d < 2 ? "yesterday" : d < 30 ? Math.floor(d) + " days ago" : d < 365 ? Math.floor(d / 30) + " mo ago" : Math.floor(d / 365) + " yr ago";
};
const agoShort = (iso) => {
  if (!iso) return ""; const d = (Date.now() - new Date(iso)) / 864e5;
  return d < 1 ? "today" : d < 30 ? Math.floor(d) + "d" : d < 365 ? Math.floor(d / 30) + "mo" : Math.floor(d / 365) + "y";
};
const pendingText = { enable: "Turns on at restart", disable: "Turns off at restart", remove: "Removed at restart" };
const modUi = { show: "all", view: localStorage.getItem("gravity-mods-view") || "list", sort: "name", updates: null, issues: [], issuesFor: null };

function setSeg(id, value) { $(id).querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.v === value)); }
$("mods-show").onclick = (e) => { const v = e.target.closest("button")?.dataset.v; if (v) { modUi.show = v; setSeg("mods-show", v); renderMods(); } };
$("mods-view").onclick = (e) => { const v = e.target.closest("button")?.dataset.v; if (v) { modUi.view = v; localStorage.setItem("gravity-mods-view", v); setSeg("mods-view", v); renderMods(); } };
$("mods-sort").onchange = (e) => { modUi.sort = e.target.value; renderMods(); };
setSeg("mods-view", modUi.view);

async function loadMods() {
  const p = profile(); const box = $("mod-list");
  if (!p) { box.innerHTML = emptyArt("No profile yet", "Make one on the Profiles page, or bring one over from Lunar."); return; }
  if (!state.mods.length) box.innerHTML = `<div class="empty"><div class="spin" style="margin:auto"></div></div>`;
  state.mods = await call("list_mods", { profileId: p.id });
  $("mods-auto").checked = !!state.settings?.auto_update_mods;
  if (modUi.issuesFor !== p.id) { modUi.issues = []; modUi.issuesFor = p.id; $("ms-compat").textContent = "…"; }
  renderMods(); refreshStatus(); loadIssues();
}
function emptyArt(title, text) { return `<div class="empty-art" style="grid-column:1/-1"><div class="orb"></div><b>${title}</b>${text}</div>`; }
// A 5x5 mirrored pixel pattern from a name, like a little block texture.
function pixelIcon(seed) {
  let h = 2166136261;
  for (const c of String(seed)) h = Math.imul(h ^ c.charCodeAt(0), 16777619) >>> 0;
  const hu = h % 360, rnd = () => ((h = Math.imul(h ^ (h >>> 15), 2246822507) >>> 0) / 4294967296);
  let px = "";
  for (let y = 0; y < 5; y++) for (let x = 0; x < 3; x++) {
    const r = rnd();
    if (r < 0.42) continue;
    const l = r > 0.8 ? 72 : r > 0.6 ? 60 : 48;
    const f = `hsl(${hu} 55% ${l}%)`;
    px += `<rect x="${x}" y="${y}" width="1" height="1" fill="${f}"/>`;
    if (x < 2) px += `<rect x="${4 - x}" y="${y}" width="1" height="1" fill="${f}"/>`;
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1 -1 7 7" shape-rendering="crispEdges"><rect x="-1" y="-1" width="7" height="7" fill="hsl(${hu} 30% 16%)"/>${px}</svg>`;
  return "data:image/svg+xml," + encodeURIComponent(svg);
}
window.pixelIcon = pixelIcon;
function modIcon(m) {
  return `<img class="micon" src="${m.icon || pixelIcon(m.id || m.name)}" alt="" onerror="this.onerror=null;this.src=pixelIcon(${esc(JSON.stringify(m.id || m.name))})">`;
}
function renderMods() {
  const pr = profile();
  const shared = pr?.imported_from && pr.lunar_sync !== false;
  $("mods-sync").classList.toggle("hidden", !shared);
  if (shared) $("mods-sync").textContent = "Shared with Lunar: " + pr.imported_from.split(/[\\/]/).pop();
  const f = $("mods-filter").value.toLowerCase();
  const on = state.mods.filter((m) => m.enabled).length;
  $("ms-on").textContent = on; $("ms-off").textContent = state.mods.length - on;
  $("ms-size").textContent = fmtSize(state.mods.reduce((a, m) => a + (m.size || 0), 0));
  let list = state.mods.filter((m) => (!f || (m.name + m.file + (m.id || "") + (m.description || "")).toLowerCase().includes(f))
    && (modUi.show === "all" || (modUi.show === "on" && m.enabled) || (modUi.show === "off" && !m.enabled) || (modUi.show === "pending" && m.pending)));
  if (modUi.sort === "enabled") list = [...list].sort((a, b) => b.enabled - a.enabled);
  if (modUi.sort === "size") list = [...list].sort((a, b) => (b.size || 0) - (a.size || 0));
  const box = $("mod-list");
  box.classList.toggle("grid", modUi.view === "grid");
  box.innerHTML = list.map((m, i) => `
    <div class="mod ${m.enabled ? "" : "off"} ${m.pending ? "pending" : ""}" data-file="${esc(m.file)}" style="animation-delay:${Math.min(i, 20) * 18}ms">
      ${modIcon(m)}
      <div class="info">
        <div class="t"><span class="name">${esc(m.name)}</span>${m.version ? `<span class="ver">${esc(m.version)}</span>` : ""}${issueBadge(m.file)}</div>
        <div class="d">${esc(m.description || m.file)}</div>
        <div class="meta">${m.pending ? `<span style="color:var(--warn)">${pendingText[m.pending] || m.pending}</span> · ` : ""}${m.authors?.length ? "by " + esc(m.authors.slice(0, 2).join(", ")) + " · " : ""}${m.size ? fmtSize(m.size) + " · " : ""}${esc(m.file)}</div>
      </div>
      <div class="acts"><button class="iconbtn danger" data-a="rm" title="Remove">${ICONS.trash}</button></div>
      <label class="switch" title="${m.enabled ? "On" : "Off"}"><input type="checkbox" ${m.enabled ? "checked" : ""}><span></span></label>
    </div>`).join("")
    || (state.mods.length ? emptyArt("Nothing matches", "Try a different filter.") : emptyArt("No mods yet", `Discover has thousands that work with ${esc(profile()?.game_version || "this version")}.`));
  box.querySelectorAll(".mod").forEach((row) => {
    const file = row.dataset.file;
    row.querySelector("input").onchange = async (e) => {
      const want = e.target.checked; row.classList.toggle("off", !want);
      try {
        const r = await call("set_mod_enabled", { profileId: profile().id, file, enabled: want });
        if (!r.applied) toast("The game has that file open, so the change waits until it closes.");
      } finally { loadMods(); }
    };
    row.querySelector('[data-a="rm"]').onclick = async () => {
      if (!confirm("Remove this mod? It's moved to the profile's removed-mods folder.")) return;
      row.style.transition = "opacity .2s, transform .2s"; row.style.opacity = 0; row.style.transform = "translateX(20px)";
      await call("remove_mod", { profileId: profile().id, file }); loadMods();
    };
  });
}
$("mods-filter").oninput = renderMods;

// ---------- compatibility ----------
function issueBadge(file) {
  const list = modUi.issues.filter((i) => i.file === file);
  if (!list.length) return "";
  const bad = list.some((i) => i.severity === "error");
  return `<span class="mod-issue ${bad ? "bad" : "warn"}" title="${esc(list.map((i) => i.message).join("\n"))}">${bad ? "Problem" : "Skipped"}</span>`;
}
async function loadIssues() {
  const p = profile(); if (!p) return;
  const list = await call("mod_issues", { profileId: p.id }, true).catch(() => null);
  if (!list || profile()?.id !== p.id) return;
  modUi.issues = list; modUi.issuesFor = p.id;
  renderIssues(); renderMods();
}
function renderIssues() {
  const errs = modUi.issues.filter((i) => i.severity === "error").length, all = modUi.issues.length;
  $("ms-compat").textContent = errs || all || "None";
  $("ms-compat-l").textContent = errs || !all ? "Problems" : "Notes";
  $("mods-compat").classList.toggle("has-problems", errs > 0);
  if (!$("compat-box").classList.contains("hidden")) drawCompat();
}
function drawCompat() {
  const box = $("compat-box"), list = modUi.issues;
  if (!list.length) {
    box.innerHTML = `<div class="compat-head"><span class="grow compat-ok">${ICONS.check || ""}Every mod has what it needs and works with ${esc(profile()?.game_version || "this version")}.</span></div>`;
    return;
  }
  const fixable = list.filter((i) => i.fix);
  const errs = list.filter((i) => i.severity === "error").length;
  box.innerHTML = `<div class="compat-head"><div class="grow"><b>${errs ? `${errs} problem${errs > 1 ? "s" : ""}` : "Nothing that stops the game"}${list.length > errs ? ` · ${list.length - errs} note${list.length - errs > 1 ? "s" : ""}` : ""}</b><div class="small muted">From what each mod says it needs. Old files go to the profile's removed-mods folder.</div></div>${fixable.length ? `<button class="btn primary" id="compat-all">${fixable.length > 1 ? `Fix all ${fixable.length}` : "Fix it"}</button>` : ""}</div>`
    + list.map((i, k) => `<div class="compat-item ${i.severity}"><span class="sev"></span><div class="grow">${esc(i.message)}<div class="small muted">${esc(i.file)}</div></div>${i.fix ? `<button class="btn sm" data-k="${k}">${esc(i.fix_label || "Fix")}</button>` : ""}</div>`).join("");
  box.querySelectorAll("[data-k]").forEach((b) => (b.onclick = () => runFixes([list[+b.dataset.k].fix], [b])));
  if ($("compat-all")) $("compat-all").onclick = () => runFixes(fixable.map((i) => i.fix), [...box.querySelectorAll("button")]);
}
async function runFixes(fixes, btns) {
  btns.forEach((b) => { b.disabled = true; });
  if (btns.length === 1) btns[0].textContent = "Fixing…";
  try {
    const r = await call("fix_mods", { profileId: profile().id, fixes });
    if (r.done.length) toast(r.done.length === 1 ? r.done[0] : `Done: ${r.done.join(" · ")}`, "ok");
    r.failed.forEach((f) => toast(f, "bad"));
    modUi.issues = r.issues; renderIssues();
  } finally { loadMods(); }
}
$("mods-auto").onchange = async (e) => {
  state.settings.auto_update_mods = e.target.checked;
  await call("save_settings", { value: state.settings }, true);
  toast(e.target.checked ? "Before each Play, Gravity updates your mods and fixes what it can" : "Auto-update is off: use Updates and Problems here yourself");
};
// What the automatic updater did (before Play, or when Gravity starts).
function showAuto(r, quiet) {
  const n = r.updated.length, f = r.fixed.length;
  if (n || f) toast([n && `Updated ${n} mod${n > 1 ? "s" : ""}`, f && `${n ? "fixed" : "Fixed"} ${f} problem${f > 1 ? "s" : ""}`].filter(Boolean).join(" · "), "ok");
  const errs = r.issues.filter((i) => i.severity === "error");
  if (errs.length && !quiet) toast(errs.length === 1 ? errs[0].message : `${errs.length} mod problems. Open Mods → Problems to see them`, "bad");
  if ($("page-mods").classList.contains("active")) loadMods();
}
listen("mods-auto", ({ payload }) => showAuto(payload));
$("mods-compat").onclick = () => {
  const box = $("compat-box"), show = box.classList.contains("hidden");
  box.classList.toggle("hidden", !show);
  if (show) drawCompat();
};

$("mods-folder").onclick = () => profile() && call("open_profile_folder", { profileId: profile().id, sub: "mods" });
$("mods-updates").onclick = async () => {
  if (!profile()) return;
  const box = $("updates-box"); box.classList.remove("hidden");
  box.innerHTML = `<div class="spin"></div><span>Checking for updates…</span>`;
  const ups = await call("check_updates", { profileId: profile().id }).catch(() => []);
  $("ms-upd").textContent = ups.length || "None";
  $("mods-updates").classList.toggle("has-updates", ups.length > 0);
  if (!ups.length) { box.innerHTML = `<span class="grow">Everything is up to date.</span>`; setTimeout(() => box.classList.add("hidden"), 3000); return; }
  box.innerHTML = `<div class="grow"><b>${ups.length} update${ups.length > 1 ? "s" : ""} ready</b><div class="small muted">${ups.map((u) => esc(u.new_file)).join(", ")}</div></div><button class="btn primary" id="do-updates">Update all</button>`;
  $("do-updates").onclick = async () => {
    $("do-updates").disabled = true;
    const n = await call("apply_updates", { profileId: profile().id, updates: ups });
    toast(`Updated ${n} mod${n > 1 ? "s" : ""}`, "ok"); box.classList.add("hidden");
    $("ms-upd").textContent = "Check"; $("mods-updates").classList.remove("has-updates"); loadMods();
  };
};

// ---------- discover ----------
const KINDS = {
  mod: { one: "mod", many: "mods", ph: "Search mods: minimap, performance, backpacks...",
    lead: (t) => `Mods from Modrinth that work with ${t}. Required dependencies come along automatically.`,
    cats: [["", "All"], ["optimization", "Performance"], ["utility", "Utility"], ["decoration", "Decoration"], ["adventure", "Adventure"],
      ["technology", "Technology"], ["magic", "Magic"], ["storage", "Storage"], ["worldgen", "World gen"], ["mobs", "Mobs"],
      ["equipment", "Equipment"], ["food", "Food"], ["transportation", "Transport"], ["social", "Social"], ["library", "Libraries"]] },
  modpack: { one: "modpack", many: "modpacks", ph: "Search modpacks: skyblock, create, RPG...",
    lead: () => `Whole modpacks from Modrinth. Installing one makes a new Gravity profile with everything set up.`,
    cats: [["foryou", "For you"], ["", "All"], ["adventure", "Adventure"], ["technology", "Tech"], ["magic", "Magic"], ["quests", "Quests"],
      ["kitchen-sink", "All-in-one"], ["challenging", "Challenging"], ["combat", "Combat"], ["optimization", "Performance"],
      ["lightweight", "Lightweight"], ["multiplayer", "Multiplayer"]] },
  shader: { one: "shader", many: "shaders", ph: "Search shaders: realistic, cartoon, BSL, Complementary...",
    lead: (t) => `Shader packs for ${t}. Gravity adds Iris (and Sodium) when a profile doesn't have it yet.`,
    cats: [["", "All"], ["vanilla-like", "Vanilla-like"], ["semi-realistic", "Semi-realistic"], ["realistic", "Realistic"], ["fantasy", "Fantasy"],
      ["cartoon", "Cartoon"], ["potato", "Potato PCs"], ["low", "Low-end"], ["high", "High-end"], ["path-tracing", "Path tracing"],
      ["colored-lighting", "Colored light"], ["reflections", "Reflections"]] },
  resourcepack: { one: "resource pack", many: "resource packs", ph: "Search resource packs: faithful, PvP, UI...",
    lead: (t) => `Texture, sound and UI packs for ${t}. Turn them on in the game under Options > Resource Packs.`,
    cats: [["", "All"], ["vanilla-like", "Vanilla-like"], ["tweaks", "Tweaks"], ["16x", "16x"], ["32x", "32x"], ["64x", "64x+"],
      ["realistic", "Realistic"], ["simplistic", "Simple"], ["themed", "Themed"], ["gui", "UI"], ["combat", "PvP"], ["audio", "Sounds"],
      ["models", "3D models"], ["fonts", "Fonts"]] },
  datapack: { one: "data pack", many: "data packs", ph: "Search data packs: structures, recipes, mobs...",
    lead: (t) => `Data packs add to a world without mods. Pick one of ${t}'s worlds, then install.`,
    cats: [["", "All"], ["adventure", "Adventure"], ["game-mechanics", "Mechanics"], ["worldgen", "World gen"], ["mobs", "Mobs"],
      ["equipment", "Equipment"], ["decoration", "Decoration"], ["utility", "Utility"], ["magic", "Magic"], ["food", "Food"]] },
};
state.disc.kind = "mod";
state.disc.source = localStorage.getItem("gravity-disc-source") || "modrinth";
// CurseForge is in the personal edition only (its API key can't be shared).
const isCf = () => state.disc.source === "curseforge" && state.edition !== "public" && !state.preview;
const srcName = () => isCf() ? "CurseForge" : "Modrinth";
state.disc.cat = ""; state.disc.loading = false; state.disc.total = 0; state.disc.seq = 0;
function renderKind() {
  const k = KINDS[state.disc.kind];
  $("disc-cats").innerHTML = k.cats.map(([v, l]) => `<button class="chip ${v === state.disc.cat ? "on" : ""}" data-v="${v}">${l}</button>`).join("");
  $("disc-q").placeholder = isCf() ? k.ph.replace(/\.\.\.$|…$/, "") + " or a project ID" : k.ph;
  $("disc-world-wrap").classList.toggle("hidden", state.disc.kind !== "datapack");
  // CurseForge's categories differ from Modrinth's; it searches without them.
  $("disc-cats").classList.toggle("hidden", isCf());
  setSeg("disc-kind", state.disc.kind);
  setSeg("disc-source", state.disc.source);
}
$("disc-source").onclick = (e) => {
  const v = e.target.closest("button")?.dataset.v; if (!v || v === state.disc.source) return;
  state.disc.source = v; localStorage.setItem("gravity-disc-source", v);
  state.disc.cat = !isCf() && state.disc.kind === "modpack" ? "foryou" : ""; state.disc.offset = 0;
  renderKind(); search();
};
$("disc-kind").onclick = (e) => {
  const v = e.target.closest("button")?.dataset.v; if (!v || v === state.disc.kind) return;
  state.disc.kind = v; state.disc.cat = v === "modpack" ? "foryou" : ""; state.disc.offset = 0;
  renderKind(); search();
};
$("disc-world").onchange = () => { state.disc.offset = 0; search(); };
$("disc-refresh-picks").onclick = () => { state.disc.freshPicks = true; state.disc.offset = 0; search(); };
renderKind();
$("disc-cats").onclick = (e) => {
  const b = e.target.closest(".chip"); if (!b) return;
  state.disc.cat = b.dataset.v; $("disc-cats").querySelectorAll(".chip").forEach((c) => c.classList.toggle("on", c === b));
  state.disc.offset = 0; search();
};
$("disc-sort").onchange = () => { state.disc.offset = 0; search(); };
let searchTimer;
$("disc-q").oninput = () => { clearTimeout(searchTimer); searchTimer = setTimeout(() => { state.disc.offset = 0; search(); }, 300); };
new IntersectionObserver((es) => {
  if (es[0].isIntersecting && $("page-discover").classList.contains("active") && !state.disc.loading && state.disc.offset && state.disc.offset < state.disc.total) search(true);
}, { rootMargin: "400px" }).observe($("disc-sentinel"));

const hexColor = (c) => c == null ? null : "#" + c.toString(16).padStart(6, "0");
const skeletons = (n) => Array.from({ length: n }, () => `<div class="hit skel"><div class="cover"></div><div class="hicon"></div><div class="body"><div class="head"><div class="line" style="width:60%;height:14px"></div><div class="line" style="width:35%;margin-top:8px"></div></div><div class="line"></div><div class="line" style="width:80%"></div></div></div>`).join("");

function hitCard(h, i) {
  const c = hexColor(h.color);
  const cover = h.featured_gallery || h.gallery?.[0];
  const cats = (h.display_categories || []).filter((x) => !["fabric", "quilt", "forge", "neoforge", "minecraft"].includes(x)).slice(0, 3);
  return `
    <div class="hit" data-pid="${esc(h.project_id)}" ${c ? `style="--c:${c};animation-delay:${(i % 24) * 25}ms"` : `style="animation-delay:${(i % 24) * 25}ms"`}>
      <div class="cover">${cover ? `<img src="${esc(cover)}" alt="" loading="lazy" onerror="this.remove()">` : ""}</div>
      ${h.icon_url ? `<img class="hicon" src="${esc(h.icon_url)}" alt="" loading="lazy">` : `<img class="hicon" src="${pixelIcon(h.project_id || h.slug || h.title)}" alt="">`}
      <div class="body">
        <div class="head"><div class="t">${esc(h.title)}</div><div class="by">by ${esc(h.author)}</div></div>
        ${h._pick ? `<div class="why"><span class="match">${h._pick.score}% match</span>${esc(h._pick.reason)}</div>` : ""}
        <div class="d">${esc(h.description)}</div>
        <div class="tags">${cats.map((x) => `<span class="tag">${esc(x.replace(/-/g, " "))}</span>`).join("")}</div>
        <div class="foot"><span class="n" title="Downloads">${ICONS.dl}${fmtNum(h.downloads)}</span><span class="n" title="Followers">${ICONS.heart}${fmtNum(h.follows || 0)}</span>
          ${h.date_modified ? `<span class="n" title="Updated ${ago(h.date_modified)}">${ICONS.clock}${agoShort(h.date_modified)}</span>` : ""}
          ${h._pick?.game_version ? `<span class="n" title="Newest version Gravity can run">${esc(h._pick.game_version)}</span>` : ""}
          <button class="btn sm primary" data-a="install">Install</button></div>
      </div>
    </div>`;
}

async function search(more = false) {
  const p = profile(), kind = state.disc.kind, K = KINDS[kind];
  const target = p ? `<b>${esc(p.name)}</b> (${loaderName(p.loader)} ${esc(p.game_version)})` : "this profile";
  $("disc-lead").innerHTML = K.lead(target).replace(/Modrinth/g, srcName());
  $("disc-profile").classList.toggle("hidden", kind === "modpack");
  const forYou = !isCf() && kind === "modpack" && state.disc.cat === "foryou" && !$("disc-q").value.trim();
  $("disc-refresh-picks").classList.toggle("hidden", !forYou); $("disc-sort").classList.toggle("hidden", forYou);
  if (!p && kind !== "modpack") { $("hits").innerHTML = emptyArt("No profile yet", "Make one on the Profiles page first."); return; }
  if (isCf() && !state.settings.has_curseforge_key) {
    $("disc-count").textContent = "";
    $("hits").innerHTML = emptyArt("CurseForge needs an API key", `Get a free one at console.curseforge.com, then paste it in Settings → CurseForge.<button class="btn sm primary" style="margin-top:12px" onclick="go('settings')">Open Settings</button>`);
    return;
  }
  const seq = ++state.disc.seq; state.disc.loading = true;
  if (kind === "datapack" && !more) {
    const worlds = await call("profile_worlds", { profileId: p.id }, true).catch(() => []);
    const cur = $("disc-world").value;
    $("disc-world").innerHTML = worlds.length ? worlds.map((w) => `<option ${w === cur ? "selected" : ""}>${esc(w)}</option>`).join("") : `<option value="">No worlds yet</option>`;
  }
  const world = kind === "datapack" ? $("disc-world").value || null : null;
  if (!more) {
    $("hits").innerHTML = skeletons(9); $("disc-count").textContent = "";
    state.disc.installed = new Set();
    const packIds = state.profiles.map((x) => x.modpack?.project_id).filter(Boolean);
    if (kind === "modpack") state.disc.installed = new Set(isCf() ? packIds.filter((x) => x.startsWith("cf:")).map((x) => x.slice(3)) : packIds);
    else call(isCf() ? "curseforge_installed" : "modrinth_installed", { profileId: p.id, kind, world }, true).then((ids) => { if (seq === state.disc.seq) { state.disc.installed = new Set(ids); markInstalled(); } }).catch(() => {});
  } else $("hits").insertAdjacentHTML("beforeend", skeletons(3).replace(/class="hit skel"/g, 'class="hit skel more"'));
  let res;
  const q = $("disc-q").value.trim();
  try {
    if (isCf()) {
      res = await call("curseforge_search", { profileId: kind === "modpack" ? null : p.id, query: q, offset: more ? state.disc.offset : 0, sort: $("disc-sort").value, kind }, true);
    } else if (kind === "modpack" && state.disc.cat === "foryou" && !q) {
      if (more) { state.disc.loading = false; return; }
      $("disc-count").textContent = "Looking at the packs and mods you play…";
      const r = await call("modpack_picks", { fresh: !!state.disc.freshPicks }, true);
      state.disc.freshPicks = false;
      res = { hits: r.picks.map((x) => ({ ...x.hit, _pick: x })), offset: 0, total_hits: r.picks.length, _based: r.based_on };
    } else if (kind === "modpack") {
      res = await call("modpack_search", { query: q, offset: more ? state.disc.offset : 0, category: state.disc.cat === "foryou" ? null : state.disc.cat || null, sort: $("disc-sort").value });
    } else {
      res = await call("modrinth_search", { profileId: p.id, query: q, offset: more ? state.disc.offset : 0,
        category: state.disc.cat || null, sort: $("disc-sort").value, kind });
    }
  } catch (e) {
    if (seq === state.disc.seq) $("hits").innerHTML = (/hasn't opened search/.test(String(e)) ? emptyArt("CurseForge search isn't open to your key", esc(String(e)))
      : /different kind of project/.test(String(e)) ? emptyArt("Wrong type", esc(String(e)))
      : emptyArt(`Couldn't reach ${srcName()}`, /API key/.test(String(e)) ? esc(String(e)) : "Check your internet connection and try again."));
    state.disc.loading = false; return;
  }
  if (seq !== state.disc.seq) return;
  state.disc.loading = false;
  $("hits").querySelectorAll(".skel").forEach((s) => s.remove());
  state.disc.offset = res.offset + res.hits.length; state.disc.total = res.total_hits;
  $("disc-count").textContent = res._based ? res._based
    : `${res.total_hits.toLocaleString()} ${res.total_hits === 1 ? K.one : K.many}${kind === "modpack" ? "" : " for " + p.game_version}`;
  const start = more ? $("hits").children.length : 0;
  const html = res.hits.map((h, i) => hitCard(h, start + i)).join("");
  if (more) $("hits").insertAdjacentHTML("beforeend", html);
  else $("hits").innerHTML = html || emptyArt(`No ${K.many} found`, `Nothing matches${p && kind !== "modpack" ? " for " + esc(p.game_version) : ""}. Try another search or category.`);
  $("hits").querySelectorAll(".hit:not([data-bound]):not(.skel)").forEach((card) => {
    card.dataset.bound = 1;
    const btn = card.querySelector('[data-a="install"]');
    btn.onclick = (e) => { e.stopPropagation(); install(card.dataset.pid, btn); };
    card.onclick = () => openProject(card.dataset.pid, res.hits.find((h) => h.project_id === card.dataset.pid));
  });
  markInstalled();
}
async function install(pid, btn) {
  const kind = state.disc.kind;
  if ((!profile() && kind !== "modpack") || state.disc.installed.has(pid)) return;
  const world = kind === "datapack" ? $("disc-world").value : null;
  if (kind === "datapack" && !world) return toast("Make a world in this profile first: data packs go into a world", "bad");
  document.querySelectorAll(`[data-install="${pid}"], .hit[data-pid="${pid}"] [data-a="install"]`).forEach((b) => { b.disabled = true; b.innerHTML = `<div class="spin"></div>`; });
  try {
    if (isCf() && kind !== "modpack") {
      const r = await call("curseforge_install", { profileId: profile().id, projectId: pid, kind, world });
      state.disc.installed.add(pid);
      toast(`Installed ${r.files[0] || "it"}${r.added.length ? ` · added ${r.added.join(", ")} so it works` : ""}`, "ok");
      if (r.note) toast(r.note, /couldn't|only allows/.test(r.note) ? "bad" : "");
      if (kind === "mod") refreshStatus();
      if (kind === "mod" || r.added.length) state.mods = [];
    } else if (kind === "modpack") {
      const title = document.querySelector(`.hit[data-pid="${pid}"] .t`)?.textContent || "modpack";
      toast(`Installing ${title}. This can take a few minutes.`);
      let prof;
      if (isCf()) {
        const r = await call("curseforge_modpack_install", { projectId: pid, title });
        prof = r.profile; if (r.note) toast(r.note, "bad");
      } else prof = await call("modpack_install", { projectId: pid, title });
      state.disc.installed.add(pid);
      await loadProfiles(); select(prof.id);
      toast(`${prof.name} is ready: it's now your selected profile`, "ok");
    } else if (kind === "mod") {
      const files = await call("modrinth_install", { profileId: profile().id, projectId: pid });
      state.disc.installed.add(pid);
      toast(files.length > 1 ? `Installed ${files[0]} + ${files.length - 1} dependenc${files.length > 2 ? "ies" : "y"}` : `Installed ${files[0] || "mod"}`, "ok");
      refreshStatus(); state.mods = [];
    } else {
      const r = await call("modrinth_install_kind", { profileId: profile().id, projectId: pid, kind, world });
      state.disc.installed.add(pid);
      toast(`Installed ${r.files[0]}${r.added.length ? ` · added ${r.added.join(", ")} so it works` : ""}`, "ok");
      if (r.note) toast(r.note);
      if (r.added.length) state.mods = [];
    }
  } catch {}
  markInstalled();
}
function markInstalled() {
  document.querySelectorAll('.hit[data-pid] [data-a="install"], [data-install]').forEach((b) => {
    const pid = b.dataset.install || b.closest(".hit").dataset.pid;
    const done = state.disc.installed.has(pid);
    b.disabled = done; b.classList.toggle("installed", done);
    b.innerHTML = done ? `${ICONS.check}Installed` : "Install";
  });
}

// project detail drawer
function closeDrawer() { $("drawer").classList.remove("on"); $("drawer-scrim").classList.remove("on"); }
$("drawer-x").onclick = closeDrawer; $("drawer-scrim").onclick = closeDrawer;
$("lightbox").onclick = () => $("lightbox").classList.add("hidden");
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  if (!$("lightbox").classList.contains("hidden")) $("lightbox").classList.add("hidden"); else closeDrawer();
});
async function openProject(pid, hit) {
  const body = $("drawer-body");
  const c = hexColor(hit?.color) || "var(--accent)";
  $("drawer").style.setProperty("--c", c);
  const banner = hit?.featured_gallery || hit?.gallery?.[0];
  const head = (title, icon) => `
    <div class="cover" ${banner ? `style="background-image:url('${esc(banner)}')"` : ""}></div>
    <div class="top">${icon ? `<img src="${esc(icon)}" alt="">` : `<div class="letter">${esc((title || "?")[0])}</div>`}
      <div style="flex:1;min-width:0;padding-bottom:6px"><h2>${esc(title || "")}</h2><div class="muted small">${hit ? "by " + esc(hit.author) : ""}</div></div></div>`;
  body.innerHTML = head(hit?.title, hit?.icon_url) + `<div class="inner"><p class="desc">${esc(hit?.description || "")}</p><div class="spin" style="margin:20px auto"></div></div>`;
  $("drawer").classList.add("on"); $("drawer-scrim").classList.add("on"); $("drawer").scrollTop = 0;
  let p;
  try { p = await call(isCf() ? "curseforge_project" : "modrinth_project", { id: pid }); } catch { body.querySelector(".spin")?.remove(); return; }
  const gal = [...(p.gallery || [])].sort((a, b) => b.featured - a.featured);
  if (!banner && gal[0]) body.querySelector(".cover").style.backgroundImage = `url('${gal[0].url}')`;
  const side = (s) => ({ required: "Needed", optional: "Optional", unsupported: "Not used" }[s] || "—");
  const link = (u, t) => u ? `<button class="btn sm" data-url="${esc(u)}">${t}</button>` : "";
  const cats = (p.categories || []).filter((x) => !["fabric", "quilt", "forge", "neoforge"].includes(x));
  body.querySelector(".inner").innerHTML = `
    <p class="desc">${esc(p.description)}</p>
    <div class="row"><button class="btn primary" data-install="${esc(p.id)}" style="flex:1">Install</button>${isCf() ? link(p.page_url, "CurseForge page") : link(`https://modrinth.com/${{ mod: "mod", modpack: "modpack", shader: "shader", resourcepack: "resourcepack", datapack: "datapack" }[state.disc.kind]}/` + p.slug, "Modrinth page")}</div>
    <div class="kv">
      <div><b>${fmtNum(p.downloads)}</b><span>Downloads</span></div>
      <div><b>${fmtNum(p.followers)}</b><span>Followers</span></div>
      <div><b>${ago(p.updated) || "—"}</b><span>Updated</span></div>
      <div><b>${side(p.client_side)}</b><span>On your PC</span></div>
      <div><b>${side(p.server_side)}</b><span>On servers</span></div>
      <div><b style="font-size:13px">${esc(p.license?.id?.replace("LicenseRef-", "") || "—")}</b><span>License</span></div>
    </div>
    ${cats.length ? `<div class="tags">${cats.map((x) => `<span class="tag">${esc(x.replace(/-/g, " "))}</span>`).join("")}</div>` : ""}
    ${gal.length ? `<h3 style="margin:4px 0 0">Gallery</h3><div class="gallery">${gal.slice(0, 8).map((g) => `<figure data-raw="${esc(g.raw_url || g.url)}" data-cap="${esc(g.title || "")}"><img src="${esc(g.url)}" alt="" loading="lazy">${g.title ? `<figcaption>${esc(g.title)}</figcaption>` : ""}</figure>`).join("")}</div>` : ""}
    <div class="links">${link(p.source_url, "Source code")}${link(p.issues_url, "Report a bug")}${link(p.wiki_url, "Wiki")}${link(p.discord_url, "Discord")}</div>`;
  body.querySelectorAll("[data-url]").forEach((b) => (b.onclick = () => call("open_url", { url: b.dataset.url })));
  body.querySelector("[data-install]").onclick = (e) => install(p.id, e.currentTarget);
  body.querySelectorAll("figure").forEach((f) => (f.onclick = () => {
    const lb = $("lightbox"); lb.querySelector("img").src = f.dataset.raw; lb.querySelector(".cap").textContent = f.dataset.cap; lb.classList.remove("hidden");
  }));
  markInstalled();
}

// ---------- remote play ----------
async function loadStream() {
  const s = await call("stream_status", {}, true).catch(() => null);
  renderStream(s);
  const st = state.settings.stream;
  $("sq-height").value = String(st.max_height); $("sq-fps").value = String(st.fps);
  $("sq-kbps").value = st.bitrate_kbps; $("sq-kbps-v").textContent = (st.bitrate_kbps / 1000).toFixed(1) + " Mb/s";
}
function renderStream(s) {
  const on = !!s?.running;
  $("st-off").classList.toggle("hidden", on); $("st-on").classList.toggle("hidden", !on);
  $("st-pill").textContent = on ? "Live" : "Off"; $("st-pill").className = "pill " + (on ? "ok" : "");
  $("tile-stream").textContent = on ? "Live" : "Off";
  if (!on) return;
  $("st-url").textContent = s.url || s.local_url;
  $("st-pin").textContent = s.pin;
  $("st-viewers").textContent = `${s.viewers} watching`;
  $("st-note").classList.toggle("hidden", !s.note);
  if (s.note) $("st-note").textContent = "Couldn't publish on the tailnet:\n" + s.note + "\n\nThe stream works on this PC at " + s.local_url;
}
$("st-start").onclick = async () => { $("st-start").disabled = true; try { renderStream(await call("stream_start")); } finally { $("st-start").disabled = false; } };
$("st-stop").onclick = async () => { await call("stream_stop"); renderStream(null); };
$("st-copy").onclick = () => { navigator.clipboard.writeText($("st-url").textContent); toast("Copied", "ok"); };
setInterval(() => { if ($("page-stream").classList.contains("active")) call("stream_status", {}, true).then((s) => { if (s.running) { s.note = null; $("st-viewers").textContent = `${s.viewers} watching`; } }).catch(() => {}); }, 3000);
async function saveStreamQuality() {
  const st = state.settings.stream;
  st.max_height = +$("sq-height").value; st.fps = +$("sq-fps").value; st.bitrate_kbps = +$("sq-kbps").value;
  $("sq-kbps-v").textContent = (st.bitrate_kbps / 1000).toFixed(1) + " Mb/s";
  await call("save_settings", { value: state.settings });
}
["sq-height", "sq-fps", "sq-kbps"].forEach((id) => ($(id).onchange = saveStreamQuality));
$("sq-kbps").oninput = () => ($("sq-kbps-v").textContent = (+$("sq-kbps").value / 1000).toFixed(1) + " Mb/s");

// ---------- lunar ----------
let lunarProfiles = [];
async function scanLunar() {
  $("lunar-list").innerHTML = `<div class="empty"><div class="spin" style="margin:auto"></div></div>`;
  try { lunarProfiles = await call("lunar_scan"); } catch { $("lunar-list").innerHTML = `<div class="empty">Lunar Client wasn't found on this PC.</div>`; return; }
  renderLunar();
}
function renderLunar() {
  const all = $("lunar-all").checked;
  const list = lunarProfiles.filter((p) => all || p.supported);
  $("lunar-list").innerHTML = list.map((p, i) => `
    <div class="card profile" data-i="${lunarProfiles.indexOf(p)}">
      <div class="row between"><div class="t">${esc(p.name)}</div><span class="pill ${p.supported ? "accent" : ""}">${esc(p.game_version || "unknown")}</span></div>
      <div class="row wrap"><span class="pill">${p.mods} mods</span><span class="pill">${p.worlds} worlds</span>${p.has_options ? '<span class="pill">settings</span>' : ""}${p.already_imported ? '<span class="pill ok">imported</span>' : ""}<span class="pill">${esc(p.other_loader || "Fabric")}</span></div>
      ${p.supported ? "" : `<label class="field"><span>Import as Minecraft</span><select>${state.versions.map((v) => `<option>${esc(v.id)}</option>`).join("")}</select></label><div class="small muted">Lunar didn't say which version this is. Mods made for one version usually won't load on another; worlds upgrade when opened.</div>`}
      <div><button class="btn sm primary">${p.already_imported ? "Import again" : "Import"}</button></div>
    </div>`).join("") || `<div class="empty">No Lunar profiles found. Turn on "Show other profiles too" to see the rest.</div>`;
  $("lunar-list").querySelectorAll(".profile").forEach((card) => {
    const p = lunarProfiles[+card.dataset.i];
    card.querySelector("button").onclick = async (e) => {
      const version = p.supported ? p.game_version : card.querySelector("select").value;
      const btn = e.target; btn.disabled = true;
      $("lunar-progress").classList.remove("hidden");
      try {
        const np = await call("lunar_import", { path: p.path, gameVersion: version });
        toast(`Imported ${p.name}. It's selected next to Play.`, "ok");
        await loadProfiles(); select(np.id); p.already_imported = true; renderLunar();
      } finally { btn.disabled = false; setTimeout(() => $("lunar-progress").classList.add("hidden"), 1500); }
    };
  });
}
$("lunar-scan").onclick = scanLunar;
$("lunar-all").onchange = async () => { if (!state.versions.length) await loadVersions(); renderLunar(); };

// ---------- accounts ----------
async function loadAccounts() {
  const accs = await call("list_accounts", {}, true).catch(() => []);
  state.signedIn = accs.length > 0; renderVanillaLock();
  const active = accs.find((a) => a.active) || accs[0];
  $("acct-name").textContent = active ? active.name : "No account";
  $("acct-kind").textContent = active ? "Microsoft" : "Sign in to play";
  const head = $("acct-head");
  head.onerror = () => { head.onerror = null; head.src = pixelIcon(active?.name || "player"); };
  head.src = active ? `https://mc-heads.net/avatar/${encodeURIComponent(active.id)}/64` : pixelIcon("signed-out");
  $("acc-list").innerHTML = accs.map((a) => `
    <div class="card profile ${a.active ? "selected" : ""}" data-id="${esc(a.id)}">
      <div class="row"><img src="https://mc-heads.net/avatar/${encodeURIComponent(a.id)}/64" width="40" height="40" style="border-radius:50%;image-rendering:pixelated" alt="" onerror="this.onerror=null;this.src=pixelIcon(${esc(JSON.stringify(a.name || a.id))})">
        <div><div class="t">${esc(a.name)}</div><div class="small muted">Microsoft account</div></div></div>
      <div class="row">${a.active ? '<span class="pill ok">In use</span>' : '<button class="btn sm primary" data-a="use">Use</button>'}<button class="btn sm danger" data-a="rm">Remove</button></div>
    </div>`).join("") || `<div class="empty">Not signed in yet.</div>`;
  $("acc-list").querySelectorAll(".profile").forEach((c) => {
    const id = c.dataset.id;
    c.querySelector('[data-a="use"]')?.addEventListener("click", async () => { await call("set_active_account", { id }); loadAccounts(); });
    c.querySelector('[data-a="rm"]').onclick = async () => { if (confirm("Remove this account from Gravity?")) { await call("remove_account", { id }); loadAccounts(); } };
  });
}
let msCancelled = false;
$("acc-ms").onclick = async () => {
  const code = await call("ms_login_start");
  msCancelled = false;
  $("ms-code").textContent = code.user_code; $("ms-uri").textContent = code.verification_uri;
  $("ms-dialog").showModal();
  try {
    const acc = await call("ms_login_finish", { code });
    if (!msCancelled) toast(`Signed in as ${acc.name}`, "ok");
  } catch {} finally { $("ms-dialog").close(); loadAccounts(); checkAllow(); }
};
// Mojang allowlist: after a refused sign-in, Gravity keeps retrying (hourly, in Rust)
// and shows a banner once Mojang accepts, until you finish signing in.
function agoSecs(t) {
  const m = Math.max(0, Math.round((Date.now() / 1000 - t) / 60));
  return m < 1 ? "just now" : m < 60 ? `${m} min ago` : m < 1440 ? `${Math.round(m / 60)} h ago` : `${Math.round(m / 1440)} d ago`;
}
function renderAllow(a) {
  state.allow = a;
  const ok = a.state === "approved";
  $("allow-banner").classList.toggle("hidden", !ok);
  if (ok) {
    $("allow-text").textContent = `Mojang approved Gravity. Sign in to play right here, no Lunar needed.`;
    $("allow-go").textContent = a.name ? `Sign in as ${a.name}` : "Sign in";
  }
  const note = a.state === "waiting" || a.error;
  $("allow-note").classList.toggle("hidden", !note);
  $("allow-note").querySelector(".spin").classList.toggle("hidden", a.state !== "waiting");
  $("allow-check").classList.toggle("hidden", a.state !== "waiting");
  if (note) $("allow-note-text").textContent = a.error && a.state !== "waiting" ? a.error
    : `Waiting for Mojang to approve Gravity. Your sign-in is saved and Gravity checks every hour (last check ${agoSecs(a.checked_at)}).${a.error ? ` ${a.error}` : ""}`;
  renderVanillaLock();
}
async function checkAllow(force = false) {
  try { renderAllow(await call("allowlist_check", { force }, true)); }
  catch { call("allowlist_status", {}, true).then(renderAllow).catch(() => {}); }
}
$("allow-go").onclick = async () => {
  const acc = await call("allowlist_finish");
  toast(`Signed in as ${acc.name}. You're all set!`, "ok");
  loadAccounts(); checkAllow();
};
$("allow-check").onclick = async (e) => {
  e.target.disabled = true;
  await checkAllow(true);
  e.target.disabled = false;
  if (state.allow?.state === "waiting") toast("Still waiting for Mojang");
};
$("ms-copy").onclick = () => navigator.clipboard.writeText($("ms-code").textContent);
$("ms-cancel").onclick = () => { msCancelled = true; $("ms-dialog").close(); };

// ---------- vanilla ----------
// Plain Minecraft through Gravity's own launcher (never Lunar), so it needs a real
// Minecraft sign-in: locked until Mojang allowlists Gravity's Azure app.
const FOOLS = { "25w14craftmine": "Craftmine", "24w14potato": "Poisonous Potato Update", "23w13a_or_b": "The Vote Update",
  "22w13oneblockatatime": "One Block at a Time", "20w14infinite": "Infinite dimensions", "3D Shareware v1.34": "3D Shareware",
  "1.RV-Pre1": "Trendy Update", "15w14a": "Love and Hugs Update" };
state.van = { list: null, filter: "all", snaps: false };
function renderVanillaLock() {
  const a = state.allow || {}, locked = !state.signedIn;
  $("van-lock").classList.toggle("hidden", !locked);
  if (locked) {
    const [t, d, b] = a.state === "approved"
      ? ["Mojang approved Gravity!", "Finish signing in to unlock Vanilla.", a.name ? `Sign in as ${a.name}` : "Sign in"]
      : a.state === "waiting"
        ? ["Locked until Mojang approves Gravity", "Vanilla uses Gravity's own launcher, which needs a Minecraft sign-in. Gravity checks every hour and unlocks this by itself.", "Check now"]
        : ["Sign in to play Vanilla", "Vanilla uses Gravity's own launcher, which needs a Minecraft sign-in. That works once Mojang approves Gravity.", "Sign in"];
    $("van-lock-t").textContent = t; $("van-lock-d").textContent = d; $("van-lock-go").textContent = b;
    $("van-lock-go").onclick = a.state === "approved" ? () => $("allow-go").click() : a.state === "waiting" ? (e) => $("allow-check").onclick(e) : () => go("accounts");
  }
  if (state.van?.list) renderVanilla();
}
async function loadVanilla() {
  try { state.van.list = await call("vanilla_versions", { snapshots: state.van.snaps }); }
  catch { $("van-list").innerHTML = `<div class="empty">Couldn't load Mojang's version list.</div>`; return; }
  renderVanilla();
}
function vanDate(t) { return new Date(t).toLocaleDateString(undefined, { year: "numeric", month: "short", day: "numeric" }); }
function renderVanilla() {
  const f = state.van.filter;
  const old = (v) => v.kind === "old_alpha" || v.kind === "old_beta";
  const list = state.van.list.filter((v) => f === "all" || v.kind === f || (f === "release" && v.kind === "snapshot") || (f === "old" && old(v)));
  $("van-list").innerHTML = list.map((v) => {
    const fool = v.kind === "april_fools";
    const why = !v.playable ? v.note : !state.signedIn ? "Needs a Microsoft sign-in" : "";
    return `<div class="van ${fool ? "fool" : ""} ${v.playable ? "" : "off"}" data-id="${esc(v.id)}">
      <div class="vi">${fool ? "?!" : esc(v.id.split(/[.-]/).slice(0, 2).join("."))}</div>
      <div class="grow"><div class="t">${esc(v.id)}${fool && FOOLS[v.id] ? ` <span class="muted small">${esc(FOOLS[v.id])}</span>` : ""}</div>
        <div class="small muted">${vanDate(v.release_time)}${{ snapshot: " · Snapshot", old_beta: " · Beta", old_alpha: " · Alpha" }[v.kind] || ""}${!v.playable ? ` · ${esc(v.note)}` : ""}</div></div>
      ${fool ? '<span class="pill warn">April Fools</span>' : ""}
      <button class="btn sm primary" data-a="play" ${why ? `disabled title="${esc(why)}"` : ""}>Play</button>
    </div>`;
  }).join("") || `<div class="empty">Nothing here.</div>`;
  $("van-list").querySelectorAll('[data-a="play"]').forEach((b) => b.onclick = async () => {
    const id = b.closest(".van").dataset.id;
    b.disabled = true; toast(`Starting Minecraft ${id}. The first start downloads the game.`);
    try { await call("vanilla_play", { version: id }); await loadProfiles(); } finally { b.disabled = false; }
  });
}
$("van-filter").querySelectorAll("button").forEach((b) => b.onclick = () => {
  $("van-filter").querySelectorAll("button").forEach((x) => x.classList.toggle("on", x === b));
  state.van.filter = b.dataset.v; if (state.van.list) renderVanilla();
});
$("van-snap").onchange = (e) => { state.van.snaps = e.target.checked; loadVanilla(); };

// ---------- AI + news ----------
const SPARK = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 3l1.8 4.7L18.5 9.5l-4.7 1.8L12 16l-1.8-4.7L5.5 9.5l4.7-1.8z"/></svg>`;
state.ai = { history: JSON.parse(localStorage.getItem("gravity-ai-chat") || "[]"), busy: false, models: null };
state.news = { items: [], filter: "all" };

// Small, safe markdown: escape everything first, then add formatting.
function md(src) {
  const blocks = String(src).replace(/\r/g, "").split(/```/);
  return blocks.map((b, i) => {
    if (i % 2) return `<pre><code>${esc(b.replace(/^\w*\n/, ""))}</code></pre>`;
    const inline = (t) => esc(t)
      .replace(/`([^`]+)`/g, "<code>$1</code>")
      .replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>")
      .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<i>$2</i>")
      .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, (m, t, u) => `<a href="#" data-url="${u}">${t}</a>`);
    const out = []; let list = null;
    for (const line of b.split("\n")) {
      const li = line.match(/^\s*(?:[-*•]|(\d+)[.)])\s+(.*)/);
      if (li) {
        const type = li[1] ? "ol" : "ul";
        if (!list || list.type !== type) { if (list) out.push(`</${list.type}>`); list = { type }; out.push(`<${type}>`); }
        out.push(`<li>${inline(li[2])}</li>`); continue;
      }
      if (list) { out.push(`</${list.type}>`); list = null; }
      const h = line.match(/^#{1,4}\s+(.*)/);
      if (h) out.push(`<h4>${inline(h[1])}</h4>`);
      else if (line.trim()) out.push(`<p>${inline(line)}</p>`);
    }
    if (list) out.push(`</${list.type}>`);
    return out.join("");
  }).join("");
}
function bindLinks(el) { el.querySelectorAll("[data-url]").forEach((a) => (a.onclick = (e) => { e.preventDefault(); call("open_url", { url: a.dataset.url }); })); }

const SUGGEST = ["Why did my game crash?", "What's new in the latest update?", "What changed in the newest snapshot?", "Will my mods work on the newest version?", "Give me a build idea with the new blocks"];
function renderChat() {
  const log = $("ai-log");
  if (!state.ai.history.length) {
    log.innerHTML = `<div class="ai-empty"><div class="orb"></div><b>Ask me anything about Minecraft</b>I read Mojang's latest news and patch notes, know which version and mods your profile has, and can read your game log when something breaks.
      <div class="chips">${SUGGEST.map((q) => `<button class="chip" data-q="${esc(q)}">${esc(q)}</button>`).join("")}</div></div>`;
    log.querySelectorAll("[data-q]").forEach((b) => (b.onclick = () => ask(b.dataset.q)));
    return;
  }
  log.innerHTML = state.ai.history.map((t) => msgHtml(t)).join("");
  bindLinks(log); log.scrollTop = log.scrollHeight;
}
function msgHtml(t) {
  if (t.role === "user") return `<div class="msg me"><div class="bubble">${esc(t.text).replace(/\n/g, "<br>")}</div></div>`;
  const meta = [t.model && `Model: ${esc(t.model)}`, t.sources?.length && `Read: ${t.sources.map(esc).join(", ")}`].filter(Boolean);
  return `<div class="msg bot ${t.error ? "err" : ""}"><div class="av">${SPARK}</div><div><div class="bubble">${t.error ? esc(t.text) : md(t.text)}</div>${meta.length ? `<div class="meta">${meta.map((m) => `<span>${m}</span>`).join("")}</div>` : ""}
    ${t.error && t.settings ? `<button class="btn sm" style="margin-top:6px" data-goto-settings>Open Settings</button>` : ""}</div></div>`;
}
function saveChat() { localStorage.setItem("gravity-ai-chat", JSON.stringify(state.ai.history.filter((t) => !t.error).slice(-40))); }

const SEND_ICON = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4"><path d="M5 12h13M13 6l6 6-6 6"/></svg>`;
const STOP_ICON = `<svg viewBox="0 0 24 24" fill="currentColor"><rect x="6" y="6" width="12" height="12" rx="2"/></svg>`;
function setBusy(on) {
  state.ai.busy = on;
  const b = $("ai-send"); b.innerHTML = on ? STOP_ICON : SEND_ICON; b.title = on ? "Stop waiting" : "Send (Enter)";
  b.classList.toggle("stop", on);
  clearInterval(state.ai.timer);
  if (on) {
    const t0 = Date.now();
    state.ai.timer = setInterval(() => {
      const el = $("ai-wait"); if (!el) return;
      const s = Math.round((Date.now() - t0) / 1000);
      el.textContent = s < 5 ? "" : s < 40 ? `Waiting for the answer… ${s}s` : `Still waiting… ${s}s (update questions carry news, so they take longer)`;
    }, 1000);
  }
}
async function ask(q) {
  if (state.ai.busy) {
    // Stop: forget the pending answer (the server finishes on its own).
    state.ai.req = null; setBusy(false);
    state.ai.history.push({ role: "assistant", text: "Stopped waiting for that answer.", error: true });
    renderChat(); return;
  }
  q = (q ?? $("ai-q").value).trim();
  if (!q) return;
  const req = {}; state.ai.req = req;
  setBusy(true);
  try {
    $("ai-q").value = ""; growBox();
    const history = state.ai.history.filter((t) => !t.error).map(({ role, text }) => ({ role, text: String(text) }));
    state.ai.history.push({ role: "user", text: q }); renderChat();
    const log = $("ai-log");
    log.insertAdjacentHTML("beforeend", `<div class="msg bot" id="ai-typing"><div class="av">${SPARK}</div><div><div class="bubble"><span class="typing"><i></i><i></i><i></i></span></div><div class="meta" id="ai-wait"></div></div></div>`);
    log.scrollTop = log.scrollHeight;
    let entry;
    try {
      const withLog = state.ai.withLog || /^why did my game crash\?$/i.test(q);
      state.ai.withLog = false; $("ai-log-btn").classList.remove("on");
      const a = await call("ai_ask", { question: q, history, profileId: state.selected || null, withLog }, true);
      entry = { role: "assistant", text: a.text, model: a.model, sources: a.sources };
    } catch (e) {
      const text = String(e?.message || e);
      entry = { role: "assistant", text, error: true, settings: /Settings|token/i.test(text) };
    }
    if (state.ai.req !== req) return; // stopped or a newer question
    state.ai.history.push(entry);
  } catch (e) {
    state.ai.history.push({ role: "assistant", text: "Something went wrong in Gravity: " + String(e?.message || e), error: true });
  } finally {
    if (state.ai.req === req) {
      state.ai.req = null; setBusy(false); saveChat();
      try { renderChat(); } catch { $("ai-log").innerHTML = ""; }
      $("ai-log").querySelector("[data-goto-settings]")?.addEventListener("click", () => go("settings"));
      $("ai-q").focus();
    }
  }
}
$("ai-log-btn").onclick = () => {
  state.ai.withLog = !state.ai.withLog;
  $("ai-log-btn").classList.toggle("on", state.ai.withLog);
  if (state.ai.withLog) $("ai-q").focus();
};
function growBox() { const t = $("ai-q"); t.style.height = "auto"; t.style.height = Math.min(t.scrollHeight, 160) + "px"; t.classList.toggle("scroll", t.scrollHeight > 160); }
$("ai-q").oninput = growBox;
$("ai-q").onkeydown = (e) => { if (e.key === "Enter" && !e.shiftKey && !e.isComposing) { e.preventDefault(); ask(); } };
$("ai-form").onsubmit = (e) => { e.preventDefault(); ask(); };
$("ai-new").onclick = () => { state.ai.history = []; saveChat(); renderChat(); };

async function loadModels() {
  $("ai-think").checked = !!state.settings.ai.think;
  const sel = $("ai-model"), cur = state.settings.ai.model;
  const fill = (list) => { sel.innerHTML = [...new Set([cur, ...list].filter(Boolean))].map((m) => `<option ${m === cur ? "selected" : ""}>${esc(m)}</option>`).join(""); };
  fill([]);
  if (!state.settings.ai.has_token) return;
  if (!state.ai.models) state.ai.models = await call("ai_models", {}, true).catch(() => []);
  fill(state.ai.models);
}
$("ai-think").onchange = async (e) => { state.settings.ai.think = e.target.checked; await call("save_settings", { value: state.settings }, true); toast(e.target.checked ? "Thinking on: better on hard questions, slower" : "Thinking off: quick answers"); };
$("ai-model").onchange = async (e) => { state.settings.ai.model = e.target.value; await call("save_settings", { value: state.settings }, true); };

async function loadNews(force = false) {
  const box = $("news-list");
  if (force || !state.news.items.length) {
    box.innerHTML = `<div class="empty"><div class="spin" style="margin:auto"></div></div>`;
    try { state.news.items = await call("news_list", {}, true); }
    catch { box.innerHTML = `<div class="empty">Couldn't load Minecraft news. Check your internet connection.</div>`; return; }
  }
  renderNews();
}
const kindName = { news: "News", release: "Release", snapshot: "Snapshot" };
function renderNews() {
  const list = state.news.items.filter((n) => state.news.filter === "all" || n.kind === state.news.filter).slice(0, 40);
  $("news-list").innerHTML = list.map((n, i) => `
    <div class="ncard ${i > 2 && n.kind === "snapshot" ? "small" : ""}" data-id="${esc(n.id)}" style="animation-delay:${Math.min(i, 12) * 30}ms">
      ${n.image ? `<div class="img" style="background-image:url('${esc(n.image)}')"></div>` : ""}
      <div class="b"><div class="k"><span class="tag ${n.kind}">${kindName[n.kind] || n.kind}</span>${esc(n.date)}</div>
        <div class="t">${esc(n.title)}</div><div class="d">${esc(n.text)}</div>
        <button class="btn sm ask" data-ask>Ask about this</button></div>
    </div>`).join("") || `<div class="empty">Nothing here.</div>`;
  $("news-list").querySelectorAll(".ncard").forEach((el) => {
    const n = state.news.items.find((x) => x.id === el.dataset.id);
    el.querySelector("[data-ask]").onclick = (e) => { e.stopPropagation(); ask(`Tell me about "${n.title}"${n.version ? ` (version ${n.version})` : ""}. What's in it and what does it mean for me?`); };
    el.onclick = () => (n.content_path ? openNotes(n) : n.link && call("open_url", { url: n.link }));
  });
}
$("news-filter").onclick = (e) => { const v = e.target.closest("button")?.dataset.v; if (v) { state.news.filter = v; setSeg("news-filter", v); renderNews(); } };
$("news-refresh").onclick = () => loadNews(true);

async function openNotes(n) {
  const body = $("drawer-body");
  $("drawer").style.setProperty("--c", "var(--accent)");
  body.innerHTML = `<div class="cover" ${n.image ? `style="background-image:url('${esc(n.image)}')"` : ""}></div>
    <div class="inner"><div class="k small muted">${kindName[n.kind] || ""} · ${esc(n.date)}</div><h2>${esc(n.title)}</h2>
      <div class="row"><button class="btn primary" data-ask>Ask AI about this</button></div><div class="notes"><div class="spin" style="margin:20px auto"></div></div></div>`;
  $("drawer").classList.add("on"); $("drawer-scrim").classList.add("on"); $("drawer").scrollTop = 0;
  body.querySelector("[data-ask]").onclick = () => { closeDrawer(); go("ai"); ask(`Summarize what changed in ${n.title}${n.version ? ` (${n.version})` : ""}.`); };
  try {
    const text = await call("news_notes", { id: n.id }, true);
    body.querySelector(".notes").innerHTML = esc(text).replace(/^### (.*)$/gm, "<h3>$1</h3>");
  } catch (e) { body.querySelector(".notes").textContent = String(e); }
}

function loadAi() { renderChat(); loadNews(); loadModels(); $("ai-q").focus(); }

// ---------- Gravity's own updates ----------
// Gravity is built from its source folder; an update is that folder having
// changed since this build. Update runs scripts/install.ps1 in its own window.
state.upd = { later: 0, busy: false, s: null };
async function checkUpdate() {
  const s = await call("app_update_status", {}, true).catch(() => null);
  if (s) renderUpdate(s);
}
function renderUpdate(s) {
  state.upd.s = s;
  // The preview shows what a public user who's up to date sees.
  if (state.preview) return renderGithubUpdate({ state: "current", version: s.version });
  if (state.edition === "public") return renderGithubUpdate(s);
  $("upd-files").querySelector("summary").textContent = "What changed";
  const n = s.changed_count, files = `${n} file${n === 1 ? "" : "s"}`;
  // Wait for edits to settle before offering the update.
  const settled = !s.last_change || Date.now() / 1000 - s.last_change > 90;
  const ready = s.state === "ready";
  $("upd-banner").classList.toggle("hidden", !(ready && settled && !state.upd.busy && Date.now() > state.upd.later));
  $("upd-text").textContent = `${files} changed in Gravity's source since this build (${agoSecs(s.built)}). Updating takes about a minute: Gravity closes and opens again by itself.`;
  $("upd-ver").textContent = `Gravity ${s.version}`;
  $("upd-state").textContent = {
    current: `Up to date · built ${agoSecs(s.built)} from ${s.source}`,
    ready: `${files} changed since this build (${agoSecs(s.built)})${settled ? "" : " · still being edited"}`,
    dev: `Development build (running from cargo), so there's nothing to update here`,
    no_source: `Gravity's source folder isn't at ${s.source} any more, so it can't update itself`,
  }[s.state] || s.state;
  $("upd-go2").classList.toggle("hidden", !ready);
  $("upd-go2").disabled = state.upd.busy;
  $("upd-files").classList.toggle("hidden", !n);
  $("upd-list").innerHTML = s.changed.map((f) => `<div>${esc(f)}</div>`).join("") + (n > s.changed.length ? `<div>and ${n - s.changed.length} more</div>` : "");
}
// The public edition updates from GitHub Releases.
function renderGithubUpdate(s) {
  const ready = s.state === "ready";
  $("upd-banner").classList.toggle("hidden", !(ready && !state.upd.busy && Date.now() > state.upd.later));
  $("upd-text").textContent = `Gravity ${s.new_version} is out (you have ${s.version}). It downloads, installs and opens again by itself.`;
  $("upd-ver").textContent = `Gravity ${s.version}`;
  $("upd-state").textContent = {
    current: "Up to date · updates come from GitHub",
    ready: `Gravity ${s.new_version} is ready to install`,
    offline: "Couldn't reach GitHub to check for updates",
    test: "Test build · it doesn't update itself",
  }[s.state] || s.state;
  $("upd-go2").classList.toggle("hidden", !ready);
  $("upd-go2").disabled = state.upd.busy;
  $("upd-files").classList.toggle("hidden", !(ready && s.notes));
  $("upd-files").querySelector("summary").textContent = "What's new";
  $("upd-list").textContent = s.notes || "";
}
async function startUpdate() {
  if (state.upd.busy) return;
  state.upd.busy = true; $("upd-go").disabled = $("upd-go2").disabled = true;
  try {
    if (state.edition === "public") {
      toast("Downloading the update. Gravity closes and opens again when it's installed.", "ok");
      await call("app_update_start");
      $("upd-banner").classList.add("hidden");
      state.upd.busy = false; $("upd-go").disabled = $("upd-go2").disabled = false;
      return;
    }
    await call("app_update_start");
    $("upd-banner").classList.add("hidden");
    toast("Building the update in a new window. Gravity closes and opens again when it's ready.", "ok");
    // If the build fails, its window says why; let you try again later.
    setTimeout(() => { state.upd.busy = false; $("upd-go").disabled = false; checkUpdate(); }, 10 * 60 * 1000);
  } catch {
    state.upd.busy = false; $("upd-go").disabled = $("upd-go2").disabled = false;
  }
}
$("upd-go").onclick = $("upd-go2").onclick = startUpdate;
$("upd-later").onclick = () => { state.upd.later = Date.now() + 6 * 3600 * 1000; $("upd-banner").classList.add("hidden"); };
$("upd-check").onclick = async () => { $("upd-state").textContent = "Checking…"; await checkUpdate(); };

// The public edition has no Play button in the sidebar: the controls live on the Play page instead.
function placePlay(inHero) {
  const to = $(inHero ? "hero-actions" : "side-play");
  ["play-progress", "profile-pick", "play-btn", "continue-btn", "stop-btn"].forEach((id) => to.appendChild($(id)));
}

// ---------- public edition preview (personal edition only) ----------
// Puts the public edition's look over this one; the backend stays personal.
function setPreview(on) {
  state.preview = on;
  document.body.classList.toggle("edition-public", on);
  placePlay(on);
  $("preview-bar").classList.toggle("hidden", !on);
  if (state.upd.s) renderUpdate(state.upd.s);
  refreshStatus();
  state.disc.offset = 0; state.disc.cat = state.disc.kind === "modpack" ? "foryou" : ""; renderKind();
  go(on ? "mods" : "settings");
}
$("preview-public").onclick = () => setPreview(true);
$("preview-exit").onclick = () => setPreview(false);

// ---------- settings ----------
function loadSettingsForm() {
  const s = state.settings;
  $("set-mem").value = s.memory_mb; $("set-mem-v").textContent = (s.memory_mb / 1024).toFixed(1) + " GB";
  $("set-jvm").value = s.jvm_args; $("set-after").value = s.after_launch; $("set-snap").checked = s.show_snapshots; $("set-lunar").checked = s.play_with_lunar; $("set-auto-mods").checked = s.auto_update_mods;
  $("set-client").value = s.ms_client_id;
  $("set-ai-url").value = s.ai.url; $("set-ai-models").value = s.ai.models_url; $("set-ai-model").value = s.ai.model;
  $("set-ai-has").textContent = s.ai.has_token ? "(saved)" : "(none yet)"; $("set-ai-token").value = "";
  $("set-cf-has").textContent = s.has_curseforge_key ? "(saved)" : "(none yet)"; $("set-cf-key").value = "";
  checkUpdate();
}
$("set-cf-key-save").onclick = async () => {
  const k = $("set-cf-key").value.trim(); if (!k) return toast("Paste the key first");
  await call("set_curseforge_key", { key: k }); $("set-cf-key").value = "";
  state.settings.has_curseforge_key = true; $("set-cf-has").textContent = "(saved)"; toast("CurseForge key saved", "ok");
};
$("set-cf-console").onclick = (e) => { e.preventDefault(); call("open_url", { url: "https://console.curseforge.com/" }); };
$("set-ai-token-save").onclick = async () => {
  const t = $("set-ai-token").value.trim(); if (!t) return toast("Paste the token first");
  await call("set_ai_token", { token: t }); $("set-ai-token").value = "";
  state.settings.ai.has_token = true; state.ai.models = null; $("set-ai-has").textContent = "(saved)"; toast("AI token saved", "ok");
};
$("set-mem").oninput = () => ($("set-mem-v").textContent = (+$("set-mem").value / 1024).toFixed(1) + " GB");
$("set-save").onclick = async () => {
  const s = state.settings;
  s.memory_mb = +$("set-mem").value; s.jvm_args = $("set-jvm").value; s.after_launch = $("set-after").value;
  const snapChanged = s.show_snapshots !== $("set-snap").checked;
  s.show_snapshots = $("set-snap").checked; s.play_with_lunar = $("set-lunar").checked; s.auto_update_mods = $("set-auto-mods").checked; s.ms_client_id = $("set-client").value.trim();
  s.ai.url = $("set-ai-url").value.trim() || s.ai.url; s.ai.models_url = $("set-ai-models").value.trim() || s.ai.models_url; s.ai.model = $("set-ai-model").value.trim(); state.ai.models = null;
  await call("save_settings", { value: s }); toast("Settings saved", "ok"); await loadLunarLaunch(); refreshStatus();
  if (snapChanged) loadVersions();
};

// ---------- start ----------
(async () => {
  state.settings = await call("get_settings");
  state.edition = (await call("app_info", {}, true).catch(() => null))?.edition || "personal";
  const personal = state.edition !== "public";
  if (!personal) {
    document.body.classList.add("edition-public");
    placePlay(true);
    // Play through Lunar is personal-only.
    state.settings.play_with_lunar = false;
  }
  renderKind();
  await loadLunarLaunch();
  let themeSave;
  Theme.init(state.settings.theme, state.settings.saved_themes, (theme, saved) => {
    state.settings.theme = theme;
    if (saved) state.settings.saved_themes = saved;
    clearTimeout(themeSave); themeSave = setTimeout(() => call("save_settings", { value: state.settings }, true), 300);
  });
  await loadProfiles();
  go("play");
  if (personal) call("lunar_sync_all", {}, true).then(async (lines) => {
    if (!lines.length) return;
    lines.forEach((l) => toast(l, /couldn't/.test(l) ? "bad" : "ok"));
    await loadProfiles();
  }).catch(() => {});
  loadAccounts();
  checkAllow();
  setInterval(checkAllow, 10 * 60 * 1000);
  if (state.settings.auto_update_mods && profile()) call("auto_update_mods", { profileId: profile().id }, true).then((r) => showAuto(r, true)).catch(() => {});
  checkUpdate();
  // The source folder is checked often; GitHub every few hours.
  setInterval(checkUpdate, (personal ? 2 : 180) * 60 * 1000);
  loadVersions();
  refreshStatus();
  if (personal) call("stream_status", {}, true).then(renderStream).catch(() => {});
  setInterval(refreshStatus, 4000);
})();
