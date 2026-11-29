"use strict";

// ------------------------------------------------------------------------------------------------ icons

const ICONS = {
  settings: '<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2z"/><circle cx="12" cy="12" r="3"/>',
  layers: '<path d="M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z"/><path d="m22 17.65-9.17 4.16a2 2 0 0 1-1.66 0L2 17.65"/><path d="m22 12.65-9.17 4.16a2 2 0 0 1-1.66 0L2 12.65"/>',
  contrast: '<circle cx="12" cy="12" r="8.5"/><path d="M18.01 5.99A8.5 8.5 0 0 1 5.99 18.01z" fill="currentColor"/>',
  panel: '<rect width="18" height="16" x="3" y="4" rx="2.5"/><path d="M9 4v16"/>',
  search: '<circle cx="11" cy="11" r="7.5"/><path d="m20.5 20.5-4.2-4.2"/>',
  playdot: '<circle cx="12" cy="12" r="9"/><path d="M10.2 8.6v6.8l5.2-3.4z"/>',
  playdotOn: '<circle cx="12" cy="12" r="10" fill="currentColor" stroke="none"/><path d="M10 7.9v8.2l6.3-4.1z" fill="var(--blue-ink)" stroke="none"/>',
  box: '<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>',
  file: '<path d="M15 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V7z"/><path d="M14 2v4a2 2 0 0 0 2 2h4"/><path d="M16 13H8"/><path d="M16 17H8"/><path d="M10 9H8"/>',
  wrench: '<path d="M14.7 6.3a1 1 0 0 0 0 1.4l1.6 1.6a1 1 0 0 0 1.4 0l3.77-3.77a6 6 0 0 1-7.94 7.94l-6.91 6.91a2.12 2.12 0 0 1-3-3l6.91-6.91a6 6 0 0 1 7.94-7.94l-3.76 3.76z"/>',
  chevron: '<path d="m18 15-6-6-6 6"/>',
  history: '<path d="M3 12a9 9 0 1 0 9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"/><path d="M3 3v5h5"/><path d="M12 7v5l4 2"/>',
  bookmark: '<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2z"/>',
  flame: '<path d="M8.5 14.5A2.5 2.5 0 0 0 11 12c0-1.38-.5-2-1-3-1.07-2.14-.22-4.05 2-6 .5 2.5 2 4.9 4 6.5 2 1.6 3 3.5 3 5.5a7 7 0 1 1-14 0c0-1.15.43-2.29 1-3a2.5 2.5 0 0 0 2.5 2.5z"/>',
  archive: '<rect width="20" height="5" x="2" y="3" rx="1"/><path d="M4 8v11a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8"/><path d="M10 12h4"/>',
  folder: '<path d="m6 14 1.5-2.9A2 2 0 0 1 9.24 10H20a2 2 0 0 1 1.94 2.5l-1.54 6a2 2 0 0 1-1.95 1.5H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h3.9a2 2 0 0 1 1.69.9l.81 1.2a2 2 0 0 0 1.67.9H18a2 2 0 0 1 2 2v2"/>',
  pin: '<path d="M12 2a7.6 7.6 0 0 0-7.6 7.6c0 5.3 6.1 11.5 6.9 12.2a1 1 0 0 0 1.4 0c.8-.7 6.9-6.9 6.9-12.2A7.6 7.6 0 0 0 12 2z" fill="currentColor" stroke="none"/><circle cx="12" cy="9.6" r="2.9" fill="var(--card)" stroke="none"/>',
  play: '<path d="M7 4.5v15a1 1 0 0 0 1.5.86l12.4-7.5a1 1 0 0 0 0-1.72L8.5 3.64A1 1 0 0 0 7 4.5z"/>',
  alert: '<path d="m21.73 18-8-14a2 2 0 0 0-3.48 0l-8 14A2 2 0 0 0 4 21h16a2 2 0 0 0 1.73-3"/><path d="M12 9v4"/><path d="M12 17h.01"/>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',
  x: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
  copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  refresh: '<path d="M3 12a9 9 0 0 1 9-9 9.75 9.75 0 0 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/><path d="M21 12a9 9 0 0 1-9 9 9.75 9.75 0 0 1-6.74-2.74L3 16"/><path d="M8 16H3v5"/>',
  stop: '<rect width="12" height="12" x="6" y="6" rx="2"/>',
  wand: '<path d="m21.64 3.64-1.28-1.28a1.21 1.21 0 0 0-1.72 0L2.36 18.64a1.21 1.21 0 0 0 0 1.72l1.28 1.28a1.2 1.2 0 0 0 1.72 0L21.64 5.36a1.2 1.2 0 0 0 0-1.72"/><path d="m14 7 3 3"/><path d="M5 6v4"/><path d="M19 14v4"/><path d="M10 2v2"/><path d="M7 8H3"/><path d="M21 16h-4"/><path d="M11 3H9"/>',
  git: '<circle cx="12" cy="12" r="3"/><path d="M3 12h6"/><path d="M15 12h6"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/>',
  pencil: '<path d="M21.17 6.81a1 1 0 0 0-3.99-3.99L3.84 16.17a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.62l4.35-1.32a2 2 0 0 0 .83-.5z"/>',
};

const icon = (name, cls = "") => `<svg class="i ${cls}" viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] || ""}</svg>`;

function paintIcons(root = document) {
  root.querySelectorAll("[data-icon]").forEach((el) => { el.innerHTML = icon(el.dataset.icon); el.removeAttribute("data-icon"); });
  root.querySelectorAll("svg[data-icon-inline]").forEach((el) => {
    el.setAttribute("viewBox", "0 0 24 24");
    el.innerHTML = ICONS[el.dataset.iconInline];
  });
}

// ------------------------------------------------------------------------------------------------ helpers

const $ = (sel, root = document) => root.querySelector(sel);
const esc = (s) => String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
const PRESETS = { "series-s": "Series S", "series-x-1080": "Series X 1080" };
const DLSS = ["off", "dlaa", "quality", "balanced", "performance"];
const dlssLabel = (m) => (m === "off" ? "DLSS off" : m === "dlaa" ? "DLAA" : "DLSS " + m[0].toUpperCase() + m.slice(1));
const fmtInt = (n) => (n == null ? "-" : Math.round(n).toLocaleString("en-GB"));
const fmtFps = (n) => (n == null ? "-" : n >= 100 ? Math.round(n).toString() : n.toFixed(1));
const fmtMB = (b) => (b / 1048576).toFixed(1) + " MB";
const pad2 = (n) => String(n).padStart(2, "0");
function fmtDur(s) {
  if (s == null) return "-";
  s = Math.round(s);
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), x = s % 60;
  return h ? `${h}h ${pad2(m)}m` : m ? `${m}m ${pad2(x)}s` : `${x}s`;
}
function fmtWhen(iso, withDay = true) {
  const d = new Date(iso);
  if (isNaN(d)) return "";
  const t = `${pad2(d.getHours())}:${pad2(d.getMinutes())}`;
  if (!withDay) return t;
  const today = new Date();
  const y = new Date(); y.setDate(today.getDate() - 1);
  if (d.toDateString() === today.toDateString()) return "Today " + t;
  if (d.toDateString() === y.toDateString()) return "Yesterday " + t;
  return d.toLocaleDateString("en-GB", { weekday: "short", day: "numeric", month: "short" }) + " " + t;
}
const consoleLabel = (c) => (c === "series-s" ? "Series S" : c === "series-x" ? "Series X" : c || "?");
const basename = (p) => String(p || "").split(/[\\/]/).pop();
let uid = 0;
const newId = () => "p" + Date.now().toString(36) + (uid++).toString(36);

function debounce(fn, ms) {
  let t;
  return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
}

// ------------------------------------------------------------------------------------------------ bridge

const native = window.chrome && window.chrome.webview;
const pending = new Map();
let seq = 0;

function call(type, body = {}) {
  if (!native) return Mock.call(type, body);
  return new Promise((resolve, reject) => {
    const reqId = ++seq;
    pending.set(reqId, { resolve, reject });
    native.postMessage({ type, reqId, ...body });
  });
}

if (native) {
  native.addEventListener("message", (e) => {
    const m = e.data;
    if (m.type === "reply") {
      const p = pending.get(m.reqId);
      if (!p) return;
      pending.delete(m.reqId);
      m.ok ? p.resolve(m.data) : p.reject(new Error(m.error));
    } else onEvent(m);
  });
}

// ------------------------------------------------------------------------------------------------ state

const S = {
  settings: null,
  store: null,
  defaults: null,
  menu: { exists: false, problems: [] },
  exists: null,
  builds: [],
  hashes: {},
  git: {},
  logs: [],
  logInfo: {},
  page: "play",
  query: "",
  preview: "",
  flashLog: null,
  warm: { running: false, done: 0, total: 0, secs: 0, lines: [], code: null },
};

const profile = () => S.store.profiles.find((p) => p.id === S.store.selected) || S.store.profiles[0];

const saveProfiles = debounce(() => call("saveProfiles", { store: S.store }).catch(fail), 350);
const saveSettings = debounce(() => call("saveSettings", { settings: S.settings }).then((r) => {
  S.menu = r.menu; S.builds = r.builds; S.git = r.git; if (r.exists) S.exists = r.exists; renderAll();
}).catch(fail), 250);
const refreshPreview = debounce(() => call("preview", { profile: profile() }).then((r) => {
  S.preview = r.script;
  const pre = $("#cmd");
  if (pre) pre.textContent = commandLine();
}).catch(() => {}), 150);

function commandLine() {
  return `powershell.exe -NoProfile -ExecutionPolicy Bypass -File last-launch.ps1\n\n# last-launch.ps1\n${S.preview}`;
}

function profilesChanged() {
  saveProfiles();
  refreshPreview();
  renderSidebar();
}

function onEvent(m) {
  switch (m.type) {
    case "logs":
      S.logs = m.items;
      for (const it of m.items) if (S.logInfo[it.path] && S.logInfo[it.path].size !== it.size) delete S.logInfo[it.path];
      renderSidebar();
      if (S.page === "logs") renderPage();
      break;
    case "logInfo":
      S.logInfo[m.path] = m;
      renderRecent();
      if (S.page === "logs") renderPage();
      break;
    case "buildHash":
      S.hashes[m.path] = m.sha256;
      if (S.page === "builds") renderPage();
      break;
    case "warmStarted":
      Object.assign(S.warm, { running: true, done: 0, total: 0, secs: 0, lines: [], code: null });
      renderTools(); renderWarm();
      break;
    case "warmLine":
      S.warm.lines.push(m.text);
      if (S.warm.lines.length > 400) S.warm.lines.splice(0, S.warm.lines.length - 400);
      if (m.total) Object.assign(S.warm, { done: m.done, total: m.total, secs: m.secs });
      renderWarm();
      renderTools();
      break;
    case "warmExit":
      S.warm.running = false;
      S.warm.code = m.code;
      renderWarm(); renderTools();
      toast(m.code === 0 ? "Warming finished" : `Warming stopped (exit ${m.code})`, m.code !== 0);
      break;
  }
}

// ------------------------------------------------------------------------------------------------ toast + modal

let toastTimer;
function toast(text, err = false) {
  const t = $("#toast");
  t.className = "toast show" + (err ? " err" : "");
  t.innerHTML = icon(err ? "alert" : "check") + `<span>${esc(text)}</span>`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => t.classList.remove("show"), err ? 6000 : 3200);
}
const fail = (e) => toast(e.message || String(e), true);

function modal({ title, text, input, buttons }) {
  return new Promise((resolve) => {
    const root = $("#modal-root");
    root.innerHTML = `<div class="modal-back"><div class="modal panel"><div class="card">
      <h2>${esc(title)}</h2><p>${text}</p>${input != null ? `<input id="modal-input" value="${esc(input)}" spellcheck="false">` : ""}
      </div><div class="acts">${buttons.map((b, i) => `<button class="btn ${b.cls || ""}" data-i="${i}">${esc(b.label)}</button>`).join("")}</div></div></div>`;
    const done = (v) => { root.innerHTML = ""; document.removeEventListener("keydown", key); resolve(v); };
    const key = (e) => {
      if (e.key === "Escape") done(null);
      if (e.key === "Enter" && input != null) done({ value: buttons.length - 1, input: $("#modal-input").value });
    };
    document.addEventListener("keydown", key);
    root.querySelector(".modal-back").addEventListener("click", (e) => {
      if (e.target.classList.contains("modal-back")) return done(null);
      const b = e.target.closest("button[data-i]");
      if (b) done({ value: +b.dataset.i, input: input != null ? $("#modal-input").value : null });
    });
    const inp = $("#modal-input");
    if (inp) { inp.focus(); inp.select(); }
  });
}

// ------------------------------------------------------------------------------------------------ sidebar

function renderSidebar() {
  document.documentElement.dataset.theme = S.settings.theme === "light" ? "light" : "dark";
  $("#app").classList.toggle("collapsed", !!S.settings.sidebarCollapsed);
  $("#btn-collapse").title = S.settings.sidebarCollapsed ? "Expand sidebar" : "Collapse sidebar";
  $("#btn-settings").classList.toggle("on", S.page === "settings");

  for (const row of document.querySelectorAll("#nav .row")) {
    const active = row.dataset.page === S.page;
    row.classList.toggle("active", active);
    if (row.dataset.page === "play") row.querySelector(".navdot").innerHTML = icon(active ? "playdotOn" : "playdot");
    else row.firstElementChild.style.color = active ? "var(--blue)" : "";
  }

  for (const sec of document.querySelectorAll(".section")) {
    sec.classList.toggle("closed", S.settings.sections && S.settings.sections[sec.dataset.section] === false);
  }

  renderRecent();

  const p = profile();
  $("#sec-profiles").innerHTML = S.store.profiles.map((x) =>
    `<button class="row ${x.id === p.id ? "current" : ""}" data-profile="${esc(x.id)}">${icon("bookmark")}<span class="label">${esc(x.name)}</span><span class="tag">${esc(PRESETS[x.preset] || x.preset)}</span></button>`
  ).join("");

  renderTools();

  const g = S.git;
  $("#foot-title").textContent = g.branch ? `${g.branch} \u00b7 ${g.short || "?"}` : "no git head";
  $("#foot-sub").textContent = `${PRESETS[p.preset] || p.preset} \u00b7 ${dlssLabel(p.dlss)}`;
  $("#btn-play").title = "Launch " + p.name;
}

function renderRecent() {
  const el = $("#sec-recent");
  const items = S.logs.slice(0, 5);
  if (!items.length) { el.innerHTML = `<div class="empty">No runs yet</div>`; return; }
  el.innerHTML = items.map((it) => {
    const info = S.logInfo[it.path];
    let tag = `<span class="tag">\u2026</span>`;
    let label = fmtWhen(it.started, false);
    if (info && !info.error) {
      label += " \u00a0" + consoleLabel(info.console) + (info.dlss ? "" : ", no DLSS");
      if (info.crash) tag = `<span class="tag bad">crash</span>`;
      else if (info.busyMedian != null) tag = `<span class="tag">${fmtFps(info.busyMedian)} fps</span>`;
      else tag = `<span class="tag">not busy</span>`;
    }
    return `<button class="row" data-log="${esc(it.path)}">${icon("history")}<span class="label">${esc(label)}</span>${tag}</button>`;
  }).join("");
}

function renderTools() {
  const w = S.warm;
  let warmTag = "";
  if (w.running) warmTag = `<span class="tag live">${w.total ? Math.floor((100 * w.done) / w.total) + "%" : "starting"}</span>`;
  $("#sec-tools").innerHTML =
    `<button class="row" data-tool="warm">${icon("flame")}<span class="label">Warm pipelines</span>${warmTag}</button>` +
    `<button class="row" data-tool="aside">${icon("archive")}<span class="label">Set aside pipeline cache</span></button>` +
    `<button class="row" data-tool="logsdir">${icon("folder")}<span class="label">Open logs folder</span></button>`;
}

// ------------------------------------------------------------------------------------------------ pages

function go(page) {
  S.page = page;
  renderSidebar();
  renderPage();
  $("#page").scrollTop = 0;
}

function renderPage() {
  const el = $("#page");
  const keep = el.scrollTop;
  const f = { play: pagePlay, builds: pageBuilds, logs: pageLogs, tools: pageTools, settings: pageSettings }[S.page];
  el.innerHTML = f();
  el.scrollTop = keep;
  if (S.page === "tools") renderWarm();
}

function head(title, sub, actions = "") {
  return `<div class="page-head"><div class="t"><h1>${esc(title)}</h1><p>${sub}</p></div><div class="actions">${actions}</div></div>`;
}

function menuBanner() {
  const m = S.menu;
  let out = "";
  if (m.exists && m.problems && m.problems.length) {
    out += `<div class="banner">${icon("alert")}<div class="body">
      <div class="head">The F1 menu's saved settings override this launch</div>
      <div class="text"><code>${esc(basename(m.path))}</code> has ${m.problems.map((p) => `<code>${esc(p)}</code>`).join(" and ")}.
      The in-game menu saved it, and play-foxhound.ps1 applies it over the command line at every start, so the
      preset and DLSS mode chosen here are silently ignored. This is what caused the black flashing textures.</div>
      <div class="acts"><button class="btn danger" data-act="fix-menu">${icon("wand")}Fix: DLSS quality, frame generation off</button>
      <button class="btn ghost" data-act="open-menu">Open the file</button></div></div></div>`;
  }
  const v = (m.values) || {};
  const notes = [];
  if (v.VICTORY_MENU_CONSOLE) notes.push(`console <code>${esc(v.VICTORY_MENU_CONSOLE)}</code>`);
  if (v.VICTORY_MENU_RES) notes.push(`resolution <code>${esc(v.VICTORY_MENU_RES)}</code>`);
  const extra = Object.keys(v).filter((k) => !k.startsWith("VICTORY_MENU_")).length;
  if (extra) notes.push(`${extra} switch${extra > 1 ? "es" : ""}`);
  if (notes.length) {
    out += `<div class="banner note">${icon("info")}<div class="body"><div class="head">The F1 menu file also sets ${notes.join(", ")}</div>
      <div class="text">Those win over the profile below too.</div></div></div>`;
  }
  return out;
}

function pagePlay() {
  const p = profile();
  const st = S.settings;
  const defaultExe = (S.defaults && S.defaults.victoryExe) || "";
  const q = S.query.trim().toLowerCase();
  const rows = p.switches.map((s, i) => ({ s, i })).filter(({ s }) => !q || (s.key + "=" + s.value).toLowerCase().includes(q));
  const busy = S.logs.map((l) => S.logInfo[l.path]).filter((x) => x && x.busyMedian != null && !x.crash);
  const last = busy[0];

  return head("Play", "Starts your own dump through play-foxhound.ps1 with the profile below.") +
    menuBanner() +
    `<div class="panel"><div class="card hero">
      <button class="bigplay" data-act="launch" title="Launch">${icon("play")}</button>
      <div class="what">
        <div class="name">${esc(p.name)}</div>
        <div class="meta">${esc(PRESETS[p.preset])} \u00b7 ${esc(dlssLabel(p.dlss))} \u00b7 ${p.switches.filter((s) => s.on).length} switches${last ? ` \u00b7 last busy median ${fmtFps(last.busyMedian)} fps` : ""}</div>
        <div class="checks">
          ${check(S.exists ? S.exists.game : true, "Game dump", st.gameExe)}
          ${check(S.exists ? S.exists.victory : true, "victory.exe", st.victoryExe)}
          ${check(S.exists ? S.exists.script : true, "play-foxhound.ps1", st.playScript)}
          ${defaultExe && st.victoryExe.toLowerCase() !== defaultExe.toLowerCase() ? `<span class="no">${icon("alert")}not the usual exe path: cold pipeline cache</span>` : ""}
        </div>
      </div>
      <button class="btn primary launchbtn" data-act="launch">${icon("play")}Launch</button>
    </div></div>` +
    `<div class="grid2">
      <div class="panel"><div class="panel-head">Profile<span class="grow"></span><span class="muted tagtext">${S.store.profiles.length} saved</span></div>
        <div class="card"><div class="plist">${S.store.profiles.map((x) =>
          `<button class="row ${x.id === p.id ? "active" : ""}" data-profile="${esc(x.id)}">${icon("bookmark")}<span class="label">${esc(x.name)}</span><span class="tag">${esc(PRESETS[x.preset])}</span></button>`).join("")}</div>
          <div class="prow-actions">
            <button class="btn small" data-act="p-new">${icon("plus")}New</button>
            <button class="btn small" data-act="p-dup">${icon("copy")}Duplicate</button>
            <button class="btn small" data-act="p-rename">${icon("pencil")}Rename</button>
            <button class="btn small ghost" data-act="p-delete" ${S.store.profiles.length < 2 ? "disabled" : ""}>${icon("trash")}Delete</button>
          </div></div></div>
      <div class="panel"><div class="panel-head">Picture</div>
        <div class="card"><div class="panel-body stack">
          <div><div class="field-label">Preset</div><div class="seg tall">
            <button class="${p.preset === "series-s" ? "on" : ""}" data-preset="series-s">Series S<span class="s">-SeriesS</span></button>
            <button class="${p.preset === "series-x-1080" ? "on" : ""}" data-preset="series-x-1080">Series X 1080<span class="s">-Res 1080</span></button>
          </div></div>
          <div><div class="field-label">DLSS</div><div class="seg">
            ${DLSS.map((m) => `<button class="${p.dlss === m ? "on" : ""}" data-dlss="${m}">${m === "dlaa" ? "DLAA" : m[0].toUpperCase() + m.slice(1)}</button>`).join("")}
          </div></div>
        </div></div></div>
    </div>` +
    `<div class="panel"><div class="panel-head">Switches<span class="muted">${q ? `${rows.length} of ${p.switches.length} matching \u201c${esc(S.query)}\u201d` : `${p.switches.filter((s) => s.on).length} on, passed as -More`}</span><span class="grow"></span>
        <button class="btn small ghost" data-act="sw-reset">Reset to defaults</button><button class="btn small" data-act="sw-add">${icon("plus")}Add</button></div>
      <div class="card"><div class="panel-body" style="padding:8px 4px 6px">
        <div class="sw-head"><span>Key</span><span>Value</span><span>On</span><span></span></div>
        <div class="switches" id="switches">${rows.map(({ s, i }) => switchRow(s, i)).join("") || `<div class="muted" style="padding:14px 15px;font-size:14px">No switches match.</div>`}</div>
      </div></div></div>` +
    `<div class="panel"><div class="panel-head">Command<span class="grow"></span><button class="btn small ghost" data-act="copy-cmd">${icon("copy")}Copy</button></div>
      <div class="card"><div class="panel-body"><pre class="cmd" id="cmd">${esc(commandLine())}</pre></div></div></div>`;
}

function check(ok, label, path) {
  return `<span class="${ok ? "" : "no"}" title="${esc(path)}">${icon(ok ? "check" : "x", ok ? "ok" : "no")}${esc(label)}</span>`;
}

function switchRow(s, i) {
  return `<div class="sw ${s.on ? "" : "off"}" data-i="${i}">
    <input class="key" value="${esc(s.key)}" spellcheck="false" placeholder="VICTORY_...">
    <input class="val" value="${esc(s.value)}" spellcheck="false">
    <button class="toggle ${s.on ? "on" : ""}" title="${s.on ? "On" : "Off"}"></button>
    <button class="x" title="Remove">${icon("x")}</button></div>`;
}

function pageBuilds() {
  const g = S.git;
  const st = S.settings;
  const defaultExe = (S.defaults && S.defaults.victoryExe) || "";
  const off = defaultExe && st.victoryExe.toLowerCase() !== defaultExe.toLowerCase();
  return head("Builds", "The layer's executables next to the launch path, and the worktree they are built from.",
    `<button class="btn" data-act="builds-refresh">${icon("refresh")}Refresh</button>`) +
    (off ? `<div class="banner">${icon("alert")}<div class="body"><div class="head">Launches use a different exe path</div>
      <div class="text">The NVIDIA driver keys its pipeline cache by the executable's path, so <code>${esc(st.victoryExe)}</code> starts with a cold cache and stutters. The usual path is <code>${esc(defaultExe)}</code>.</div></div></div>` : "") +
    `<div class="panel"><div class="panel-head">${icon("git")}Git head<span class="grow"></span>${g.dirty ? `<span class="pill">uncommitted changes</span>` : g.branch ? `<span class="pill green">clean</span>` : ""}</div>
      <div class="card"><div class="panel-body"><div class="kv">
        <span class="k">Branch</span><span class="v">${esc(g.branch || "-")}</span>
        <span class="k">Commit</span><span class="v"><span class="mono">${esc(g.short || "-")}</span> &nbsp;${esc(g.subject || "")}</span>
        <span class="k">Date</span><span class="v">${g.date ? esc(fmtWhen(g.date)) : "-"}</span>
        <span class="k">Worktree</span><span class="v mono">${esc(g.worktree || st.worktree)}</span>
      </div></div></div></div>` +
    `<div class="panel"><div class="panel-head">Executables<span class="muted">${esc(st.victoryExe.replace(/[\\/][^\\/]*$/, ""))}</span></div>
      <div class="card"><div class="builds list">${S.builds.map((b) => {
        const h = S.hashes[b.path];
        return `<div class="item">${icon("box")}<div class="main"><div class="name">${esc(b.name)}${b.launch ? `<span class="pill blue">launch path</span>` : ""}</div>
          <div class="sub mono" title="${esc(h || "")}">${h ? "sha256 " + esc(h.slice(0, 16)) + "\u2026" : "hashing\u2026"}</div></div>
          <div class="num"><b style="font-size:14px;font-weight:500">${esc(fmtWhen(b.modified))}</b><small>modified</small></div>
          <div class="num"><b style="font-size:14px;font-weight:500">${fmtMB(b.size)}</b><small>size</small></div></div>`;
      }).join("") || `<div class="muted" style="padding:16px;font-size:14px">No executables found.</div>`}</div></div></div>`;
}

function pageLogs() {
  const items = S.logs;
  return head("Logs", `foxhound logs in <span class="mono">${esc(S.settings.logsDir)}</span>. Busy scenes are frames with 3000 draws or more.`,
    `<button class="btn ghost" data-act="logs-folder">${icon("folder")}Open folder</button><button class="btn" data-act="logs-refresh">${icon("refresh")}Refresh</button>`) +
    `<div class="panel"><div class="card"><div class="logs list">${items.map((it) => {
      const x = S.logInfo[it.path];
      if (!x) return `<div class="item click" data-open="${esc(it.path)}">${icon("file")}<div class="main"><div class="name">${esc(fmtWhen(it.started))}</div><div class="sub">reading ${fmtMB(it.size)}\u2026</div></div><div></div><div></div><div></div></div>`;
      if (x.error) return `<div class="item click" data-open="${esc(it.path)}">${icon("file")}<div class="main"><div class="name">${esc(fmtWhen(it.started))}</div><div class="sub">${esc(x.error)}</div></div><div></div><div></div><div></div></div>`;
      const exeNote = x.exe && basename(x.exe).toLowerCase() !== "victory.exe" ? `<span class="pill">${esc(basename(x.exe))}</span>` : "";
      return `<div class="item click ${S.flashLog === it.path ? "flash" : ""}" data-open="${esc(it.path)}" title="${esc(x.crashLine || it.name)}">${icon(x.crash ? "alert" : "file", x.crash ? "no" : "")}
        <div class="main"><div class="name">${esc(fmtWhen(it.started))}<span class="pill">${esc(consoleLabel(x.console))}</span><span class="pill ${x.dlss ? "blue" : ""}">${x.dlss ? esc(dlssLabel(x.dlssMode || "quality")) : "no DLSS"}</span>${x.crash ? `<span class="pill red">crash</span>` : ""}${exeNote}</div>
        <div class="sub">${fmtDur(x.duration)} \u00b7 ${fmtInt(x.frames)} frame lines, ${fmtInt(x.busyFrames)} busy \u00b7 median ${fmtFps(x.median)} fps \u00b7 ${fmtMB(x.size)}</div></div>
        <div class="num"><b>${fmtFps(x.busyMedian)}</b><small>busy median fps</small></div>
        <div class="num"><b style="font-size:14px;font-weight:500">${x.busyMin != null ? fmtFps(x.busyMin) + " \u2013 " + fmtFps(x.busyMax) : "-"}</b><small>busy min \u2013 max</small></div>
        <div class="num"><b style="font-size:14px;font-weight:500">${x.busyMs != null ? x.busyMs.toFixed(1) : "-"}</b><small>busy ms/frame</small></div></div>`;
    }).join("") || `<div class="muted" style="padding:16px;font-size:14px">No logs found.</div>`}</div></div></div>`;
}

function pageTools() {
  return head("Tools", "Pipeline cache upkeep. Nothing here deletes anything.") +
    `<div class="panel"><div class="panel-head">${icon("flame")}Warm pipelines<span class="grow"></span>
      <button class="btn small primary" id="warm-start" data-act="warm-start">${icon("play")}Start</button>
      <button class="btn small danger" id="warm-stop" data-act="warm-stop">${icon("stop")}Stop</button></div>
      <div class="card"><div class="panel-body">
        <div class="muted" style="font-size:13px">Runs <span class="mono">${esc(basename(S.settings.victoryExe))} warm</span> from the launch path, so the driver cache it fills is the one the game uses.</div>
        <div class="warm-stats"><div><b id="warm-count">-</b> <span id="warm-total"></span></div><div><b id="warm-time">-</b> <span>elapsed</span></div><div><b id="warm-eta">-</b> <span>left</span></div><div><span id="warm-state"></span></div></div>
        <div class="progress"><div id="warm-bar"></div></div>
        <pre class="term" id="warm-log" style="margin-top:12px"></pre>
      </div></div></div>` +
    `<div class="panel"><div class="card">
      <div class="tool-row">${icon("archive")}<div class="main"><div class="name">Set aside pipeline cache</div>
        <div class="sub">Moves host-pipelines.bin, early-pipelines.txt and slow-pipelines.txt into a new <span class="mono">set-aside-&lt;time&gt;</span> folder next to them. They are kept, never deleted.</div></div>
        <button class="btn" data-act="aside">Set aside</button></div>
      <div class="tool-row">${icon("folder")}<div class="main"><div class="name">Pipeline cache folder</div><div class="sub mono">${esc(S.settings.cacheDir)}</div></div>
        <button class="btn ghost" data-act="cache-folder">Open</button></div>
      <div class="tool-row">${icon("folder")}<div class="main"><div class="name">Logs folder</div><div class="sub mono">${esc(S.settings.logsDir)}</div></div>
        <button class="btn ghost" data-act="logs-folder">Open</button></div>
    </div></div>`;
}

function renderWarm() {
  const w = S.warm;
  const log = $("#warm-log");
  if (!log) return;
  $("#warm-start").disabled = w.running;
  $("#warm-stop").disabled = !w.running;
  $("#warm-count").textContent = w.total ? fmtInt(w.done) : "-";
  $("#warm-total").textContent = w.total ? `of ${fmtInt(w.total)}` : "";
  $("#warm-time").textContent = w.total ? fmtDur(w.secs) : "-";
  const rate = w.secs > 0 ? w.done / w.secs : 0;
  $("#warm-eta").textContent = w.running && rate > 0 ? fmtDur((w.total - w.done) / rate) : "-";
  $("#warm-bar").style.width = w.total ? (100 * w.done) / w.total + "%" : "0";
  $("#warm-state").textContent = w.running ? "running" : w.code == null ? "idle" : `finished, exit ${w.code}`;
  const stick = log.scrollTop + log.clientHeight >= log.scrollHeight - 8;
  log.textContent = w.lines.join("\n");
  if (stick) log.scrollTop = log.scrollHeight;
}

const SETTING_FIELDS = [
  ["gameExe", "Game dump", "game_scarlett_master.exe"],
  ["victoryExe", "victory.exe", "keep it at the usual path"],
  ["playScript", "Play script", "play-foxhound.ps1"],
  ["menuSettings", "F1 menu file", "victory-settings.txt"],
  ["worktree", "Worktree", "for the git head"],
  ["logsDir", "Logs folder", "foxhound-*.log"],
  ["cacheDir", "Pipeline cache", "set aside from here"],
];

function pageSettings() {
  const q = S.query.trim().toLowerCase();
  const st = S.settings;
  const defaultExe = (S.defaults && S.defaults.victoryExe) || "";
  const fields = SETTING_FIELDS.filter(([k, l, h]) => !q || (k + l + h + st[k]).toLowerCase().includes(q));
  return head("Settings", `Saved in <span class="mono">%LOCALAPPDATA%\\VIctory\\ham-launcher</span> with the profiles.`) +
    `<div class="panel"><div class="panel-head">Paths</div><div class="card">${fields.map(([k, l, h]) =>
      `<div class="setting"><div class="lbl">${esc(l)}<small>${esc(h)}</small></div><input data-setting="${k}" value="${esc(st[k])}" spellcheck="false">
       ${k === "victoryExe" && defaultExe && st[k].toLowerCase() !== defaultExe.toLowerCase() ? `<div class="warn">Not ${esc(defaultExe)}: the driver's pipeline cache is keyed by this path, so a different one starts cold.</div>` : ""}</div>`).join("") ||
      `<div class="muted" style="padding:16px;font-size:14px">No settings match.</div>`}</div></div>` +
    `<div class="panel"><div class="panel-head">Look</div><div class="card"><div class="panel-body"><div class="seg" style="max-width:320px">
      <button class="${st.theme !== "light" ? "on" : ""}" data-theme-set="dark">Dark</button><button class="${st.theme === "light" ? "on" : ""}" data-theme-set="light">Light</button></div></div></div></div>` +
    `<div><button class="btn ghost" data-act="settings-reset">Restore default paths</button></div>`;
}

function renderAll() { renderSidebar(); renderPage(); }

// ------------------------------------------------------------------------------------------------ actions

async function launch() {
  const p = profile();
  if (S.menu.problems && S.menu.problems.length) {
    const r = await modal({
      title: "The F1 menu file will override this",
      text: `${esc(basename(S.menu.path))} has ${S.menu.problems.map(esc).join(" and ")}, which play-foxhound.ps1 applies over the command line.`,
      buttons: [{ label: "Cancel", cls: "ghost" }, { label: "Launch anyway" }, { label: "Fix and launch", cls: "primary" }],
    });
    if (!r || r.value === 0) return;
    if (r.value === 2) { if (!(await fixMenu())) return; }
  }
  try {
    const r = await call("launch", { profile: p });
    toast(r.mock ? "Preview only: nothing was started" : `Started ${p.name} (PowerShell ${r.pid})`);
  } catch (e) { fail(e); }
}

async function fixMenu() {
  try {
    const r = await call("fixMenu");
    S.menu = r;
    toast("Saved: VICTORY_MENU_DLSS=quality, VICTORY_MENU_FRAMEGEN=0 (backup kept)");
    renderPage();
    return true;
  } catch (e) { fail(e); return false; }
}

async function setAside() {
  const r = await modal({
    title: "Set aside the pipeline cache?",
    text: "host-pipelines.bin, early-pipelines.txt and slow-pipelines.txt move into a new set-aside folder. The next start rebuilds them, so expect stutter until it has.",
    buttons: [{ label: "Cancel", cls: "ghost" }, { label: "Set aside", cls: "primary" }],
  });
  if (!r || r.value !== 1) return;
  try {
    const x = await call("setAside");
    toast(`Moved ${x.moved.length} file${x.moved.length > 1 ? "s" : ""} to ${basename(x.folder)}`);
  } catch (e) { fail(e); }
}

async function profileName(title, value) {
  const r = await modal({ title, text: "", input: value, buttons: [{ label: "Cancel", cls: "ghost" }, { label: "Save", cls: "primary" }] });
  if (!r || r.value !== 1) return null;
  return r.input.trim() || null;
}

const clone = (o) => JSON.parse(JSON.stringify(o));

async function act(name) {
  const p = profile();
  switch (name) {
    case "launch": return launch();
    case "fix-menu": return fixMenu();
    case "open-menu": return call("open", { path: S.menu.path }).catch(fail);
    case "copy-cmd":
      try { await navigator.clipboard.writeText(S.preview); toast("Copied the launch script"); } catch (e) { fail(e); }
      return;
    case "p-new": {
      const n = await profileName("New profile", "New profile");
      if (!n) return;
      const d = clone(S.defaults.store.profiles[0]);
      d.id = newId(); d.name = n;
      S.store.profiles.push(d); S.store.selected = d.id;
      profilesChanged(); renderPage(); return;
    }
    case "p-dup": {
      const d = clone(p); d.id = newId(); d.name = p.name + " copy";
      S.store.profiles.push(d); S.store.selected = d.id;
      profilesChanged(); renderPage(); return;
    }
    case "p-rename": {
      const n = await profileName("Rename profile", p.name);
      if (!n) return;
      p.name = n; profilesChanged(); renderPage(); return;
    }
    case "p-delete": {
      if (S.store.profiles.length < 2) return;
      const r = await modal({ title: `Delete \u201c${p.name}\u201d?`, text: "The profile and its switches are removed from profiles.json.", buttons: [{ label: "Cancel", cls: "ghost" }, { label: "Delete", cls: "danger" }] });
      if (!r || r.value !== 1) return;
      S.store.profiles = S.store.profiles.filter((x) => x !== p);
      S.store.selected = S.store.profiles[0].id;
      profilesChanged(); renderPage(); return;
    }
    case "sw-add":
      S.query = ""; $("#search").value = "";
      p.switches.push({ key: "VICTORY_", value: "1", on: true });
      profilesChanged(); renderPage();
      { const rows = document.querySelectorAll("#switches .sw input.key"); const last = rows[rows.length - 1]; if (last) { last.focus(); last.setSelectionRange(8, 8); } }
      return;
    case "sw-reset": {
      const r = await modal({ title: "Reset the switches?", text: `${esc(p.name)} goes back to the default 19 switches.`, buttons: [{ label: "Cancel", cls: "ghost" }, { label: "Reset", cls: "primary" }] });
      if (!r || r.value !== 1) return;
      p.switches = clone(S.defaults.store.profiles[0].switches);
      profilesChanged(); renderPage(); return;
    }
    case "builds-refresh":
      try { const r = await call("builds"); S.builds = r.builds; S.git = r.git; renderAll(); } catch (e) { fail(e); }
      return;
    case "logs-refresh": S.logInfo = {}; return call("refreshLogs").catch(fail);
    case "logs-folder": return call("openLogsFolder").catch(fail);
    case "cache-folder": return call("openCacheFolder").catch(fail);
    case "warm-start": return call("warmStart").catch(fail);
    case "warm-stop": return call("warmStop").catch(fail);
    case "aside": return setAside();
    case "settings-reset":
      Object.assign(S.settings, S.defaults.settings, { theme: S.settings.theme, sidebarCollapsed: S.settings.sidebarCollapsed, sections: S.settings.sections });
      saveSettings(); renderPage(); return;
  }
}

function setTheme(t) {
  S.settings.theme = t;
  document.documentElement.dataset.theme = t;
  saveSettings();
  if (S.page === "settings") renderPage();
}

function wire() {
  $("#btn-settings").onclick = () => go("settings");
  $("#btn-builds").onclick = () => go("builds");
  $("#btn-theme").onclick = () => setTheme(S.settings.theme === "light" ? "dark" : "light");
  $("#btn-collapse").onclick = () => { S.settings.sidebarCollapsed = !S.settings.sidebarCollapsed; renderSidebar(); saveSettings(); };
  $("#btn-play").onclick = launch;
  $("#nav").onclick = (e) => { const r = e.target.closest(".row"); if (r) go(r.dataset.page); };

  $("#sections").onclick = (e) => {
    const h = e.target.closest(".section-head");
    if (h) {
      const sec = h.closest(".section").dataset.section;
      S.settings.sections = S.settings.sections || {};
      S.settings.sections[sec] = S.settings.sections[sec] === false;
      renderSidebar(); saveSettings();
      return;
    }
    const r = e.target.closest(".row");
    if (!r) return;
    if (r.dataset.profile) { S.store.selected = r.dataset.profile; profilesChanged(); go("play"); }
    else if (r.dataset.log) {
      S.flashLog = r.dataset.log; go("logs");
      const el = document.querySelector(`[data-open="${CSS.escape(r.dataset.log)}"]`);
      if (el) el.scrollIntoView({ block: "center" });
      setTimeout(() => { S.flashLog = null; const f = document.querySelector(".item.flash"); if (f) f.classList.remove("flash"); }, 1600);
    }
    else if (r.dataset.tool === "warm") go("tools");
    else if (r.dataset.tool === "aside") setAside();
    else if (r.dataset.tool === "logsdir") call("openLogsFolder").catch(fail);
  };

  const search = $("#search");
  search.addEventListener("input", () => {
    S.query = search.value;
    if (S.page !== "play" && S.page !== "settings") { S.page = "play"; renderSidebar(); }
    renderPage();
  });
  document.addEventListener("keydown", (e) => {
    if ((e.ctrlKey && e.key.toLowerCase() === "k") || (e.key === "/" && !/INPUT|TEXTAREA/.test(document.activeElement.tagName))) {
      e.preventDefault(); search.focus(); search.select();
    } else if (e.key === "Escape" && document.activeElement === search && search.value) {
      search.value = ""; S.query = ""; renderPage();
    }
  });

  const page = $("#page");
  page.addEventListener("click", (e) => {
    const t = e.target;
    const a = t.closest("[data-act]");
    if (a && !a.disabled) return act(a.dataset.act);
    const pr = t.closest("[data-profile]");
    if (pr) { S.store.selected = pr.dataset.profile; profilesChanged(); renderPage(); return; }
    const ps = t.closest("[data-preset]");
    if (ps) { profile().preset = ps.dataset.preset; profilesChanged(); renderPage(); return; }
    const dl = t.closest("[data-dlss]");
    if (dl) { profile().dlss = dl.dataset.dlss; profilesChanged(); renderPage(); return; }
    const th = t.closest("[data-theme-set]");
    if (th) return setTheme(th.dataset.themeSet);
    const op = t.closest("[data-open]");
    if (op) return call("open", { path: op.dataset.open }).catch(fail);
    const sw = t.closest(".sw");
    if (sw) {
      const s = profile().switches[+sw.dataset.i];
      if (t.closest(".toggle")) { s.on = !s.on; profilesChanged(); renderPage(); }
      else if (t.closest(".x")) { profile().switches.splice(+sw.dataset.i, 1); profilesChanged(); renderPage(); }
    }
  });
  page.addEventListener("input", (e) => {
    const t = e.target;
    const sw = t.closest(".sw");
    if (sw) {
      const s = profile().switches[+sw.dataset.i];
      if (t.classList.contains("key")) s.key = t.value.toUpperCase().replace(/\s/g, "");
      if (t.classList.contains("val")) s.value = t.value;
      if (t.classList.contains("key") && t.value !== s.key) { const c = t.selectionStart; t.value = s.key; t.setSelectionRange(c, c); }
      saveProfiles(); refreshPreview();
    }
  });
  page.addEventListener("change", (e) => {
    const t = e.target;
    if (t.dataset.setting) { S.settings[t.dataset.setting] = t.value.trim(); saveSettings(); }
  });
}

// ------------------------------------------------------------------------------------------------ mock (plain browser preview)

const Mock = (() => {
  const SW = [["VICTORY_BARRIER_PRECISE", "1"], ["VICTORY_BARRIER_BUFFERS", "1"], ["VICTORY_TWIN_CACHE", "1"], ["VICTORY_VIEW_CACHE_SHARED", "1"],
    ["VICTORY_UNDER_NARROW", "1"], ["VICTORY_STEPS_OFF", "1"], ["VICTORY_REFRESH_PREFILTER", "1"], ["VICTORY_PLACED_READS", "1"],
    ["VICTORY_JOIN_WIDE", "1"], ["VICTORY_CLAMP_BATCH", "1"], ["VICTORY_AVX2_RUNS", "1"], ["VICTORY_THIN_THREADS", "4"],
    ["VICTORY_TITLE_WRITE_RANGE", "1"], ["VICTORY_DYNAMIC_WAIT", "1"], ["VICTORY_DYNAMIC_WAIT_MS", "30"], ["VICTORY_PORT_GUARD", "1"],
    ["VICTORY_PORT_DESCRIPTORS", "1"], ["VICTORY_PIPELINE_WAIT_MS", "16"], ["VICTORY_FILL_TITLE", "1"]];
  const sw = () => SW.map(([key, value]) => ({ key, value, on: true }));
  const store = () => ({ selected: "everyday", profiles: [
    { id: "everyday", name: "Everyday (Series S)", preset: "series-s", dlss: "quality", switches: sw() },
    { id: "series-x", name: "Series X 1080", preset: "series-x-1080", dlss: "quality", switches: sw() }] });
  const settings = () => ({
    gameExe: "C:\\Users\\you\\Downloads\\GTA6-XBSX-DECO\\game_scarlett_master.exe",
    victoryExe: "D:\\VIctory-trustno1\\target-hamup\\release\\victory.exe",
    playScript: "D:\\VIctory-trustno1\\scripts\\play-foxhound.ps1",
    menuSettings: "D:\\VIctory-trustno1\\victory-settings.txt",
    worktree: "D:\\VIctory-trustno1-hamup",
    logsDir: "C:\\Users\\you\\AppData\\Local\\VIctory\\logs",
    cacheDir: "C:\\Users\\you\\AppData\\Local\\VIctory\\cache\\pipelines",
    theme: "dark", sidebarCollapsed: false, sections: {},
  });
  const q = (s) => "'" + s.replace(/'/g, "''") + "'";
  function script(st, p) {
    let s = `& ${q(st.playScript)} -Exe ${q(st.gameExe)} -Victory ${q(st.victoryExe)}`;
    s += p.preset === "series-x-1080" ? " -Res 1080" : " -SeriesS";
    s += " -NoFrameGenReady";
    if (p.dlss !== "quality") s += " -Dlss " + p.dlss;
    const on = p.switches.filter((x) => x.on && /^[A-Za-z_][A-Za-z0-9_]*$/.test(x.key.trim()));
    if (on.length) s += " -More @{" + on.map((x) => `${x.key.trim()}=${q(x.value.trim())}`).join("; ") + "}";
    return s + "\r\n";
  }
  let menu = { path: "D:\\VIctory-trustno1\\victory-settings.txt", exists: true, values: { VICTORY_MENU_DLSS: "off", VICTORY_MENU_FRAMEGEN: "2" }, problems: ["VICTORY_MENU_DLSS=off", "VICTORY_MENU_FRAMEGEN=2"] };
  const now = Date.now();
  const logs = [
    [12, "series-s", true, 61.4, 48.2, 79.9, 16.3, 214, false],
    [27, "series-s", true, 58.9, 44.0, 77.1, 17.0, 187, false],
    [46, "series-s", false, 41.2, 30.5, 55.3, 24.3, 96, false],
    [55, "series-s", true, null, null, null, null, 31, true],
    [68, "series-x", true, 47.8, 39.6, 60.2, 20.9, 302, false],
    [140, "series-s", true, 60.1, 50.3, 74.8, 16.6, 410, false],
    [260, "series-x", true, 46.0, 35.1, 58.7, 21.7, 120, false],
  ].map(([ago, c, dlss, med, mn, mx, ms, frames, crash], i) => {
    const d = new Date(now - ago * 60000);
    const name = `foxhound-${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}-${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}.log`;
    const path = settings().logsDir + "\\" + name;
    return { item: { path, name, size: 2e6 + i * 1.3e6, started: d.toISOString() },
      info: { path, name, size: 2e6 + i * 1.3e6, started: d.toISOString(), console: c, dlss, dlssMode: "quality", exe: i === 4 ? "D:\\VIctory-trustno1\\target-hamup\\release\\victory-landed-exact.exe" : settings().victoryExe,
        crash, crashLine: crash ? "unhandled exception at 0x7ff6..." : null, frames, busyFrames: med ? Math.round(frames * 0.6) : 0, busyMedian: med, busyMin: mn, busyMax: mx, busyMs: ms, median: med ? med * 1.4 : 210, duration: frames * 5 } };
  });
  const later = (fn, ms) => setTimeout(fn, ms);
  let warmTimer = null;
  return {
    async call(type, body) {
      switch (type) {
        case "init":
          later(() => { onEvent({ type: "logs", items: logs.map((l) => l.item) }); logs.forEach((l, i) => later(() => onEvent({ type: "logInfo", ...l.info }), 120 + i * 60)); }, 60);
          later(() => ["victory.exe", "victory-landed-exact.exe", "victory-warmed-original.exe"].forEach((n, i) => onEvent({ type: "buildHash", path: "D:\\VIctory-trustno1\\target-hamup\\release\\" + n, sha256: ["4f1c9a0e2b7d", "a83e51c07f2d", "0d77be19c4a6"][i] + "9e3f00c1d2a4b5e6f7081920a1b2c3d4e5f60718293a4b5c6d" })), 400);
          return { settings: settings(), store: store(), defaults: { settings: settings(), store: store() }, menu, warming: false,
            builds: [
              { name: "victory.exe", path: "D:\\VIctory-trustno1\\target-hamup\\release\\victory.exe", size: 14295552, modified: new Date(now - 30 * 60000).toISOString(), launch: true },
              { name: "victory-landed-exact.exe", path: "D:\\VIctory-trustno1\\target-hamup\\release\\victory-landed-exact.exe", size: 14263808, modified: new Date(now - 5 * 3600000).toISOString(), launch: false },
              { name: "victory-warmed-original.exe", path: "D:\\VIctory-trustno1\\target-hamup\\release\\victory-warmed-original.exe", size: 14226432, modified: new Date(now - 7 * 3600000).toISOString(), launch: false }],
            git: { worktree: "D:\\VIctory-trustno1-hamup", branch: "ham-up2", short: "c108223e", subject: "shadow: pages held before compared 4 KiB at a time before their refresh", date: new Date(now - 50 * 60000).toISOString(), dirty: false } };
        case "preview": return { script: script(S.settings, body.profile) };
        case "saveProfiles": return null;
        case "saveSettings": return { menu, builds: S.builds, git: S.git };
        case "launch": return { mock: true, script: script(S.settings, body.profile) };
        case "fixMenu":
          menu = { ...menu, values: { VICTORY_MENU_DLSS: "quality", VICTORY_MENU_FRAMEGEN: "0" }, problems: [], backup: "victory-settings.txt.bak" };
          return menu;
        case "builds": return { builds: S.builds, git: S.git };
        case "refreshLogs": later(() => { onEvent({ type: "logs", items: logs.map((l) => l.item) }); logs.forEach((l) => onEvent({ type: "logInfo", ...l.info })); }, 200); return null;
        case "warmStart": {
          onEvent({ type: "warmStarted", pid: 1 });
          let done = 0; const total = 80735; let secs = 0;
          onEvent({ type: "warmLine", text: `warming ${total} pipelines, 16 threads (preview data)` });
          warmTimer = setInterval(() => {
            done = Math.min(total, done + 2600); secs += 31;
            onEvent({ type: "warmLine", text: `${done} of ${total}, ${secs} s`, done, total, secs });
            if (done >= total) { clearInterval(warmTimer); onEvent({ type: "warmExit", code: 0 }); }
          }, 500);
          return null;
        }
        case "warmStop": clearInterval(warmTimer); onEvent({ type: "warmExit", code: 1 }); return null;
        case "setAside": return { folder: "set-aside-preview", moved: ["host-pipelines.bin", "early-pipelines.txt", "slow-pipelines.txt"] };
        case "open": case "openLogsFolder": case "openCacheFolder":
          toast("Preview only: would open " + (body.path ? basename(body.path) : "the folder"));
          return null;
        default: throw new Error("unknown " + type);
      }
    },
  };
})();

// ------------------------------------------------------------------------------------------------ start

(async function start() {
  paintIcons();
  wire();
  try {
    const r = await call("init");
    Object.assign(S, { settings: r.settings, store: r.store, defaults: { ...r.defaults, victoryExe: r.defaults.settings.victoryExe }, menu: r.menu, builds: r.builds, git: r.git, exists: r.exists || null });
    S.warm.running = !!r.warming;
    S.settings.sections = S.settings.sections || {};
    if (!S.store.profiles.some((p) => p.id === S.store.selected)) S.store.selected = S.store.profiles[0].id;
    const hash = location.hash.slice(1);
    if (["play", "builds", "logs", "tools", "settings"].includes(hash)) S.page = hash;
    if (!native && /theme=light/.test(location.search)) S.settings.theme = "light";
    if (!native && /collapsed/.test(location.search)) S.settings.sidebarCollapsed = true;
    renderAll();
    refreshPreview();
  } catch (e) {
    $("#page").innerHTML = `<div class="banner">${icon("alert")}<div class="body"><div class="head">Could not start</div><div class="text">${esc(e.message)}</div></div></div>`;
  }
})();
