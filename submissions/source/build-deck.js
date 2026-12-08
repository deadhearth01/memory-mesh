// MemoryMesh · SNH'26 deck generator (pptxgenjs, structured deck).
const path = require("path");
const fs = require("fs");
const pptxgen = require("pptxgenjs");
const React = require("react");
const ReactDOMServer = require("react-dom/server");
const sharp = require("sharp");
const Fi = require("react-icons/fi");
const { applyTheme } = require(path.join(
  "/Users/jagadeeshpotupureddy/.claude/skills/synced/5994e7d7-3105-4d26-a385-a303debf4dcb_29a2a976-9e59-4b74-9686-d3f470ae253d/pptx/scripts/apply_theme.js"
));

const OUT = process.argv[2];
const A = process.argv[3]; // assets dir

const THEME = {
  name: "MemoryMesh",
  headFontFace: "Calibri",
  bodyFontFace: "Calibri",
  colors: {
    dk1: "E9EBEE", // text1: ink on dark
    lt1: "0A0B0D", // background1: console background
    dk2: "A3AAB5", // text2: secondary ink
    lt2: "15181D", // background2: card surface
    accent1: "3ECF8E", // MemoryMesh green
    accent2: "F5A524", // quarantine amber
    accent3: "22C3E6", // merged cyan
    accent4: "7C8796", // historical grey / muted
    accent5: "F04438", // rejected red
    accent6: "2E333C", // lines
    hlink: "3ECF8E",
    folHlink: "A3AAB5",
  },
};
const HEX = THEME.colors;

const pres = new pptxgen();
pres.layout = "LAYOUT_WIDE"; // 13.333 x 7.5
pres.theme = { headFontFace: THEME.headFontFace, bodyFontFace: THEME.bodyFontFace };
pres.title = "MemoryMesh — SNH'26 AI track";
pres.subject = "Conflict-aware long-term memory for AI agents";
pres.author = "MemoryMesh team";
const C = pres.SchemeColor;
const W = 13.333, M = 0.6, CW = W - 2 * M;
const MONO = "Courier New";

// ---------- layouts ----------
pres.defineSlideMaster({
  title: "COVER",
  background: { color: C.background1 },
  objects: [],
});
pres.defineSlideMaster({
  title: "CONTENT",
  background: { color: C.background1 },
  margin: [0.5, 0.6, 0.6, 0.6],
  objects: [
    { placeholder: { options: { name: "title", type: "title", x: M, y: 0.74, w: CW, h: 0.72, fontSize: 32, bold: true, color: C.text1, margin: 0, valign: "top", align: "left" }, text: "" } },
    { text: { text: "MemoryMesh  ·  SNH'26  ·  AI track", options: { x: M, y: 7.02, w: 6, h: 0.28, fontSize: 10, color: C.accent4, margin: 0, isTextBox: true } } },
  ],
  slideNumber: { x: 12.23, y: 7.02, w: 0.5, h: 0.28, fontSize: 10, color: HEX.accent4, align: "right", margin: 0 },
});

// ---------- helpers ----------
let n = 0;
const oid = (p) => `${p}-${++n}`;
async function icon(Comp, hex, px = 256) {
  const svg = ReactDOMServer.renderToStaticMarkup(React.createElement(Comp, { color: "#" + hex, size: px }));
  const buf = await sharp(Buffer.from(svg)).png().toBuffer();
  return "image/png;base64," + buf.toString("base64");
}
const ICON_CACHE = {};
async function ic(name, hex = HEX.accent1) {
  const k = name + hex;
  if (!ICON_CACHE[k]) ICON_CACHE[k] = await icon(Fi[name], hex);
  return ICON_CACHE[k];
}
function kicker(slide, num, label) {
  slide.addText(
    [
      { text: num, options: { color: C.accent1, bold: true } },
      { text: "   " + label.toUpperCase(), options: { color: C.text2, bold: true } },
    ],
    { x: M, y: 0.36, w: 9, h: 0.3, fontSize: 12, charSpacing: 1.5, margin: 0, isTextBox: true, objectName: oid("kicker") }
  );
}
function content(section, num, label, title) {
  const s = pres.addSlide({ masterName: "CONTENT", sectionTitle: section });
  kicker(s, num, label);
  s.addText(title, { placeholder: "title" });
  return s;
}
function card(slide, x, y, w, h, opts = {}) {
  slide.addShape(pres.ShapeType.roundRect, {
    x, y, w, h, rectRadius: 0.08,
    fill: { color: opts.fill || C.background2, transparency: opts.transparency || 0 },
    line: { color: opts.line || C.accent6, width: opts.lineW || 0.75 },
    objectName: oid(opts.name || "card"),
  });
}
async function iconCircle(slide, name, x, y, d = 0.56, hex = HEX.accent1) {
  slide.addShape(pres.ShapeType.ellipse, {
    x, y, w: d, h: d, fill: { color: hex, transparency: 84 }, line: { color: hex, width: 0.75, transparency: 50 },
    objectName: oid("icon-bg"),
  });
  const s = d * 0.5;
  slide.addImage({ data: await ic(name, hex), x: x + (d - s) / 2, y: y + (d - s) / 2, w: s, h: s, objectName: oid("icon"), altText: name.replace(/^Fi/, "") + " icon" });
}
function txt(slide, text, o) {
  slide.addText(text, Object.assign({ margin: 0, isTextBox: true, color: C.text1, fontSize: 14, valign: "top", objectName: oid("text") }, o));
}
function framedImage(slide, file, x, y, w, h, alt) {
  slide.addShape(pres.ShapeType.rect, { x: x - 0.03, y: y - 0.03, w: w + 0.06, h: h + 0.06, fill: { color: C.accent6 }, line: { color: C.accent6, width: 0.5 }, objectName: oid("frame") });
  slide.addImage({ path: path.join(A, file), x, y, w, h, altText: alt, objectName: oid("img") });
}
function chip(slide, label, x, y, w, h, fillHex, opts = {}) {
  slide.addShape(pres.ShapeType.roundRect, { x, y, w, h, rectRadius: 0.06, fill: { color: fillHex }, line: { color: fillHex, width: 0.5 }, objectName: oid("chip") });
  txt(slide, label, { x, y, w, h, fontSize: opts.fontSize || 11, bold: true, color: opts.color || HEX.lt1, align: "center", valign: "middle", charSpacing: 0.5 });
}

(async () => {
  // ================= 01 COVER / BASIC INFORMATION =================
  pres.addSection({ title: "01 Basic information" });
  {
    const s = pres.addSlide({ masterName: "COVER", sectionTitle: "01 Basic information" });
    s.addImage({ path: path.join(A, "memorymesh-cover.jpg"), x: 0, y: 0, w: W, h: 7.5, altText: "MemoryMesh: conflict-aware memory for AI agents, over a green network of memory nodes", objectName: "cover-art" });
    card(s, M, 4.25, 7.4, 2.7, { fill: C.background1, transparency: 12, name: "info-panel" });
    txt(s, [
      { text: "01", options: { color: C.accent1, bold: true } },
      { text: "   BASIC INFORMATION", options: { color: C.text2, bold: true } },
    ], { x: M + 0.3, y: 4.45, w: 6.6, h: 0.3, fontSize: 12, charSpacing: 1.5 });
    const rows = [
      ["Full name", "Jagadesh Potupureddy", 0.36],
      ["Track", "AI", 0.36],
      ["Registration ID", "SNH-VEC4CDCJ", 0.36],
      ["Project title", "MemoryMesh: conflict-aware long-term memory for AI agents", 0.36],
      ["Problem statement", "SNH-AI-03 · MemoryMesh", 0.36],
    ];
    let y = 4.9;
    for (const [k, v, h] of rows) {
      txt(s, k, { x: M + 0.3, y, w: 1.75, h, fontSize: 12, color: C.text2, valign: "middle" });
      txt(s, v, { x: M + 2.1, y, w: 5.1, h, fontSize: 14, bold: k === "Project title", color: v.startsWith("[") ? C.accent2 : C.text1, valign: "middle", fit: "shrink" });
      y += h;
    }
    s.addNotes("MemoryMesh is a conflict-aware long-term memory for AI agents, built for SNH'26 AI track, problem statement SNH-AI-03. Fill in your name and project ID before submitting.");
  }

  // ================= 02 PROBLEM & CONTEXT =================
  pres.addSection({ title: "02 Problem & context" });
  {
    const s = content("02 Problem & context", "02", "Problem & context", "Agents remember everything and reconcile nothing");
    txt(s, "Problem statement · SNH-AI-03 MemoryMesh", { x: M, y: 1.7, w: 6.0, h: 0.32, fontSize: 14, bold: true, color: C.accent1 });
    txt(s, "Agent memory today is store → retrieve → generate. New facts are appended, never reconciled, so memory becomes outdated, contradictory, duplicated, context-dependent and partly unreliable. When the facts disagree, the LLM guesses.", { x: M, y: 2.1, w: 6.0, h: 1.6, fontSize: 16, color: C.text1, lineSpacingMultiple: 1.1 });
    card(s, M, 3.6, 6.0, 3.11);
    txt(s, [
      { text: "Day 1   ", options: { color: C.accent4 } }, { text: "\"Server A uses Python 3.10\"", options: { breakLine: true } },
      { text: "Day 30  ", options: { color: C.accent4 } }, { text: "\"Server A migrated to 3.12\"", options: { breakLine: true } },
      { text: "Day 31  ", options: { color: C.accent4 } }, { text: "rumor-bot: \"it's Python 2.7\"", options: { breakLine: true } },
      { text: " ", options: { breakLine: true } },
      { text: "Q: Which Python is on Server A?", options: { bold: true, breakLine: true } },
      { text: "→ retrieval returns all three; the LLM guesses", options: { color: C.accent2 } },
    ], { x: M + 0.3, y: 3.75, w: 5.5, h: 2.8, fontFace: MONO, fontSize: 14, valign: "middle" });

    const items = [
      ["FiUsers", "Target users & stakeholders", "Developers running several AI agents on the same projects, DevOps and SRE assistants, personal-assistant builders, and teams that must audit what an AI believed and why."],
      ["FiAlertTriangle", "Why it matters", "Wrong memory becomes wrong action: a low-trust bot says 2.7 and a deploy believes it. No provenance means no trust, and memories about people leak PII to cloud models."],
      ["FiTarget", "Mapped challenge", "SNH-AI-03: detect and resolve contradictions, keep history, reason over time, track provenance and confidence, and retrieve by context."],
    ];
    let y = 1.7;
    for (const [i, h, b] of items) {
      card(s, 7.0, y, CW - 6.4, 1.55);
      await iconCircle(s, i, 7.22, y + 0.22, 0.52);
      txt(s, h, { x: 7.95, y: y + 0.2, w: 4.55, h: 0.32, fontSize: 16, bold: true });
      txt(s, b, { x: 7.95, y: y + 0.55, w: 4.55, h: 0.92, fontSize: 13, color: C.text2 });
      y += 1.73;
    }
    s.addNotes("Agent memory today appends and never reconciles. Three facts about the same server come back together and the model guesses. Who feels this: anyone running several agents on shared projects, ops assistants, personal assistants, and teams that need an audit trail. Mapped to SNH-AI-03.");
  }

  // ================= 03 SOLUTION OVERVIEW =================
  pres.addSection({ title: "03 Solution overview" });
  // --- architecture ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · architecture", "One local memory every agent shares, with a verdict for each fact");
    const top = 1.75;
    // column A: agents
    txt(s, "AI AGENTS", { x: M, y: top, w: 2.0, h: 0.28, fontSize: 11, bold: true, color: C.text2, charSpacing: 1 });
    const agents = ["Claude Code", "Claude Desktop", "Cursor", "Windsurf", "Gemini CLI", "Codex CLI", "Shell · HTTP clients"];
    let y = top + 0.4;
    for (const a of agents) {
      card(s, M, y, 2.0, 0.46, { name: "agent" });
      txt(s, a, { x: M + 0.15, y, w: 1.75, h: 0.46, fontSize: 13, valign: "middle" });
      y += 0.57;
    }
    // column B: interfaces
    const bx = 3.0, bw = 2.0;
    txt(s, "INTERFACES", { x: bx, y: top, w: bw, h: 0.28, fontSize: 11, bold: true, color: C.text2, charSpacing: 1 });
    const ifs = [["MCP", "JSON-RPC 2.0 over stdio · 5 tools"], ["CLI", "mm remember / recall / why …"], ["HTTP", "127.0.0.1 only · token · CSP"]];
    y = top + 0.75;
    for (const [h, b] of ifs) {
      card(s, bx, y, bw, 1.0, { name: "iface" });
      txt(s, h, { x: bx + 0.15, y: y + 0.12, w: bw - 0.3, h: 0.3, fontSize: 15, bold: true, color: C.accent1 });
      txt(s, b, { x: bx + 0.15, y: y + 0.45, w: bw - 0.3, h: 0.5, fontSize: 12, color: C.text2 });
      y += 1.25;
    }
    // column C: core
    const cx = 5.4, cw = 3.15;
    txt(s, "MM · ONE RUST BINARY", { x: cx, y: top, w: cw, h: 0.28, fontSize: 11, bold: true, color: C.text2, charSpacing: 1 });
    card(s, cx, top + 0.4, cw, 4.05, { fill: C.background2, line: C.accent1, lineW: 1.25, name: "core" });
    const core = [
      ["FiShield", "Privacy shield (Parda)", "scan at ingest · scrub every output"],
      ["FiGitMerge", "Decision engine", "normalize → decide → apply, one transaction"],
      ["FiActivity", "Trust & time", "Beta source trust · half-life decay · cascade"],
    ];
    y = top + 0.6;
    for (const [i, h, b] of core) {
      await iconCircle(s, i, cx + 0.2, y + 0.08, 0.5);
      txt(s, h, { x: cx + 0.85, y, w: cw - 1.0, h: 0.32, fontSize: 14, bold: true });
      txt(s, b, { x: cx + 0.85, y: y + 0.34, w: cw - 1.0, h: 0.6, fontSize: 12, color: C.text2 });
      y += 1.3;
    }
    // column D: store
    const dx = 8.95, dw = 1.65;
    txt(s, "STORE", { x: dx, y: top, w: dw, h: 0.28, fontSize: 11, bold: true, color: C.text2, charSpacing: 1 });
    card(s, dx, top + 0.95, dw, 3.2, { name: "store" });
    await iconCircle(s, "FiDatabase", dx + 0.6, top + 1.15, 0.55);
    txt(s, "SQLite · WAL", { x: dx + 0.12, y: top + 1.85, w: dw - 0.24, h: 0.3, fontSize: 14, bold: true, align: "center" });
    txt(s, "bitemporal facts\nsources & trust\ndependencies\naudit events", { x: dx + 0.12, y: top + 2.25, w: dw - 0.24, h: 1.7, fontSize: 12, color: C.text2, align: "center", lineSpacingMultiple: 1.15 });
    // column E: humans
    const ex = 11.0, ew = CW + M - 11.0;
    txt(s, "PEOPLE", { x: ex, y: top, w: ew, h: 0.28, fontSize: 11, bold: true, color: C.text2, charSpacing: 1 });
    const ui = [["FiMonitor", "Web console", "9 views"], ["FiTerminal", "Terminal UI", "bare mm"]];
    y = top + 0.95;
    for (const [i, h, b] of ui) {
      card(s, ex, y, ew, 1.45, { name: "ui" });
      await iconCircle(s, i, ex + (ew - 0.45) / 2, y + 0.15, 0.45);
      txt(s, h, { x: ex + 0.05, y: y + 0.68, w: ew - 0.1, h: 0.3, fontSize: 12, bold: true, align: "center" });
      txt(s, b, { x: ex + 0.05, y: y + 0.98, w: ew - 0.1, h: 0.3, fontSize: 11, color: C.text2, align: "center" });
      y += 1.75;
    }
    // arrows
    const arrow = (x1, y1, x2, y2) => s.addShape(pres.ShapeType.line, { x: x1, y: y1, w: x2 - x1, h: y2 - y1, line: { color: HEX.accent1, width: 1.5, endArrowType: "triangle" }, objectName: oid("arrow") });
    arrow(M + 2.03, 3.9, bx - 0.05, 3.9);
    for (const yy of [top + 1.25, top + 2.5, top + 3.75]) arrow(bx + bw + 0.03, yy, cx - 0.05, yy);
    arrow(cx + cw + 0.03, 3.9, dx - 0.05, 3.9);
    arrow(dx + dw + 0.03, 3.4, ex - 0.05, 3.4);
    arrow(dx + dw + 0.03, 5.15, ex - 0.05, 5.15);
    txt(s, "Agents never sync with each other. They share beliefs through one deterministic engine, and every answer carries its source, confidence and history.", { x: M, y: 6.42, w: CW, h: 0.4, fontSize: 14, color: C.text2 });
    s.addNotes("Architecture. Every agent connects through MCP, the mm CLI or a local HTTP API. Values pass the Parda privacy shield, then the decision engine decides what the new fact means and applies it in one SQLite transaction. People see the same memory in the web console or the terminal UI.");
  }
  // --- workflow & verdicts ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · workflow", "Every claim gets a verdict, a reason and a history");
    framedImage(s, "how-it-works.jpg", M, 1.75, 7.2, 4.05, "How MemoryMesh decides: 1 agent extracts a claim, 2 normalise, 3 decide with deterministic rules, 4 apply in one transaction (history kept, dependents marked stale, audit log)");
    txt(s, "claim: server_a · python_version = 3.12 · prod · ops-team", { x: M, y: 5.98, w: 7.2, h: 0.32, fontSize: 13, color: C.text2, fontFace: MONO });
    const V = [
      ["NEW", "3ECF8E", "first fact for a slot"],
      ["DUPLICATE", "38BDF8", "corroborates; trust goes up"],
      ["MODIFY", "60A5FA", "refines: 3.12 → 3.12.4"],
      ["REPLACE", "2DD4BF", "newer and trusted; old kept"],
      ["COEXIST", "A3E635", "other context or multi-value"],
      ["BACKFILL", "7C8796", "late news about the past"],
      ["QUARANTINE", "F5A524", "low-trust contradiction held"],
      ["PROMOTE", "22C3E6", "an independent source agrees"],
      ["REJECT", "F04438", "refuted; source loses trust"],
      ["CASCADE", "FB7A3C", "dependents marked stale"],
    ];
    let y = 1.75;
    for (const [v, c, d] of V) {
      chip(s, v, 8.25, y + 0.04, 1.45, 0.32, c);
      txt(s, d, { x: 9.85, y, w: 2.9, h: 0.4, fontSize: 14, valign: "middle" });
      y += 0.455;
    }
    s.addNotes("The agent's model extracts a structured claim. MemoryMesh normalises it, picks one of ten verdicts with deterministic rules, and applies it in a single transaction. History is never deleted, dependants go stale, and every step lands in the audit log with its reason.");
  }
  // --- key technologies ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · key technologies", "Built as one small, fast, local binary");
    const T = [
      ["FiCpu", "Rust 2021", "Single 4.9 MB binary for macOS, Linux and Windows"],
      ["FiDatabase", "SQLite · WAL", "rusqlite (bundled). BEGIN IMMEDIATE writes for many agents"],
      ["FiLink", "MCP · JSON-RPC 2.0", "stdio server, 5 tools, batches and CRLF tolerated"],
      ["FiMonitor", "tiny_http console", "127.0.0.1 only, per-run token, CSP, 9 views"],
      ["FiShare2", "vis-network 9.1.9", "Memory graph, vendored and SRI-checked, works offline"],
      ["FiShield", "Parda", "Local PII detection (author's own open-source tool)"],
      ["FiTerminal", "ratatui + crossterm", "Terminal UI that opens on a bare mm"],
      ["FiTool", "clap · serde · chrono", "CLI, JSON and time handling"],
    ];
    const cw = (CW - 3 * 0.31) / 4;
    for (let i = 0; i < T.length; i++) {
      const [ico, h, b] = T[i];
      const x = M + (i % 4) * (cw + 0.31), y = 1.75 + Math.floor(i / 4) * 2.5;
      card(s, x, y, cw, 2.25);
      await iconCircle(s, ico, x + 0.25, y + 0.25, 0.56);
      txt(s, h, { x: x + 0.25, y: y + 0.98, w: cw - 0.5, h: 0.34, fontSize: 16, bold: true });
      txt(s, b, { x: x + 0.25, y: y + 1.36, w: cw - 0.5, h: 0.8, fontSize: 14, color: C.text2 });
    }
    s.addNotes("Everything ships as one Rust binary. SQLite in WAL mode stores the memory; writes take an immediate lock so concurrent agents queue instead of failing. MCP over stdio is how agents talk to it. The console is a local web app; the graph uses vis-network served offline. Parda is optional and is the author's own earlier project. The terminal UI opens when you type mm on its own.");
  }
  // --- what we built ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · built during the hackathon", "What we built during SNH'26");
    const B = [
      "Decision engine with 10 verdicts, including quarantine, promote / reject and cascade",
      "Bitemporal store with time travel (recall --as-of) and out-of-order backfill",
      "Learned source trust (Beta α/β) and per-attribute confidence half-life",
      "MCP server (5 tools), mm CLI and a local HTTP API",
      "mm setup: connects Claude Code, Claude Desktop, Cursor, Windsurf, Gemini CLI, Codex CLI",
      "mm doctor: a live MCP handshake with each agent's configured command",
      "Web console: overview, graph, facts, timeline, privacy, conflicts, agents, ask, teach",
      "Terminal UI on a bare mm, for the same controls in a terminal",
      "Parda privacy shield that scans each value with its attribute as context",
      "Local security: Host and Origin checks, per-run token, CSP; blocked agents are refused",
      "50 automated tests (49 #[test] + 1 doctest); CI on Linux, macOS and Windows",
    ];
    const ck = await ic("FiCheck");
    let y = 1.72;
    for (const b of B) {
      s.addImage({ data: ck, x: M, y: y + 0.07, w: 0.24, h: 0.24, altText: "check", objectName: oid("check") });
      txt(s, b, { x: M + 0.4, y, w: 7.95, h: 0.38, fontSize: 14, valign: "middle" });
      y += 0.44;
    }
    const S = [["10/10", "benchmark questions right (latest-wins: 4/10)"], ["~25k", "claims decided per second on a laptop CPU"], ["0", "LLM calls inside MemoryMesh"]];
    y = 1.72;
    for (const [big, lab] of S) {
      card(s, 9.35, y, CW + M - 9.35, 1.5);
      txt(s, big, { x: 9.6, y: y + 0.15, w: 3.0, h: 0.75, fontSize: 40, bold: true, color: C.accent1 });
      txt(s, lab, { x: 9.6, y: y + 0.9, w: 3.0, h: 0.5, fontSize: 12, color: C.text2 });
      y += 1.7;
    }
    s.addNotes("Everything on this slide was built during the hackathon. Numbers on the right are from mm bench on an Apple M4: 10 of 10 conflict questions answered correctly versus 4 for latest-wins, about 25 thousand claims per second, and no LLM calls inside the engine.");
  }
  // --- console screenshots ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · the console", "The console shows what every agent believes, and why");
    framedImage(s, "console-overview.jpg", M, 1.72, 7.75, 4.84, "Console overview: believed facts, open conflicts, verdict mix, latest decisions, needs attention and learned source trust");
    framedImage(s, "console-graph.jpg", 9.06, 1.72, 3.67, 2.295, "Memory graph: entities, facts, supersession and dependency edges");
    framedImage(s, "console-conflicts.jpg", 9.06, 4.265, 3.67, 2.295, "Conflicts: a held low-trust claim next to the current belief, with accept and reject");
    txt(s, "Overview", { x: M, y: 6.62, w: 3, h: 0.28, fontSize: 11, color: C.text2 });
    txt(s, "Memory graph  ·  Conflicts", { x: 9.06, y: 6.62, w: 3.67, h: 0.28, fontSize: 11, color: C.text2 });
    s.addNotes("Real screenshots from a demo database. The overview shows the verdict mix, latest decisions and source trust. The graph links entities to facts with supersession and dependency edges. Conflicts puts a held claim next to the current belief so a person can accept or reject it.");
  }
  // --- time travel ---
  {
    const s = content("03 Solution overview", "03", "Solution overview · temporal reasoning", "Bitemporal: ask what was true at any moment");
    const w = (CW - 0.33) / 2;
    framedImage(s, "time-travel.jpg", M, 1.72, w, w * 9 / 16, "Timeline of server_a python_version in prod: 3.9, 3.10, then 3.12.4; as of 2026-02-01 the answer is 3.10; a 2.7 claim from low-trust Slack is quarantined");
    framedImage(s, "console-ask.jpg", M + w + 0.33, 1.72, w, w / 1.6, "Ask view: server_a.python_version@prod is 3.12.4 with confidence 0.94 and a history bar of 3.9, 3.10, 3.12, 3.12.4");
    const P = [
      ["FiClock", "Two clocks per fact", "valid_from / valid_to for the world, recorded_at for the memory"],
      ["FiRewind", "Late news is backfilled", "spliced into history; the current belief stays untouched"],
      ["FiSearch", "recall --as-of 2026-02-01", "answers 3.10 for the demo server, not today's 3.12.4"],
    ];
    const cw = (CW - 2 * 0.31) / 3;
    for (let i = 0; i < 3; i++) {
      const x = M + i * (cw + 0.31), y = 5.55;
      await iconCircle(s, P[i][0], x, y + 0.05, 0.46);
      txt(s, P[i][1], { x: x + 0.6, y, w: cw - 0.6, h: 0.3, fontSize: 14, bold: true });
      txt(s, P[i][2], { x: x + 0.6, y: y + 0.32, w: cw - 0.6, h: 0.75, fontSize: 13, color: C.text2 });
    }
    s.addNotes("Every fact has a valid-time interval and a record time. You can ask what was true on any date. Late information about the past is backfilled into history without changing today's belief.");
  }

  // ================= 04 AI TRACK =================
  pres.addSection({ title: "04 AI approach" });
  {
    const s = content("04 AI approach", "04", "Track-specific · AI approach", "AI approach: tool-using agents over a deterministic memory");
    const steps = [
      ["FiMessageSquare", "User asks an agent", "Claude Code, Codex, Gemini CLI, Cursor …"],
      ["FiCpu", "Agent's LLM extracts a claim", "subject, attribute, value, context, source"],
      ["FiGitMerge", "MCP remember", "engine returns a verdict and its reason"],
      ["FiDatabase", "MCP recall / why", "belief, confidence, timeline, provenance"],
      ["FiCheckCircle", "LLM answers, grounded", "cites the source; flags held conflicts"],
    ];
    const sw = (CW - 4 * 0.3) / 5;
    for (let i = 0; i < steps.length; i++) {
      const x = M + i * (sw + 0.3), y = 1.8;
      card(s, x, y, sw, 2.2, { line: i === 2 || i === 3 ? C.accent1 : C.accent6 });
      await iconCircle(s, steps[i][0], x + 0.2, y + 0.2, 0.5);
      txt(s, steps[i][1], { x: x + 0.2, y: y + 0.85, w: sw - 0.35, h: 0.6, fontSize: 14, bold: true });
      txt(s, steps[i][2], { x: x + 0.2, y: y + 1.45, w: sw - 0.35, h: 0.7, fontSize: 12, color: C.text2 });
      if (i < 4) s.addShape(pres.ShapeType.line, { x: x + sw + 0.03, y: y + 1.1, w: 0.24, h: 0, line: { color: HEX.accent1, width: 1.5, endArrowType: "triangle" }, objectName: oid("arrow") });
    }
    const K = [
      ["Category", "Agents and tool use over MCP. MemoryMesh is the long-term memory tool every agent calls."],
      ["Retrieval", "Structured, not vector RAG: exact slots (subject, attribute, context) plus valid time."],
      ["Generation", "Done by the calling agent's own model. MemoryMesh makes zero LLM calls, so verdicts are reproducible."],
    ];
    const kw = (CW - 2 * 0.31) / 3;
    for (let i = 0; i < 3; i++) {
      const x = M + i * (kw + 0.31), y = 4.35;
      card(s, x, y, kw, 2.15);
      txt(s, K[i][0], { x: x + 0.25, y: y + 0.22, w: kw - 0.5, h: 0.32, fontSize: 16, bold: true, color: C.accent1 });
      txt(s, K[i][1], { x: x + 0.25, y: y + 0.65, w: kw - 0.5, h: 1.4, fontSize: 16, color: C.text1 });
    }
    s.addNotes("Our AI approach is agentic tool use. The agent's own model turns conversation into structured claims and calls remember. MemoryMesh decides deterministically and hands back a verdict. When the agent needs a fact it calls recall or why and gets the belief with its source and history. We deliberately keep the LLM out of the decision so results are fast, cheap and reproducible.");
  }
  {
    const s = content("04 AI approach", "04", "Track-specific · AI-powered components", "What agents get, and what the memory learns");
    const rows = [
      [{ text: "MCP tool", options: { bold: true, color: C.text2 } }, { text: "What the agent gets back", options: { bold: true, color: C.text2 } }],
      ["remember", "verdict (NEW, REPLACE, QUARANTINE …) with the reason, and a privacy note when PII was shielded"],
      ["recall", "current belief, or the belief as of a date, with confidence, source, trust and full timeline"],
      ["search", "matching current memories across entities and values"],
      ["why", "provenance, reasoning, lineage, dependencies and the audit trail of a fact"],
      ["conflicts", "open problems: quarantined claims and stale facts that need re-verification"],
    ].map((r, i) => i === 0 ? r : [{ text: r[0], options: { fontFace: MONO, bold: true, color: C.accent1 } }, { text: r[1] }]);
    s.addTable(rows, {
      x: M, y: 1.75, w: 7.4, colW: [1.6, 5.8], fontSize: 14, color: C.text1, fill: { color: C.background2 },
      border: { type: "solid", pt: 0.75, color: HEX.accent6 }, valign: "middle", margin: [6, 10, 6, 10], rowH: 0.62,
    });
    const L = [
      ["FiTrendingUp", "Learned source trust", "Beta(α, β) per source: corroborated → α + 1, refuted by trusted evidence → β + 2"],
      ["FiClock", "Confidence decay", "per-attribute half-life marks volatile facts \"needs re-verification\""],
      ["FiPauseCircle", "Quarantine & promotion", "low-trust contradictions wait; an independent source promotes them"],
      ["FiLayers", "Cascade staleness", "when an upstream fact changes, dependants go stale transitively"],
    ];
    let y = 1.75;
    for (const [i, h, b] of L) {
      card(s, 8.35, y, CW + M - 8.35, 1.08);
      await iconCircle(s, i, 8.55, y + 0.24, 0.5);
      txt(s, h, { x: 9.25, y: y + 0.14, w: 3.3, h: 0.3, fontSize: 14, bold: true });
      txt(s, b, { x: 9.25, y: y + 0.45, w: 3.3, h: 0.6, fontSize: 12, color: C.text2 });
      y += 1.2;
    }
    s.addNotes("Agents see five MCP tools. Inside, the memory learns without a neural model: each source has a Beta trust distribution updated by outcomes, volatile attributes decay on a half-life, low-trust contradictions are quarantined until an independent source agrees, and changes cascade to dependent facts.");
  }
  // --- checklist 1/2 ---
  {
    const s = content("04 AI approach", "04", "AI track checklist · 1 of 2", "AI checklist: models, data, training, hardware");
    const R = [
      ["Models used", "None inside MemoryMesh. It is the memory the agents call. Tested live with Claude Code (claude-opus-5-5, plus claude-haiku-5-5 for a helper step) and Codex CLI (model as logged: gpt-6.2-astra)."],
      ["Model / provider", "Supplied by each agent: Anthropic (Claude Code, Claude Desktop), OpenAI (Codex CLI), Google (Gemini CLI), and Cursor / Windsurf with their own model choice."],
      ["Dataset(s)", "No training data. A scripted conflict scenario (mm demo: DevOps + personal assistant) and a synthetic load test (mm bench: 20,000 claims, 2,000 queries). PII in tests is synthetic."],
      ["Fine-tuning", "None."],
      ["Training time", "Not applicable. Source trust updates online, one claim at a time."],
      ["GPU · VRAM / memory", "None. CPU only: Apple M4, 16 GB RAM. One 4.9 MB binary; SQLite file on disk."],
      ["Embeddings / vector DB", "None, by design. Similarity search cannot tell 3.10 from 3.12 or prod from staging. Exact slots with valid-time intervals make contradictions detectable and answers reproducible."],
    ].map(([k, v]) => [{ text: k, options: { bold: true, color: C.accent1 } }, { text: v }]);
    s.addTable(R, {
      x: M, y: 1.72, w: CW, colW: [2.75, CW - 2.75], fontSize: 16, color: C.text1, fill: { color: C.background2 },
      border: { type: "solid", pt: 0.75, color: HEX.accent6 }, valign: "middle", margin: [8, 12, 8, 12],
    });
    s.addNotes("Honest answers to the AI checklist. There is no model inside MemoryMesh: it is the memory the agents call. No dataset, no fine-tuning, no training, no GPU, and no vector database. We chose exact slots over embeddings because similarity search cannot distinguish 3.10 from 3.12, which is exactly the conflict we must catch.");
  }
  // --- checklist 2/2 ---
  {
    const s = content("04 AI approach", "04", "AI track checklist · 2 of 2", "AI checklist: tokens, latency, pipeline");
    const hdr = (t) => ({ text: t, options: { bold: true, color: C.text2 } });
    const R = [
      [hdr("Scenario (real runs)"), hdr("Tokens, as reported")],
      [{ text: "Codex CLI over MCP: 3 × remember (with PII), recall, search" }, { text: "12,848 tokens total (Codex summary line)" }],
      [{ text: "Claude Code, headless: 1 recall, 3 turns, 7.0 s" }, { text: "Opus 5.5: 8 in, 382 out; 70,761 cache-write and 194,957 cache-read prompt tokens*. Haiku 5.5: 1,232 in, 24 out" }],
      [{ text: "MemoryMesh's own share of agent context" }, { text: "5 tool schemas: 2,523 chars (~630 tokens). One full recall answer: 653 chars (~163 tokens). Estimate: chars ÷ 4" }],
    ];
    s.addTable(R, {
      x: M, y: 1.72, w: 7.65, colW: [3.25, 4.4], fontSize: 14, color: C.text1, fill: { color: C.background2 },
      border: { type: "solid", pt: 0.75, color: HEX.accent6 }, valign: "middle", margin: [5, 8, 5, 8],
    });
    txt(s, "* Most prompt tokens are Claude Code's own system prompt and the tool schemas of every MCP server installed on the test machine, not MemoryMesh. Logs: docs/evidence/ and submissions/evidence/.", { x: M, y: 4.62, w: 7.65, h: 0.62, fontSize: 11, color: C.text2 });
    card(s, M, 5.4, 7.65, 1.2);
    txt(s, [
      { text: "Pipeline  ", options: { bold: true, color: C.accent1 } },
      { text: "agent LLM → MCP tool call → Parda scan → decision engine → SQLite (WAL) → redacted answer → agent LLM" },
    ], { x: M + 0.25, y: 5.4, w: 7.15, h: 1.2, fontSize: 15, valign: "middle" });
    const L = [
      ["24.6k–27.3k", "claims/s", "decide + apply + audit, 20,000 claims (mm bench, 2 runs)"],
      ["0.019–0.023", "ms / query", "context-aware recall, 2,000 queries"],
      ["5–21", "ms / agent", "MCP spawn + initialize + tools/list + recall (mm doctor)"],
      ["7.0", "s end to end", "Claude Code recall; the LLM dominates"],
    ];
    let y = 1.72;
    for (const [big, unit, lab] of L) {
      card(s, 8.6, y, CW + M - 8.6, 1.13);
      txt(s, [{ text: big, options: { bold: true, color: C.accent1, fontSize: 24 } }, { text: "  " + unit, options: { color: C.text1, fontSize: 13, bold: true } }], { x: 8.8, y: y + 0.1, w: 3.8, h: 0.48, valign: "middle" });
      txt(s, lab, { x: 8.8, y: y + 0.6, w: 3.8, h: 0.45, fontSize: 11, color: C.text2 });
      y += 1.24;
    }
    s.addNotes("Token usage from real runs: the Codex session with five MemoryMesh tool calls used 12,848 tokens. A headless Claude Code recall used 8 fresh input and 382 output tokens, with most of the prompt served from cache; that prompt is Claude Code's own and the test machine's other MCP servers. MemoryMesh itself adds about 630 tokens of tool schemas and about 160 tokens per full recall answer. Latency: 25 to 27 thousand claims per second, about 0.02 milliseconds per recall, 5 to 21 milliseconds for a full MCP handshake.");
  }
  // --- privacy evidence ---
  {
    const s = content("04 AI approach", "04", "Evidence · Parda privacy shield", "Raw PII stays on the machine; agents get tags");
    framedImage(s, "console-privacy.jpg", M, 1.72, 6.75, 4.22, "Privacy view: customer_priya email, phone and pan_number detected; agents receive [EMAIL_4], [PHONE_1] and [PAN_2]; a test box shows a sentence with name, email, phone and PAN tagged");
    txt(s, "Re-test after the fix, demo database: pan_number → [PAN_2]", { x: M, y: 6.05, w: 6.75, h: 0.3, fontSize: 11, color: C.text2 });
    const x = 7.7, w = CW + M - 7.7;
    txt(s, "Codex CLI → MemoryMesh over MCP (real run)", { x, y: 1.72, w, h: 0.32, fontSize: 14, bold: true, color: C.accent1 });
    const R = [
      [{ text: "Sent", options: { bold: true, color: C.text2 } }, { text: "Agent received", options: { bold: true, color: C.text2 } }],
      [{ text: "priya.sharma@example.com", options: { fontFace: MONO } }, { text: "[EMAIL_4]  ✓", options: { fontFace: MONO, color: "38BDF8" } }],
      [{ text: "+91 98765 43210", options: { fontFace: MONO } }, { text: "[PHONE_1]  ✓", options: { fontFace: MONO, color: "F5A524" } }],
      [{ text: "ABCDE1234F (pan)", options: { fontFace: MONO } }, { text: "ABCDE1234F  ✕", options: { fontFace: MONO, color: "F04438" } }],
    ];
    s.addTable(R, { x, y: 2.15, w, colW: [3.05, w - 3.05], fontSize: 12, color: C.text1, fill: { color: C.background2 }, border: { type: "solid", pt: 0.75, color: HEX.accent6 }, valign: "middle", margin: [5, 8, 5, 8], rowH: 0.42 });
    card(s, x, 4.3, w, 2.2);
    txt(s, "Finding and fix", { x: x + 0.22, y: 4.45, w: w - 0.44, h: 0.3, fontSize: 14, bold: true });
    txt(s, "Parda needs a label to recognise a PAN: a bare ABCDE1234F is not detected, \"pan: ABCDE1234F\" is. MemoryMesh now scans every value with its attribute as context, so pan_number is shielded. The Codex log predates this fix; the screenshot is the re-test.", { x: x + 0.22, y: 4.82, w: w - 0.44, h: 1.6, fontSize: 13, color: C.text2 });
    s.addNotes("We tested the privacy shield with a real Codex session. Email and phone were redacted before the agent saw them. The PAN went through, because Parda only recognises a PAN when it has a label. We fixed that by scanning each value with its attribute name as context. The screenshot is the re-test: pan_number is now shielded as PAN_2. The raw value stays local so conflict detection stays exact.");
  }
  // --- doctor ---
  {
    const s = content("04 AI approach", "04", "Evidence · agent integrations", "Works with every MCP agent: 6 of 6 pass a live handshake");
    framedImage(s, "agents.jpg", M, 1.72, 5.9, 5.9 * 9 / 16, "MemoryMesh hub connected over MCP to Claude Code, Claude Desktop, Cursor, Windsurf, Gemini CLI and Codex CLI, plus shell CLI and HTTP API");
    txt(s, "mm setup writes MemoryMesh into each agent's own config. mm doctor then launches exactly that command and runs initialize → tools/list → recall against a throw-away database.", { x: M, y: 5.2, w: 5.9, h: 0.95, fontSize: 14, color: C.text2 });
    const x = 6.85, w = CW + M - 6.85;
    const hdr = (t) => ({ text: t, options: { bold: true, color: C.text2 } });
    const D = [
      ["Claude Code", "~/.claude.json", "9"],
      ["Claude Desktop", "…/claude_desktop_config.json", "7"],
      ["Cursor", "~/.cursor/mcp.json", "8"],
      ["Windsurf", "…/windsurf/mcp_config.json", "5"],
      ["Gemini CLI", "~/.gemini/settings.json", "6"],
      ["Codex CLI", "~/.codex/config.toml", "5"],
    ];
    const rows = [[hdr("Agent"), hdr("Config file"), hdr("Tools"), hdr("ms")]].concat(D.map(([a, c, ms]) => [
      { text: "✓ " + a, options: { bold: true, color: C.accent1 } }, { text: c, options: { fontFace: MONO, fontSize: 11, color: C.text2 } }, { text: "5", options: { align: "center" } }, { text: ms, options: { align: "right" } },
    ]));
    s.addTable(rows, { x, y: 1.72, w, colW: [1.75, w - 1.75 - 0.7 - 0.55, 0.7, 0.55], fontSize: 13, color: C.text1, fill: { color: C.background2 }, border: { type: "solid", pt: 0.75, color: HEX.accent6 }, valign: "middle", margin: [5, 8, 5, 8], rowH: 0.5 });
    txt(s, "mm doctor, 8 Dec 2026, Apple M4. An earlier run measured 5–21 ms. Real agent sessions: Codex CLI (5 tool calls) and Claude Code (recall, remember), logs in docs/evidence/.", { x, y: 5.4, w, h: 0.8, fontSize: 12, color: C.text2 });
    s.addNotes("mm setup registers MemoryMesh in every agent it finds. mm doctor proves it works: it reads each agent's config, launches the exact command, and does a full MCP handshake and a recall. All six agents pass with five tools each, in single-digit milliseconds. We also ran real sessions through Codex CLI and Claude Code.");
  }

  // ================= 05 IMPACT & DEMO =================
  pres.addSection({ title: "05 Impact & demo" });
  {
    const s = content("05 Impact & demo", "05", "Impact & demo summary", "Impact: right answers where naive memory fails");
    card(s, M, 1.72, 6.2, 4.85);
    s.addChart(pres.ChartType.bar, [{ name: "Correct answers", labels: ["Append-only", "Latest-wins", "MemoryMesh"], values: [0, 4, 10] }], {
      x: M + 0.15, y: 1.85, w: 5.9, h: 3.55, barDir: "bar", barGapWidthPct: 60,
      chartColors: [HEX.accent4, HEX.accent2, HEX.accent1],
      showTitle: true, title: "Correct answers out of 10 conflict questions (mm bench)", titleColor: HEX.dk1, titleFontSize: 14, titleFontFace: "+mn-lt",
      showValue: true, dataLabelPosition: "outEnd", dataLabelColor: HEX.dk1, dataLabelFontSize: 14, dataLabelFontFace: "+mn-lt", dataLabelFontBold: true,
      catAxisLabelColor: HEX.dk2, catAxisLabelFontSize: 13, catAxisLabelFontFace: "+mn-lt",
      valAxisHidden: true, valAxisMinVal: 0, valAxisMaxVal: 11, valGridLine: { style: "none" }, catGridLine: { style: "none" },
      catAxisLineShow: false, showLegend: false,
    });
    txt(s, "Questions cover updates, refinements, contexts, past dates, late backfill, unreliable sources and corroboration.", { x: M + 0.25, y: 5.5, w: 5.7, h: 0.9, fontSize: 13, color: C.text2 });
    const D = [
      ["FiCheckSquare", "Deterministic and explainable", "every verdict has a reason; zero LLM calls, so it is reproducible"],
      ["FiClock", "Bitemporal, never forgets", "history is kept; ask about any date"],
      ["FiTrendingUp", "Learns whom to trust", "low-trust contradictions are held, not believed"],
      ["FiLock", "Private by default", "with Parda, raw PII never leaves the machine"],
      ["FiZap", "Every agent, one binary", "local-first, MCP for six agents, console and TUI"],
    ];
    let y = 1.72;
    for (const [i, h, b] of D) {
      await iconCircle(s, i, 7.2, y + 0.05, 0.5);
      txt(s, h, { x: 7.9, y, w: 4.83, h: 0.32, fontSize: 15, bold: true });
      txt(s, b, { x: 7.9, y: y + 0.34, w: 4.83, h: 0.5, fontSize: 13, color: C.text2 });
      y += 0.98;
    }
    s.addNotes("Expected impact: fewer wrong actions from stale or rumoured facts, an audit trail for every belief, and one memory shared by all of a developer's agents. On our benchmark of ten conflict questions, append-only memory gets none right, latest-wins gets four, MemoryMesh gets all ten. Differentiators: deterministic and explainable, bitemporal, learns source trust, private by default, and works with every MCP agent from one local binary.");
  }
  {
    const s = content("05 Impact & demo", "05", "Impact & demo summary · demo flow", "Demo flow in under five minutes");
    const F = [
      ["Connect", "mm setup registers six agents; mm doctor shows 6 of 6 passing.", "mm setup && mm doctor"],
      ["Load conflicts", "Loads the DevOps and personal-assistant conflict scenario.", "mm demo --fresh"],
      ["Catch a rumour", "A bot claims Python 2.7: Teach shows QUARANTINE, Conflicts rejects it.", "console: Teach → Conflicts"],
      ["Time travel", "Ask server_a.python_version as of 2026-02-01: the answer is 3.10.", "recall … --as-of 2026-02-01"],
      ["Privacy", "Codex stores customer PII; the Privacy page shows what agents receive.", "codex → remember (MCP)"],
      ["Many agents", "Claude Code recalls over MCP; block an agent and its calls are refused.", "Agents → Allowed / Blocked"],
    ];
    const cw = (CW - 2 * 0.31) / 3;
    for (let i = 0; i < F.length; i++) {
      const x = M + (i % 3) * (cw + 0.31), y = 1.72 + Math.floor(i / 3) * 2.45;
      card(s, x, y, cw, 2.2);
      s.addShape(pres.ShapeType.ellipse, { x: x + 0.25, y: y + 0.25, w: 0.55, h: 0.55, fill: { color: C.accent1 }, line: { color: C.accent1, width: 0.5 }, objectName: oid("step") });
      txt(s, String(i + 1), { x: x + 0.25, y: y + 0.25, w: 0.55, h: 0.55, fontSize: 18, bold: true, color: C.background1, align: "center", valign: "middle" });
      txt(s, F[i][0], { x: x + 0.95, y: y + 0.3, w: cw - 1.15, h: 0.45, fontSize: 17, bold: true, valign: "middle" });
      txt(s, F[i][1], { x: x + 0.25, y: y + 0.95, w: cw - 0.5, h: 0.8, fontSize: 14, color: C.text2 });
      txt(s, F[i][2], { x: x + 0.25, y: y + 1.72, w: cw - 0.5, h: 0.3, fontSize: 12, color: C.accent1, fontFace: MONO });
    }
    s.addNotes("Demo flow. One: connect every agent and verify with doctor. Two: load the conflict scenario. Three: a low-trust bot claims Python 2.7; the Teach view previews the quarantine and the Conflicts view resolves it. Four: time travel to February. Five: Codex stores customer PII and the Privacy page shows what agents receive. Six: Claude Code recalls over MCP, and blocking an agent refuses its calls.");
  }
  {
    const s = content("05 Impact & demo", "05", "Demo · teach before you store", "Preview the verdict before anything is stored");
    framedImage(s, "console-teach.jpg", M, 1.72, 7.6, 4.75, "Teach view: server_a.python_version = 2.7 from rumor-bot in prod would be QUARANTINE, because it contradicts fact 8 backed by ops-team (trust 0.91)");
    const x = 8.6, w = CW + M - 8.6;
    card(s, x, 1.72, w, 4.75);
    txt(s, "What the screenshot shows", { x: x + 0.25, y: 1.92, w: w - 0.5, h: 0.32, fontSize: 15, bold: true });
    txt(s, [
      { text: "server_a.python_version = 2.7 from rumor-bot", options: { bullet: { indent: 16 }, breakLine: true } },
      { text: "Would be QUARANTINE: source trust 0.36 contradicts fact #8 backed by ops-team (trust 0.91)", options: { bullet: { indent: 16 }, breakLine: true } },
      { text: "Nothing is stored until you confirm; agents get the same verdict through MCP", options: { bullet: { indent: 16 } } },
    ], { x: x + 0.25, y: 2.4, w: w - 0.5, h: 3.9, fontSize: 16, color: C.text2, paraSpaceAfter: 14 });
    s.addNotes("The Teach view runs the decision engine as a dry run. A low-trust source claiming Python 2.7 would be quarantined, and the reason names the trusted fact it contradicts. Nothing is written until you confirm.");
  }

  // ================= CLOSING =================
  pres.addSection({ title: "Closing" });
  {
    const s = content("Closing", "→", "Try it", "Try MemoryMesh in a minute");
    card(s, M, 1.72, 7.4, 3.0);
    txt(s, [
      { text: "cargo install --git https://github.com/deadhearth01/memory-mesh", options: { breakLine: true } },
      { text: "mm setup          ", options: {} }, { text: "# connect every agent", options: { color: C.accent4, breakLine: true } },
      { text: "mm doctor         ", options: {} }, { text: "# verify each one", options: { color: C.accent4, breakLine: true } },
      { text: "mm demo --fresh   ", options: {} }, { text: "# load the conflict scenario", options: { color: C.accent4, breakLine: true } },
      { text: "mm serve --open   ", options: {} }, { text: "# web console", options: { color: C.accent4, breakLine: true } },
      { text: "mm                ", options: {} }, { text: "# terminal UI", options: { color: C.accent4 } },
    ], { x: M + 0.3, y: 1.9, w: 6.85, h: 2.65, fontFace: MONO, fontSize: 12, lineSpacingMultiple: 1.3, valign: "middle" });
    txt(s, [
      { text: "GitHub  ", options: { bold: true, color: C.accent1 } },
      { text: "github.com/deadhearth01/memory-mesh", options: { hyperlink: { url: "https://github.com/deadhearth01/memory-mesh" }, color: C.text1 } },
    ], { x: M, y: 5.0, w: 7.4, h: 0.35, fontSize: 16 });
    txt(s, "MIT licensed. Note: mm demo --fresh wipes the local memory first.", { x: M, y: 5.42, w: 7.4, h: 0.32, fontSize: 12, color: C.text2 });
    const x = 8.35, w = CW + M - 8.35;
    card(s, x, 1.72, w, 4.02);
    txt(s, "Disclosures", { x: x + 0.25, y: 1.92, w: w - 0.5, h: 0.32, fontSize: 15, bold: true });
    txt(s, [
      { text: "Parda: the author's own open-source PII filter (github.com/deadhearth01/parda), optional", options: { bullet: { indent: 14 }, breakLine: true } },
      { text: "vis-network 9.1.9 (vendored) for the graph; Rust crates rusqlite / SQLite, tiny_http, clap, serde, chrono, ratatui, crossterm", options: { bullet: { indent: 14 }, breakLine: true } },
      { text: "Illustrations made with Codex CLI image generation; screenshots are real captures of a demo database", options: { bullet: { indent: 14 }, breakLine: true } },
      { text: "All numbers measured on an Apple M4; logs in docs/evidence and submissions/evidence", options: { bullet: { indent: 14 } } },
    ], { x: x + 0.25, y: 2.35, w: w - 0.5, h: 3.25, fontSize: 12, color: C.text2, paraSpaceAfter: 8 });
    s.addNotes("Install with cargo, run mm setup to connect your agents, mm doctor to check them, mm demo to load the scenario, then open the console or just type mm for the terminal UI. Disclosures: Parda is my own earlier open-source project; the graph uses vis-network; illustrations were generated with Codex; every number comes from a measured run.");
  }

  await pres.writeFile({ fileName: OUT });
  await applyTheme(OUT, THEME);
  console.log("wrote", OUT);
})().catch((e) => { console.error(e); process.exit(1); });
