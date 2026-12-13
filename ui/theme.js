// Theme engine: a theme is plain JSON, applied as CSS variables + body classes.
const Theme = (() => {
  const base = {
    name: "Nebula",
    accent: "#8b5cf6", accent2: "#22d3ee",
    bgType: "linear", bgAngle: 135,
    bgStops: [{ c: "#0b0820", p: 0 }, { c: "#1a1040", p: 45 }, { c: "#071a2a", p: 100 }],
    animate: true, animSpeed: 18,
    panel: "#14121f", panelOpacity: 0.72, blur: 18,
    text: "#eceaf6", radius: 14, font: "Segoe UI Variable", glow: 0.5,
    buttonStyle: "gradient", compact: false, sidebarRight: false, showIcons: true,
  };
  const P = (name, accent, accent2, stops, extra = {}) =>
    ({ ...base, name, accent, accent2, bgStops: stops.map((c, i) => ({ c, p: Math.round(i * 100 / (stops.length - 1)) })), ...extra });
  const presets = [
    { ...base },
    P("Sunset", "#ff6a3d", "#ff3d77", ["#1a0710", "#3b0f1f", "#24060f"], { bgAngle: 160 }),
    P("Ocean", "#0ea5e9", "#22d3ee", ["#03101d", "#062a44", "#021019"], { bgAngle: 200 }),
    P("Emerald", "#10b981", "#a3e635", ["#04140d", "#0a2a1b", "#050f0a"]),
    P("Sakura", "#f472b6", "#fda4af", ["#1c0b16", "#331427", "#170812"], { bgType: "radial" }),
    P("Aurora", "#22d3ee", "#a78bfa", ["#020617", "#0f3b3a", "#1e1b4b", "#020617"], { animSpeed: 10 }),
    P("Ember", "#f59e0b", "#ef4444", ["#140a02", "#2b1205", "#0c0502"], { bgType: "conic", bgAngle: 220 }),
    P("Mono", "#e5e5e5", "#8a8a8a", ["#0a0a0a", "#171717", "#0a0a0a"], { glow: 0.15, buttonStyle: "solid", panel: "#161616", animate: false }),
    P("Synthwave", "#f0abfc", "#38bdf8", ["#12002b", "#3b0764", "#0c4a6e"], { bgAngle: 180, glow: 0.9 }),
  ];
  let current = { ...base };
  let onChange = () => {};

  const hexToRgb = (h) => { const n = parseInt(h.replace("#", "").slice(0, 6), 16); return [n >> 16 & 255, n >> 8 & 255, n & 255]; };
  function bgCss(t, stops = t.bgStops) {
    const s = [...stops].sort((a, b) => a.p - b.p).map((x) => `${x.c} ${x.p}%`).join(", ");
    if (t.bgType === "radial") return `radial-gradient(circle at 30% 20%, ${s})`;
    if (t.bgType === "conic") return `conic-gradient(from ${t.bgAngle}deg at 50% 50%, ${s}, ${stops[0].c})`;
    return `linear-gradient(${t.bgAngle}deg, ${s})`;
  }

  function apply(t = current) {
    const r = document.documentElement.style;
    const [pr, pg, pb] = hexToRgb(t.panel);
    r.setProperty("--accent", t.accent);
    r.setProperty("--accent-2", t.accent2);
    r.setProperty("--bg", bgCss(t));
    r.setProperty("--panel", `rgba(${pr}, ${pg}, ${pb}, ${t.panelOpacity})`);
    r.setProperty("--panel-solid", t.panel);
    r.setProperty("--blur", t.blur + "px");
    r.setProperty("--radius", t.radius + "px");
    r.setProperty("--text", t.text);
    const [tr, tg, tb] = hexToRgb(t.text);
    r.setProperty("--muted", `rgba(${tr}, ${tg}, ${tb}, .6)`);
    r.setProperty("--font", `"${t.font}", "Segoe UI", system-ui, sans-serif`);
    r.setProperty("--glow", t.glow);
    r.setProperty("--anim-speed", t.animSpeed + "s");
    const b = document.body.classList;
    b.toggle("anim-bg", !!t.animate);
    b.toggle("compact", !!t.compact);
    b.toggle("sidebar-right", !!t.sidebarRight);
    b.toggle("no-icons", !t.showIcons);
    b.toggle("btn-solid", t.buttonStyle === "solid");
    b.toggle("btn-outline", t.buttonStyle === "outline");
  }

  function set(t, save = true) {
    current = { ...base, ...t, bgStops: (t.bgStops || base.bgStops).map((s) => ({ ...s })) };
    apply();
    syncEditor();
    if (save) onChange(current);
  }
  function patch(p) { set({ ...current, ...p }); }

  // ---- editor ----
  let saved = [];
  function renderPresets() {
    const box = document.getElementById("presets");
    box.innerHTML = "";
    [...presets, ...saved].forEach((t, i) => {
      const el = document.createElement("div");
      el.className = "preset" + (t.name === current.name ? " on" : "");
      el.style.background = `${bgCss(t)}`;
      el.innerHTML = `<span style="position:absolute;inset:auto 8px 30px auto;width:26px;height:26px;border-radius:50%;background:linear-gradient(135deg,${t.accent},${t.accent2})"></span>${escapeHtml(t.name)}`;
      if (i >= presets.length) {
        const x = document.createElement("span"); x.className = "x"; x.textContent = "✕"; x.title = "Delete preset";
        x.onclick = (e) => { e.stopPropagation(); saved = saved.filter((s) => s !== t); onChange(current, saved); renderPresets(); };
        el.appendChild(x);
      }
      el.onclick = () => set(t);
      box.appendChild(el);
    });
  }

  function renderStops() {
    const box = document.getElementById("stops");
    box.innerHTML = "";
    current.bgStops.forEach((s, i) => {
      const row = document.createElement("div"); row.className = "stop";
      row.innerHTML = `<input type="color" value="${s.c}"><input type="range" min="0" max="100" value="${s.p}"><span class="small muted">${s.p}%</span><button class="btn sm icon" title="Remove">✕</button>`;
      const [c, p, lbl, rm] = row.children;
      c.oninput = () => { current.bgStops[i].c = c.value; live(); };
      p.oninput = () => { current.bgStops[i].p = +p.value; lbl.textContent = p.value + "%"; live(); };
      rm.disabled = current.bgStops.length <= 2;
      rm.onclick = () => { current.bgStops.splice(i, 1); patch({}); };
      box.appendChild(row);
    });
    document.getElementById("gradbar").style.background = bgCss({ ...current, bgType: "linear", bgAngle: 90 });
  }

  let saveTimer;
  function live() {
    apply(); renderStopsBarOnly();
    clearTimeout(saveTimer); saveTimer = setTimeout(() => onChange(current), 400);
  }
  function renderStopsBarOnly() {
    document.getElementById("gradbar").style.background = bgCss({ ...current, bgType: "linear", bgAngle: 90 });
    document.getElementById("pv-bg").style.background = bgCss(current);
  }

  function syncEditor() {
    document.querySelectorAll("[data-th]").forEach((el) => {
      const v = current[el.dataset.th];
      if (el.type === "checkbox") el.checked = !!v;
      else el.value = v;
    });
    document.querySelectorAll("[data-seg]").forEach((seg) => {
      seg.querySelectorAll("button").forEach((b) => b.classList.toggle("on", b.dataset.v === current[seg.dataset.seg]));
    });
    document.getElementById("angle-v").textContent = current.bgAngle + "°";
    renderStops(); renderPresets(); renderStopsBarOnly();
    const tile = document.getElementById("tile-theme"); if (tile) tile.textContent = current.name;
  }

  function bindEditor() {
    document.querySelectorAll("[data-th]").forEach((el) => {
      const key = el.dataset.th;
      const ev = el.tagName === "SELECT" || el.type === "checkbox" ? "change" : "input";
      el.addEventListener(ev, () => {
        let v = el.type === "checkbox" ? el.checked : el.type === "range" ? +el.value : el.value;
        if (el.type === "text" && !/^#[0-9a-f]{6}$/i.test(v)) return; // wait for a full hex color
        current[key] = v;
        if (current.name && !current.name.endsWith("*") && !["compact", "sidebarRight", "showIcons"].includes(key)) current.name = current.name + "*";
        document.querySelectorAll(`[data-th="${key}"]`).forEach((o) => { if (o !== el && o.type !== "checkbox") o.value = v; });
        if (key === "bgAngle") document.getElementById("angle-v").textContent = v + "°";
        live();
      });
    });
    document.querySelectorAll("[data-seg]").forEach((seg) => {
      seg.querySelectorAll("button").forEach((b) => b.onclick = () => patch({ [seg.dataset.seg]: b.dataset.v }));
    });
    document.getElementById("stop-add").onclick = () => {
      const s = current.bgStops; const last = s[s.length - 1];
      s.push({ c: last ? last.c : "#222244", p: 100 }); patch({});
    };
    document.getElementById("stop-shuffle").onclick = () => {
      const h = Math.random() * 360, rnd = (l, d) => hsl((h + d) % 360, 55, l);
      patch({ name: "Random", accent: hsl(h, 85, 62), accent2: hsl((h + 60) % 360, 85, 60),
        bgStops: [{ c: rnd(6, 0), p: 0 }, { c: rnd(14, 30), p: 50 }, { c: rnd(7, 60), p: 100 }], bgAngle: Math.round(Math.random() * 360) });
    };
    document.getElementById("th-reset").onclick = () => set(presets[0]);
    document.getElementById("th-save").onclick = () => {
      const name = prompt("Name this preset", current.name.replace(/\*$/, "")); if (!name) return;
      current.name = name; saved = saved.filter((s) => s.name !== name); saved.push({ ...current, bgStops: current.bgStops.map((s) => ({ ...s })) });
      onChange(current, saved); renderPresets();
    };
    document.getElementById("th-export").onclick = async () => {
      await navigator.clipboard.writeText(JSON.stringify(current, null, 2)); toast("Theme copied to the clipboard", "ok");
    };
    document.getElementById("th-import").onclick = async () => {
      try { const t = JSON.parse(await navigator.clipboard.readText()); if (!t.accent) throw 0; set(t); toast("Theme loaded", "ok"); }
      catch { toast("The clipboard doesn't hold a Gravity theme", "bad"); }
    };
  }

  function hsl(h, s, l) {
    s /= 100; l /= 100;
    const k = (n) => (n + h / 30) % 12, a = s * Math.min(l, 1 - l);
    const f = (n) => Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)))));
    return "#" + [f(0), f(8), f(4)].map((x) => x.toString(16).padStart(2, "0")).join("");
  }

  return {
    init(theme, savedThemes, changed) {
      saved = savedThemes || []; onChange = changed;
      bindEditor();
      set(theme && theme.accent ? theme : base, false);
    },
    current: () => current,
    saved: () => saved,
  };
})();

function escapeHtml(s) {
  return String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
