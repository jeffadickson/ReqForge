use crate::ExportError;
use reqforge_core::{ClosureReport, MetricsReport};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Optional hot-link configuration for the interactive Detail HTML Closure Dashboard.
#[derive(Debug, Clone, Default)]
pub struct HtmlOptions {
    pub live_mode: bool,
    /// When true, the browser dashboard polls `/api/fingerprint` and auto-refreshes on workspace edits.
    pub watch_mode: bool,
    /// Absolute local workspace root used to build `vscode://file/...` editor hot-links.
    pub workspace_root: Option<String>,
    /// Optional web repository URL prefix (e.g., `https://github.com/org/repo/blob/main`).
    pub repo_url: Option<String>,
}

/// Render a self-contained, zero-CDN interactive Detail HTML Closure Dashboard with:
/// - "A requirements tracer for the agentic and human era" positioning
/// - Interactive SVG Open-Requirements Burn-Down & Closure Velocity Chart
/// - Per-language & per-tag metrics breakdowns + Open Requirements Priority Queue
/// - Deep `#req=<ID>` URL hash hot-links, Parent/Child hot-links, and `vscode://` + web source hot-links
/// - AST code spans with line-by-line coverage hit gutters & structured doc-comment summaries
// @req[impl RF-UI-001@v1]
pub fn render_html_dashboard<S: Serialize>(
    report: &ClosureReport,
    source_snippets: &BTreeMap<String, S>,
    metrics: Option<&MetricsReport>,
    options: &HtmlOptions,
) -> Result<String, ExportError> {
    let payload = render_dashboard_json(report, source_snippets, metrics, options)?;
    // Safely escape `</` so embedded JSON can never close the <script> tag.
    let json_safe = serde_json::to_string(&payload)?.replace("</", "<\\/");
    let title = escape_html(&format!(
        "ReqForge — {} ({}) | Requirements Tracer for the Agentic & Human Era",
        report.project, report.project_version
    ));

    Ok(HTML_TEMPLATE
        .replace("__TITLE__", &title)
        .replace("__DATA_JSON__", &json_safe))
}

pub fn render_dashboard_json<S: Serialize>(
    report: &ClosureReport,
    source_snippets: &BTreeMap<String, S>,
    metrics: Option<&MetricsReport>,
    options: &HtmlOptions,
) -> Result<Value, ExportError> {
    Ok(serde_json::json!({
        "report": report,
        "snippets": source_snippets,
        "metrics": metrics,
        "live": options.live_mode,
        "watch": options.watch_mode,
        "workspace_root": options.workspace_root,
        "repo_url": options.repo_url,
    }))
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const HTML_TEMPLATE: &str = r##"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8" />
<meta name="viewport" content="width=device-width, initial-scale=1" />
<title>__TITLE__</title>
<style>
  :root {
    --bg: #0b0f17;
    --panel: #111827;
    --panel-2: #161f33;
    --border: #253047;
    --text: #e5ecf6;
    --muted: #90a0b7;
    --accent: #60a5fa;
    --t4: #34d399;
    --t3: #22d3ee;
    --t2: #60a5fa;
    --t1: #fbbf24;
    --t0: #f87171;
    --waived: #a78bfa;
    --stale: #fb7185;
    --code-bg: #090d14;
    --hit-bg: rgba(52, 211, 153, 0.14);
    --miss-bg: rgba(248, 113, 113, 0.18);
    --mono: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace;
    --sans: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Inter, sans-serif;
  }
  [data-theme="light"] {
    --bg: #f8fafc;
    --panel: #ffffff;
    --panel-2: #f1f5f9;
    --border: #dbe3ee;
    --text: #0f172a;
    --muted: #64748b;
    --accent: #2563eb;
    --t4: #059669;
    --t3: #0891b2;
    --t2: #2563eb;
    --t1: #d97706;
    --t0: #dc2626;
    --waived: #7c3aed;
    --stale: #e11d48;
    --code-bg: #f8fafc;
    --hit-bg: rgba(5, 150, 105, 0.12);
    --miss-bg: rgba(220, 38, 38, 0.14);
  }
  * { box-sizing: border-box; }
  body {
    margin: 0; font-family: var(--sans); background: var(--bg); color: var(--text);
    line-height: 1.45; -webkit-font-smoothing: antialiased;
  }
  a { color: var(--accent); text-decoration: none; }
  a:hover { text-decoration: underline; }
  header {
    display: flex; align-items: center; justify-content: space-between; gap: 16px;
    padding: 14px 24px; border-bottom: 1px solid var(--border); background: var(--panel);
    position: sticky; top: 0; z-index: 20;
  }
  .brand { display: flex; align-items: center; gap: 12px; }
  .logo {
    width: 36px; height: 36px; border-radius: 9px; display: grid; place-items: center;
    background: linear-gradient(135deg, #2563eb, #06b6d4); color: #fff; font-weight: 800; font-size: 15px;
  }
  .brand h1 { margin: 0; font-size: 16px; font-weight: 700; letter-spacing: -0.01em; }
  .tagline { font-size: 12px; color: var(--accent); font-weight: 600; }
  .meta { font-size: 11px; color: var(--muted); font-family: var(--mono); display: flex; gap: 12px; flex-wrap: wrap; margin-top: 2px; }
  .header-actions { display: flex; align-items: center; gap: 8px; }
  button.btn, a.hotlink {
    background: var(--panel-2); color: var(--text); border: 1px solid var(--border);
    padding: 5px 10px; border-radius: 7px; font-size: 11px; font-weight: 600; cursor: pointer;
    display: inline-flex; align-items: center; gap: 4px; text-decoration: none;
  }
  button.btn:hover, a.hotlink:hover { border-color: var(--accent); color: var(--accent); text-decoration: none; }
  main { max-width: 1460px; margin: 0 auto; padding: 20px 24px 60px; }
  .kpi-grid {
    display: grid; grid-template-columns: repeat(auto-fit, minmax(140px, 1fr)); gap: 10px; margin-bottom: 14px;
  }
  .kpi {
    background: var(--panel); border: 1px solid var(--border); border-radius: 10px; padding: 12px 14px;
    cursor: pointer; transition: border-color .15s, transform .15s;
  }
  .kpi:hover { border-color: var(--accent); transform: translateY(-1px); }
  .kpi .label { font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted); font-weight: 700; }
  .kpi .val { font-size: 24px; font-weight: 800; margin-top: 2px; font-family: var(--mono); }
  .tier-bar {
    height: 11px; border-radius: 999px; overflow: hidden; display: flex;
    background: var(--panel-2); border: 1px solid var(--border); margin-bottom: 18px;
  }
  .tier-bar > div { height: 100%; transition: width .25s ease; }
  .tabs { display: flex; gap: 6px; border-bottom: 1px solid var(--border); margin-bottom: 16px; flex-wrap: wrap; }
  .tab {
    padding: 9px 15px; font-size: 13px; font-weight: 600; color: var(--muted);
    border: none; background: transparent; cursor: pointer; border-bottom: 2px solid transparent;
  }
  .tab.active { color: var(--text); border-bottom-color: var(--accent); }
  .toolbar { display: flex; gap: 10px; flex-wrap: wrap; align-items: center; margin-bottom: 14px; }
  .search {
    flex: 1 1 260px; background: var(--panel); border: 1px solid var(--border); color: var(--text);
    padding: 8px 12px; border-radius: 8px; font-size: 13px;
  }
  .pills { display: flex; gap: 6px; flex-wrap: wrap; }
  .pill {
    padding: 5px 10px; border-radius: 999px; font-size: 12px; font-weight: 600;
    background: var(--panel); border: 1px solid var(--border); color: var(--muted); cursor: pointer;
  }
  .pill.active { background: var(--accent); color: #fff; border-color: var(--accent); }
  .layout { display: grid; grid-template-columns: 1fr 510px; gap: 16px; align-items: start; }
  .grid-2 { display: grid; grid-template-columns: 1.35fr 1fr; gap: 16px; margin-bottom: 16px; }
  @media (max-width: 1100px) { .layout, .grid-2 { grid-template-columns: 1fr; } }
  .card {
    background: var(--panel); border: 1px solid var(--border); border-radius: 10px; overflow: hidden;
  }
  .card-head {
    padding: 12px 16px; font-weight: 700; font-size: 13px; border-bottom: 1px solid var(--border);
    display: flex; justify-content: space-between; align-items: center; gap: 8px;
  }
  table { width: 100%; border-collapse: collapse; font-size: 13px; }
  th {
    text-align: left; padding: 9px 12px; font-size: 11px; text-transform: uppercase;
    letter-spacing: 0.05em; color: var(--muted); background: var(--panel-2); border-bottom: 1px solid var(--border);
  }
  td { padding: 9px 12px; border-bottom: 1px solid var(--border); vertical-align: top; }
  tr.req-row { cursor: pointer; }
  tr.req-row:hover { background: var(--panel-2); }
  tr.req-row.selected { background: rgba(96, 165, 250, 0.13); }
  .badge {
    display: inline-flex; align-items: center; gap: 5px; padding: 2px 8px; border-radius: 999px;
    font-size: 11px; font-weight: 700; font-family: var(--mono); white-space: nowrap;
  }
  .b-T4_PROVEN { background: rgba(52,211,153,.16); color: var(--t4); border: 1px solid rgba(52,211,153,.4); }
  .b-T3_WITNESSED { background: rgba(34,211,238,.16); color: var(--t3); border: 1px solid rgba(34,211,238,.4); }
  .b-T2_EXECUTED { background: rgba(96,165,250,.16); color: var(--t2); border: 1px solid rgba(96,165,250,.4); }
  .b-T1_CLAIMED { background: rgba(251,191,36,.16); color: var(--t1); border: 1px solid rgba(251,191,36,.4); }
  .b-T0_UNTRACED { background: rgba(248,113,113,.16); color: var(--t0); border: 1px solid rgba(248,113,113,.4); }
  .b-WAIVED { background: rgba(167,139,250,.16); color: var(--waived); border: 1px solid rgba(167,139,250,.4); }
  .b-stale { background: rgba(251,113,133,.16); color: var(--stale); border: 1px solid rgba(251,113,133,.4); margin-top: 3px; }
  .b-pass { background: rgba(52,211,153,.16); color: var(--t4); }
  .b-fail { background: rgba(248,113,113,.16); color: var(--t0); }
  .mono { font-family: var(--mono); font-size: 12px; }
  .muted { color: var(--muted); }
  .inspector { position: sticky; top: 76px; max-height: calc(100vh - 96px); overflow-y: auto; padding: 18px; }
  .inspector h2 { margin: 4px 0 6px; font-size: 16px; }
  .section-title {
    font-size: 11px; text-transform: uppercase; letter-spacing: 0.06em; color: var(--muted);
    font-weight: 700; margin: 15px 0 8px; padding-bottom: 4px; border-bottom: 1px solid var(--border);
  }
  .code-box {
    background: var(--code-bg); border: 1px solid var(--border); border-radius: 8px;
    overflow-x: auto; font-family: var(--mono); font-size: 12px; margin: 8px 0 12px;
  }
  .code-head {
    display: flex; justify-content: space-between; align-items: center; gap: 8px; flex-wrap: wrap;
    padding: 6px 10px; background: var(--panel-2); border-bottom: 1px solid var(--border); font-size: 11px;
  }
  .doc-note {
    padding: 6px 10px; background: rgba(96, 165, 250, 0.07); border-bottom: 1px solid var(--border);
    font-family: var(--sans); font-size: 12px; color: var(--text);
  }
  .code-line { display: grid; grid-template-columns: 44px 52px 1fr; white-space: pre; padding: 1px 8px; }
  .code-line.hit { background: var(--hit-bg); }
  .code-line.miss { background: var(--miss-bg); }
  .ln { color: var(--muted); text-align: right; padding-right: 10px; user-select: none; }
  .hits { font-weight: 700; text-align: right; padding-right: 10px; user-select: none; }
  .hits.pos { color: var(--t4); }
  .hits.zero { color: var(--t0); }
  .tree-node { padding: 8px 12px; border-left: 2px solid var(--border); margin: 6px 0 6px 14px; }
  .hash-row { font-family: var(--mono); font-size: 11px; color: var(--muted); word-break: break-all; }
  .bar-track { height: 8px; border-radius: 999px; background: var(--panel-2); overflow: hidden; margin-top: 4px; }
  .bar-fill { height: 100%; background: linear-gradient(90deg, var(--t3), var(--t4)); }
  .chip-row { display: flex; flex-wrap: wrap; gap: 6px; margin: 6px 0 10px; }
  .hidden { display: none !important; }
</style>
</head>
<body>
<header>
  <div class="brand">
    <div class="logo">RF</div>
    <div>
      <h1 id="proj-title">ReqForge</h1>
      <div class="tagline">A requirements tracer for the agentic and human era</div>
      <div class="meta" id="proj-meta"></div>
    </div>
  </div>
  <div class="header-actions">
    <button class="btn hidden" id="refresh-btn" onclick="refreshLive()">Refresh Live</button>
    <button class="btn" onclick="toggleTheme()">Toggle Theme</button>
  </div>
</header>

<main>
  <div class="kpi-grid" id="kpi-grid"></div>
  <div class="tier-bar" id="tier-bar"></div>

  <div class="tabs">
    <button class="tab active" data-tab="overview" onclick="switchTab('overview')">Overview &amp; Burn-Down</button>
    <button class="tab" data-tab="matrix" onclick="switchTab('matrix')">Detail Matrix &amp; Hot-Links</button>
    <button class="tab" data-tab="tree" onclick="switchTab('tree')">Traceability Tree</button>
    <button class="tab" data-tab="diagnostics" onclick="switchTab('diagnostics')">Diagnostics &amp; Artifacts</button>
  </div>

  <!-- TAB 1: OVERVIEW & BURN-DOWN -->
  <section id="tab-overview">
    <div class="grid-2">
      <div class="card">
        <div class="card-head">
          <span>Open Requirements Burn-Down &amp; T3/T4 Closure Trend</span>
          <span class="muted mono" id="burndown-meta"></span>
        </div>
        <div style="padding: 14px 16px;" id="burndown-chart"></div>
      </div>
      <div class="card">
        <div class="card-head">
          <span>Closure Breakdown by Language</span>
          <span class="muted mono" id="lang-meta"></span>
        </div>
        <div style="padding: 14px 16px;" id="lang-breakdown"></div>
      </div>
    </div>
    <div class="card">
      <div class="card-head">
        <span>Open Requirements Priority Queue (Hot-Linked to Detail Inspector)</span>
        <span class="muted mono" id="open-queue-meta"></span>
      </div>
      <table>
        <thead><tr><th>ID</th><th>Title</th><th>Language</th><th>Tier</th><th>Why Open</th></tr></thead>
        <tbody id="open-queue-body"></tbody>
      </table>
    </div>
  </section>

  <!-- TAB 2: DETAIL MATRIX & HOT-LINKS -->
  <section id="tab-matrix" class="hidden">
    <div class="toolbar">
      <input class="search" id="search-input" placeholder="Filter by ID, title, symbol, file, doc-comment, or tag..." oninput="renderMatrix()" />
      <div class="pills" id="filter-pills"></div>
    </div>
    <div class="layout">
      <div class="card">
        <table>
          <thead>
            <tr>
              <th>ID &amp; Title</th>
              <th>Tier</th>
              <th>Impl &amp; Coverage</th>
              <th>Verify / Formal</th>
              <th>Status</th>
            </tr>
          </thead>
          <tbody id="matrix-body"></tbody>
        </table>
      </div>
      <div class="card inspector" id="inspector">
        <div class="muted">Select any requirement row to inspect AST spans, coverage gutters, hot-linked code/spec files, and cryptographic digests.</div>
      </div>
    </div>
  </section>

  <!-- TAB 3: TRACEABILITY TREE -->
  <section id="tab-tree" class="hidden">
    <div class="card" style="padding: 16px;" id="tree-view"></div>
  </section>

  <!-- TAB 4: DIAGNOSTICS & ARTIFACTS -->
  <section id="tab-diagnostics" class="hidden">
    <div class="layout" style="grid-template-columns: 1fr 1fr;">
      <div class="card">
        <div class="card-head"><span>Diagnostics</span></div>
        <table>
          <thead><tr><th>Severity</th><th>Code</th><th>Location</th><th>Message</th></tr></thead>
          <tbody id="diag-body"></tbody>
        </table>
      </div>
      <div class="card">
        <div class="card-head"><span>Ingested Evidence Artifacts (SHA-256)</span></div>
        <table>
          <thead><tr><th>Kind</th><th>Path</th><th>SHA-256</th></tr></thead>
          <tbody id="art-body"></tbody>
        </table>
      </div>
    </div>
  </section>
</main>

<script>
let DATA = __DATA_JSON__;
let activeFilter = 'ALL';
let selectedId = null;

function esc(s) {
  return String(s ?? '').replace(/&/g,'&amp;').replace(/</g,'&lt;').replace(/>/g,'&gt;').replace(/"/g,'&quot;');
}

function toggleTheme() {
  const cur = document.documentElement.getAttribute('data-theme');
  document.documentElement.setAttribute('data-theme', cur === 'light' ? 'dark' : 'light');
}

function switchTab(name) {
  document.querySelectorAll('.tab').forEach(b => b.classList.toggle('active', b.dataset.tab === name));
  ['overview','matrix','tree','diagnostics'].forEach(t => document.getElementById('tab-' + t).classList.toggle('hidden', t !== name));
}

function jumpToReq(id) {
  if (!DATA.report.requirements[id]) return;
  selectedId = id;
  try { history.replaceState(null, '', '#req=' + encodeURIComponent(id)); } catch (_) {}
  switchTab('matrix');
  renderMatrix();
}

function copyPermalink(id) {
  const url = window.location.href.split('#')[0] + '#req=' + encodeURIComponent(id);
  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(url);
  }
}

function sourceHotLinks(file, startLine, endLine) {
  const links = [];
  if (DATA.workspace_root) {
    const root = DATA.workspace_root.replace(/\/+$/, '');
    links.push(`<a class="hotlink" href="vscode://file/${esc(root)}/${esc(file)}:${startLine}" title="Open in VS Code">VS Code :${startLine}</a>`);
  }
  if (DATA.repo_url) {
    const base = DATA.repo_url.replace(/\/+$/, '');
    const frag = endLine && endLine !== startLine ? `#L${startLine}-L${endLine}` : `#L${startLine}`;
    links.push(`<a class="hotlink" href="${esc(base)}/${esc(file)}${frag}" target="_blank" rel="noopener">Repo ${frag}</a>`);
  }
  return links.join(' ');
}

function setFilter(f) {
  activeFilter = f;
  renderPills();
  renderMatrix();
}

function renderPills() {
  const filters = ['ALL','OPEN','STALE','T4_PROVEN','T3_WITNESSED','T2_EXECUTED','T1_CLAIMED','T0_UNTRACED','WAIVED'];
  document.getElementById('filter-pills').innerHTML = filters.map(f =>
    `<button class="pill ${activeFilter===f?'active':''}" onclick="setFilter('${f}')">${f.replace('_',' ')}</button>`
  ).join('');
}

function renderAll() {
  const r = DATA.report;
  const s = r.summary;
  const m = DATA.metrics;
  const openCount = m ? m.current.open : (s.total - s.t4_proven - s.t3_witnessed - s.waived);
  const closurePct = m ? m.current.closure_pct.toFixed(1) : (s.total ? (((s.t4_proven+s.t3_witnessed+s.waived)/s.total)*100).toFixed(1) : '100.0');

  document.getElementById('proj-title').textContent = `ReqForge — ${r.project} (${r.project_version})`;
  document.getElementById('proj-meta').innerHTML = `
    <span>v${esc(r.reqforge_version)}</span>
    <span>git:${esc((r.git_sha||'none').slice(0,10))}${r.dirty_worktree?' (dirty)':''}</span>
    <span>${s.elapsed_ms} ms (${s.cache_hits} cache hits / ${s.cache_misses} misses)</span>
  `;
  if (DATA.live) document.getElementById('refresh-btn').classList.remove('hidden');

  const kpis = [
    ['Closure %', `${closurePct}%`, 'var(--t4)', 'ALL'],
    ['Open Reqs', openCount, 'var(--t0)', 'OPEN'],
    ['Total', s.total, 'var(--text)', 'ALL'],
    ['T4 Proven', s.t4_proven, 'var(--t4)', 'T4_PROVEN'],
    ['T3 Witnessed', s.t3_witnessed, 'var(--t3)', 'T3_WITNESSED'],
    ['T2 Executed', s.t2_executed, 'var(--t2)', 'T2_EXECUTED'],
    ['T1 Claimed', s.t1_claimed, 'var(--t1)', 'T1_CLAIMED'],
    ['T0 Untraced', s.t0_untraced, 'var(--t0)', 'T0_UNTRACED'],
    ['Waived', s.waived, 'var(--waived)', 'WAIVED'],
    ['Stale / Flags', s.stale, 'var(--stale)', 'STALE'],
  ];
  document.getElementById('kpi-grid').innerHTML = kpis.map(([l, v, c, f]) => `
    <div class="kpi" onclick="setFilter('${f}');switchTab('matrix')">
      <div class="label">${l}</div>
      <div class="val" style="color:${c}">${v}</div>
    </div>
  `).join('');

  const tot = Math.max(1, s.total);
  const segs = [
    [s.t4_proven, 'var(--t4)', 'T4 Proven'],
    [s.t3_witnessed, 'var(--t3)', 'T3 Witnessed'],
    [s.t2_executed, 'var(--t2)', 'T2 Executed'],
    [s.t1_claimed, 'var(--t1)', 'T1 Claimed'],
    [s.waived, 'var(--waived)', 'Waived'],
    [s.t0_untraced, 'var(--t0)', 'T0 Untraced'],
  ];
  document.getElementById('tier-bar').innerHTML = segs.map(([n, c, t]) =>
    `<div style="width:${(n/tot)*100}%;background:${c}" title="${t}: ${n}"></div>`
  ).join('');

  renderPills();
  const hashMatch = (window.location.hash || '').match(/^#req=(.+)$/);
  if (hashMatch) {
    const decoded = decodeURIComponent(hashMatch[1]);
    if (r.requirements[decoded]) {
      selectedId = decoded;
      switchTab('matrix');
    }
  }
  const ids = Object.keys(r.requirements);
  if (!selectedId && ids.length) selectedId = ids[0];

  renderOverview();
  renderMatrix();
  renderTree();
  renderDiagnostics();
}

function renderOverview() {
  const m = DATA.metrics;
  const pts = (m && m.burndown && m.burndown.length) ? m.burndown : [{
    label: 'current',
    total: DATA.report.summary.total,
    open: DATA.report.summary.total - DATA.report.summary.t4_proven - DATA.report.summary.t3_witnessed - DATA.report.summary.waived,
    closed_t3_plus: DATA.report.summary.t4_proven + DATA.report.summary.t3_witnessed,
  }];
  document.getElementById('burndown-meta').textContent = `${pts.length} snapshot(s)`;

  const W = 640, H = 220, padL = 40, padR = 20, padT = 18, padB = 38;
  const maxY = Math.max(1, ...pts.map(p => Math.max(p.total || 0, p.open || 0)));
  const xAt = i => pts.length === 1 ? (padL + (W - padL - padR) / 2) : padL + (i / (pts.length - 1)) * (W - padL - padR);
  const yAt = val => padT + (1 - val / maxY) * (H - padT - padB);

  const openPath = pts.map((p, i) => `${i===0?'M':'L'}${xAt(i).toFixed(1)},${yAt(p.open).toFixed(1)}`).join(' ');
  const closedPath = pts.map((p, i) => `${i===0?'M':'L'}${xAt(i).toFixed(1)},${yAt(p.closed_t3_plus).toFixed(1)}`).join(' ');
  const totalPath = pts.map((p, i) => `${i===0?'M':'L'}${xAt(i).toFixed(1)},${yAt(p.total).toFixed(1)}`).join(' ');

  const gridLines = [0, 0.25, 0.5, 0.75, 1].map(frac => {
    const val = Math.round(maxY * frac);
    const y = yAt(val);
    return `<line x1="${padL}" y1="${y}" x2="${W-padR}" y2="${y}" stroke="var(--border)" stroke-dasharray="3,3" />
            <text x="${padL-6}" y="${y+4}" text-anchor="end" font-size="10" fill="var(--muted)">${val}</text>`;
  }).join('');

  const dots = pts.map((p, i) => {
    const x = xAt(i);
    const lbl = esc(p.label || (p.timestamp_utc||'').slice(5,10) || `#${i+1}`);
    return `
      <circle cx="${x}" cy="${yAt(p.open)}" r="4.5" fill="var(--t0)"><title>${lbl}: ${p.open} open / ${p.total} total</title></circle>
      <circle cx="${x}" cy="${yAt(p.closed_t3_plus)}" r="4" fill="var(--t4)"><title>${lbl}: ${p.closed_t3_plus} T3+/T4 closed</title></circle>
      <text x="${x}" y="${H-12}" text-anchor="middle" font-size="10" fill="var(--muted)">${lbl}</text>
    `;
  }).join('');

  document.getElementById('burndown-chart').innerHTML = `
    <svg viewBox="0 0 ${W} ${H}" style="width:100%;height:auto;display:block">
      ${gridLines}
      <path d="${totalPath}" fill="none" stroke="var(--muted)" stroke-width="1.5" stroke-dasharray="5,4" />
      <path d="${closedPath}" fill="none" stroke="var(--t4)" stroke-width="2.5" />
      <path d="${openPath}" fill="none" stroke="var(--t0)" stroke-width="3" />
      ${dots}
    </svg>
    <div style="display:flex;gap:16px;font-size:11px;margin-top:6px;flex-wrap:wrap" class="mono">
      <span style="color:var(--t0)">● Open Requirements (Burn-Down)</span>
      <span style="color:var(--t4)">● Closed T3+ / T4 Proven</span>
      <span style="color:var(--muted)">--- Total Scope</span>
    </div>
  `;

  const langs = (m && m.by_language) || [];
  document.getElementById('lang-meta').textContent = `${langs.length} language(s)`;
  document.getElementById('lang-breakdown').innerHTML = langs.map(g => `
    <div style="margin-bottom:10px">
      <div style="display:flex;justify-content:space-between;font-size:12px">
        <span class="mono" style="font-weight:700">${esc(g.name)}</span>
        <span class="mono muted">${g.total - g.open}/${g.total} closed (${g.closure_pct.toFixed(1)}%) · ${g.open} open</span>
      </div>
      <div class="bar-track"><div class="bar-fill" style="width:${g.closure_pct}%"></div></div>
    </div>
  `).join('') || '<div class="muted">No language breakdown available.</div>';

  const openReqs = (m && m.open_requirements) || [];
  document.getElementById('open-queue-meta').textContent = `${openReqs.length} open`;
  document.getElementById('open-queue-body').innerHTML = openReqs.map(item => `
    <tr class="req-row" onclick="jumpToReq('${esc(item.id)}')">
      <td class="mono"><a href="#req=${encodeURIComponent(item.id)}" onclick="event.preventDefault();jumpToReq('${esc(item.id)}')"><strong>${esc(item.id)}</strong></a></td>
      <td>${esc(item.title)}</td>
      <td class="mono muted">${esc(item.language)}</td>
      <td><span class="badge b-${esc(item.tier)}">${esc(item.tier)}</span></td>
      <td style="font-size:12px" class="muted">${esc((item.reasons||[]).join('; ') || (item.staleness||[]).join(', ') || 'Below target closure tier')}</td>
    </tr>
  `).join('') || '<tr><td colspan="5" class="muted" style="text-align:center;padding:18px">Zero open requirements — 100% closed!</td></tr>';
}

function matchesFilter(v, q) {
  if (activeFilter === 'STALE' && (!v.staleness || v.staleness.length === 0)) return false;
  if (activeFilter === 'OPEN') {
    const closed = (!v.staleness || v.staleness.length === 0) && ['T3_WITNESSED','T4_PROVEN','WAIVED'].includes(v.tier);
    if (closed) return false;
  }
  if (!['ALL','STALE','OPEN'].includes(activeFilter) && v.tier !== activeFilter) return false;
  if (!q) return true;
  const hay = [
    v.id, v.title, v.statement, ...(v.tags||[]),
    ...(v.impl_anchors||[]).map(i => i.file + ' ' + i.symbol + ' ' + (i.doc_summary||'')),
    ...(v.verify_anchors||[]).map(t => t.file + ' ' + t.symbol),
  ].join(' ').toLowerCase();
  return hay.includes(q);
}

function renderMatrix() {
  const q = document.getElementById('search-input').value.trim().toLowerCase();
  const reqs = Object.values(DATA.report.requirements).filter(v => matchesFilter(v, q));
  document.getElementById('matrix-body').innerHTML = reqs.map(v => {
    const impls = (v.impl_anchors||[]).map(i => {
      const cov = i.coverage ? ` <span class="muted">(${i.coverage.lines_hit}/${i.coverage.lines_executable}L)</span>` : '';
      return `<div class="mono">${esc(i.symbol)}${cov}</div>`;
    }).join('') || '<span class="muted">—</span>';

    const vers = [
      ...(v.verify_anchors||[]).map(t => `<div class="mono">${esc(t.symbol)} <span class="muted">(${(t.matched_tests||[]).length} run)</span></div>`),
      ...(v.formal_anchors||[]).map(f => `<div class="mono">formal:${esc(f.symbol)} <span class="muted">(${(f.matched_proofs||[]).length})</span></div>`),
    ].join('') || '<span class="muted">—</span>';

    const flags = (v.staleness||[]).map(st => `<span class="badge b-stale">${esc(st)}</span>`).join(' ');
    return `<tr class="req-row ${selectedId===v.id?'selected':''}" onclick="jumpToReq('${esc(v.id)}')">
      <td><div class="mono" style="font-weight:700"><a href="#req=${encodeURIComponent(v.id)}" onclick="event.preventDefault();jumpToReq('${esc(v.id)}')">${esc(v.id)}</a> <span class="muted">@${esc(v.version)}</span></div><div>${esc(v.title)}</div></td>
      <td><span class="badge b-${esc(v.tier)}">${esc(v.tier)}</span></td>
      <td>${impls}</td>
      <td>${vers}</td>
      <td>${flags || '<span class="muted">OK</span>'}</td>
    </tr>`;
  }).join('') || `<tr><td colspan="5" class="muted" style="text-align:center;padding:24px">No requirements match filter.</td></tr>`;

  if (selectedId && DATA.report.requirements[selectedId]) renderInspector(DATA.report.requirements[selectedId]);
}

function renderCodeBlock(file, span, symbol, sha, badgeHtml, docSummary) {
  const key = `${file}:${span[0]}:${span[1]}`;
  const lines = (DATA.snippets && DATA.snippets[key]) || [];
  const body = lines.length ? lines.map(l => {
    const cls = l.hits === null || l.hits === undefined ? '' : (l.hits > 0 ? 'hit' : 'miss');
    const hitCell = l.hits === null || l.hits === undefined
      ? `<span class="hits muted">·</span>`
      : (l.hits > 0 ? `<span class="hits pos">×${l.hits}</span>` : `<span class="hits zero">0</span>`);
    return `<div class="code-line ${cls}"><span class="ln">${l.line}</span>${hitCell}<span>${esc(l.text)}</span></div>`;
  }).join('') : `<div style="padding:10px" class="muted">Source excerpt unavailable.</div>`;
  const hot = sourceHotLinks(file, span[0], span[1]);
  return `<div class="code-box">
    <div class="code-head">
      <span class="mono"><strong>${esc(symbol)}</strong> — ${esc(file)}:${span[0]}..${span[1]}</span>
      <span style="display:flex;gap:6px;align-items:center;flex-wrap:wrap">${badgeHtml || ''}${hot}</span>
    </div>
    ${docSummary ? `<div class="doc-note"><strong>Doc:</strong> ${esc(docSummary)}</div>` : ''}
    ${body}
    <div style="padding:4px 10px;border-top:1px solid var(--border)" class="hash-row">symbol_sha256: ${esc(sha)}</div>
  </div>`;
}

function renderInspector(v) {
  const flags = (v.staleness||[]).map(st => `<span class="badge b-stale">${esc(st)}</span>`).join(' ');
  const relChips = [];
  if (v.parent) {
    relChips.push(`<a class="hotlink" href="#req=${encodeURIComponent(v.parent)}" onclick="event.preventDefault();jumpToReq('${esc(v.parent)}')">↑ Parent: ${esc(v.parent)}</a>`);
  }
  (v.children||[]).forEach(cid => {
    relChips.push(`<a class="hotlink" href="#req=${encodeURIComponent(cid)}" onclick="event.preventDefault();jumpToReq('${esc(cid)}')">↓ Child: ${esc(cid)}</a>`);
  });

  const specHot = sourceHotLinks(v.location.file, v.location.line, v.location.line);

  const implHtml = (v.impl_anchors||[]).map(i => {
    const covBadge = i.coverage
      ? `<span class="badge ${i.coverage.lines_hit>0?'b-pass':'b-fail'}">${i.coverage.lines_hit}/${i.coverage.lines_executable} lines (${i.coverage.scope})</span>`
      : `<span class="badge b-fail">no coverage</span>`;
    return renderCodeBlock(i.file, i.span, i.symbol, i.symbol_sha256, covBadge, i.doc_summary);
  }).join('') || '<div class="muted">No @req[impl] anchors.</div>';

  const verHtml = (v.verify_anchors||[]).map(t => {
    const assertBadge = t.has_assertions
      ? `<span class="badge b-pass">assertions OK</span>`
      : `<span class="badge b-fail">EMPTY VERIFY</span>`;
    const runs = (t.matched_tests||[]).map(m =>
      `<div class="mono" style="margin:4px 0"><span class="badge ${m.outcome==='passed'?'b-pass':'b-fail'}">${esc(m.outcome)}</span> ${esc(m.name)} <span class="muted">(${esc(m.artifact)})</span></div>`
    ).join('') || '<div class="muted" style="margin-top:4px">No executed test matched.</div>';
    return renderCodeBlock(t.file, t.span, t.symbol, t.symbol_sha256, assertBadge, null) + runs;
  }).join('') || '<div class="muted">No @req[verify] anchors.</div>';

  const formalHtml = (v.formal_anchors||[]).map(f => {
    const proofs = (f.matched_proofs||[]).map(p =>
      `<div class="mono" style="margin:4px 0"><span class="badge ${p.outcome==='passed'?'b-pass':'b-fail'}">${esc(p.tool)} ${esc(p.outcome)}</span> ${esc(p.property||p.task)} <span class="muted">(${esc(p.artifact)})</span></div>`
    ).join('') || '<div class="muted">No formal proof matched.</div>';
    return renderCodeBlock(f.file, f.span, f.symbol, f.symbol_sha256, `<span class="badge b-T4_PROVEN">formal</span>`, null) + proofs;
  }).join('');

  const waiverHtml = v.waiver ? `
    <div class="section-title">Hash-Pinned Manual Review / Waiver</div>
    <div style="font-size:13px"><strong>Reviewer:</strong> ${esc(v.waiver.reviewer)} (${esc(v.waiver.kind)})</div>
    <div style="font-size:13px;margin:4px 0">${esc(v.waiver.rationale)}</div>
    <div class="hash-row">pinned req_sha256: ${esc(v.waiver.req_sha256)}</div>
  ` : '';

  document.getElementById('inspector').innerHTML = `
    <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
      <span class="mono" style="font-weight:800;font-size:14px">${esc(v.id)} @${esc(v.version)}</span>
      <span style="display:flex;gap:6px;align-items:center">
        <button class="btn" onclick="copyPermalink('${esc(v.id)}')">Copy #link</button>
        <span class="badge b-${esc(v.tier)}">${esc(v.tier)}</span>
      </span>
    </div>
    <h2>${esc(v.title)}</h2>
    <div class="muted mono" style="display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin-bottom:8px">
      <span>${esc(v.location.file)}:${v.location.line}</span>
      <span>· required: ${esc(v.required_tier)}</span>
      ${specHot}
    </div>
    ${relChips.length ? `<div class="chip-row">${relChips.join('')}</div>` : ''}
    ${flags ? `<div style="margin-bottom:10px">${flags}</div>` : ''}
    <div style="font-size:13px;margin-bottom:8px">${esc(v.statement)}</div>
    ${v.acceptance ? `<div style="font-size:12px;color:var(--muted);margin-bottom:8px"><strong>Verification:</strong> ${esc(v.acceptance)}</div>` : ''}
    ${(v.reasons||[]).length ? `<div class="section-title">Evaluation Notes</div><ul style="margin:0;padding-left:18px;font-size:12px">${v.reasons.map(x=>`<li>${esc(x)}</li>`).join('')}</ul>` : ''}
    <div class="section-title">Implementation Anchors &amp; Line Coverage</div>
    ${implHtml}
    <div class="section-title">Verification Tests</div>
    ${verHtml}
    ${formalHtml ? `<div class="section-title">Formal Proofs</div>${formalHtml}` : ''}
    ${waiverHtml}
    <div class="section-title">Cryptographic Digests</div>
    <div class="hash-row">statement_sha256: ${esc(v.statement_sha256)}</div>
    <div class="hash-row">acceptance_sha256: ${esc(v.acceptance_sha256)}</div>
  `;
}

function renderTree() {
  const all = DATA.report.requirements;
  const roots = Object.values(all).filter(v => !v.parent || !all[v.parent]);
  function nodeHtml(v) {
    const kids = (v.children || []).map(cid => all[cid]).filter(Boolean);
    const flags = (v.staleness||[]).map(st => `<span class="badge b-stale">${esc(st)}</span>`).join(' ');
    return `<div class="tree-node">
      <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;cursor:pointer" onclick="jumpToReq('${esc(v.id)}')">
        <a class="mono" style="font-weight:700" href="#req=${encodeURIComponent(v.id)}" onclick="event.preventDefault();jumpToReq('${esc(v.id)}')">${esc(v.id)}</a>
        <span class="badge b-${esc(v.tier)}">${esc(v.tier)}</span>
        <span>${esc(v.title)}</span>
        ${v.optional ? '<span class="badge" style="border:1px solid var(--border)">optional</span>' : ''}
        ${flags}
      </div>
      ${kids.map(nodeHtml).join('')}
    </div>`;
  }
  document.getElementById('tree-view').innerHTML = roots.map(nodeHtml).join('') || '<div class="muted">No requirements.</div>';
}

function renderDiagnostics() {
  const diags = DATA.report.diagnostics || [];
  document.getElementById('diag-body').innerHTML = diags.map(d => `
    <tr>
      <td><span class="badge ${d.severity==='error'?'b-fail':'b-T1_CLAIMED'}">${esc(d.severity)}</span></td>
      <td class="mono">${esc(d.code)}</td>
      <td class="mono">${d.location ? esc(d.location.file + ':' + d.location.line) : '—'}</td>
      <td>${esc(d.message)}</td>
    </tr>
  `).join('') || '<tr><td colspan="4" class="muted" style="text-align:center;padding:18px">No diagnostics — clean run.</td></tr>';

  const arts = DATA.report.artifacts || [];
  document.getElementById('art-body').innerHTML = arts.map(a => `
    <tr>
      <td class="mono">${esc(a.kind)}</td>
      <td class="mono">${esc(a.path)}</td>
      <td class="hash-row">${esc(a.sha256)}</td>
    </tr>
  `).join('') || '<tr><td colspan="3" class="muted" style="text-align:center;padding:18px">No external evidence artifacts configured.</td></tr>';
}

async function refreshLive() {
  const res = await fetch('/api/dashboard.json');
  if (res.ok) {
    DATA = await res.json();
    renderAll();
  }
}

let lastFingerprint = null;
function startLiveWatch() {
  if (!DATA.watch) return;
  const btn = document.getElementById('refresh-btn');
  if (btn) { btn.classList.remove('hidden'); btn.textContent = '● Live Watch (Refresh)'; }
  setInterval(async () => {
    try {
      const r = await fetch('/api/fingerprint');
      if (!r.ok) return;
      const j = await r.json();
      if (lastFingerprint && j.fingerprint && j.fingerprint !== lastFingerprint) {
        await refreshLive();
      }
      lastFingerprint = j.fingerprint;
    } catch (_) {}
  }, 1500);
}

window.addEventListener('hashchange', () => {
  const m = (window.location.hash || '').match(/^#req=(.+)$/);
  if (m) jumpToReq(decodeURIComponent(m[1]));
});

renderAll();
startLiveWatch();
</script>
</body>
</html>
"##;
