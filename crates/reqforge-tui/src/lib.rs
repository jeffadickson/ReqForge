use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Gauge, List, ListItem, ListState, Paragraph, Sparkline, Wrap,
};
use ratatui::{Frame, Terminal};
use reqforge_config::ResolvedConfig;
use reqforge_core::{ClosureReport, ClosureTier, MetricsReport, RequirementVerdict};
use std::io;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterMode {
    All,
    Open,
    Stale,
    ClosedT3Plus,
}

impl FilterMode {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Open,
            Self::Open => Self::Stale,
            Self::Stale => Self::ClosedT3Plus,
            Self::ClosedT3Plus => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Open => "OPEN",
            Self::Stale => "STALE",
            Self::ClosedT3Plus => "T3+/PROVEN",
        }
    }
}

pub struct TuiApp {
    pub report: ClosureReport,
    pub metrics: MetricsReport,
    pub filter: FilterMode,
    pub selected: usize,
    pub should_quit: bool,
    pub watch_mode: bool,
    pub reload_count: usize,
}

impl TuiApp {
    pub fn new(report: ClosureReport, metrics: MetricsReport) -> Self {
        Self {
            report,
            metrics,
            filter: FilterMode::All,
            selected: 0,
            should_quit: false,
            watch_mode: false,
            reload_count: 0,
        }
    }

    // @req[impl RF-TUI-001@v1]
    pub fn filtered_requirements(&self) -> Vec<&RequirementVerdict> {
        self.report
            .requirements
            .values()
            .filter(|v| match self.filter {
                FilterMode::All => true,
                FilterMode::Open => {
                    !v.staleness.is_empty()
                        || !matches!(
                            v.tier,
                            ClosureTier::T3Witnessed | ClosureTier::T4Proven | ClosureTier::Waived
                        )
                }
                FilterMode::Stale => !v.staleness.is_empty(),
                FilterMode::ClosedT3Plus => {
                    v.staleness.is_empty()
                        && matches!(v.tier, ClosureTier::T3Witnessed | ClosureTier::T4Proven)
                }
            })
            .collect()
    }

    pub fn move_down(&mut self) {
        let len = self.filtered_requirements().len();
        if len > 0 {
            self.selected = (self.selected + 1).min(len - 1);
        }
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn cycle_filter(&mut self) {
        self.filter = self.filter.next();
        self.selected = 0;
    }

    pub fn reload_from(&mut self, resolved: &ResolvedConfig) {
        if let Ok(rep) = reqforge_engine::evaluate(resolved, None)
            && let Ok(met) = reqforge_engine::metrics::compute_metrics(resolved, &rep)
        {
            self.report = rep;
            self.metrics = met;
            self.reload_count += 1;
            let len = self.filtered_requirements().len();
            if len == 0 {
                self.selected = 0;
            } else if self.selected >= len {
                self.selected = len - 1;
            }
        }
    }
}

/// Launch the interactive terminal cockpit (`reqforge tui`) over SSH or local terminal.
pub fn run_tui(resolved: &ResolvedConfig) -> io::Result<()> {
    run_tui_with_options(resolved, false)
}

/// Launch the interactive terminal cockpit with optional `--watch` live auto-reload.
pub fn run_tui_with_options(resolved: &ResolvedConfig, watch: bool) -> io::Result<()> {
    let report = reqforge_engine::evaluate(resolved, None)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let metrics = reqforge_engine::metrics::compute_metrics(resolved, &report)
        .map_err(|e| io::Error::other(e.to_string()))?;
    let mut app = TuiApp::new(report, metrics);
    app.watch_mode = watch;

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let res = run_event_loop(&mut terminal, resolved, &mut app);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    res
}

fn run_event_loop<B: Backend>(
    terminal: &mut Terminal<B>,
    resolved: &ResolvedConfig,
    app: &mut TuiApp,
) -> io::Result<()>
where
    io::Error: From<B::Error>,
{
    let mut last_fp = if app.watch_mode {
        reqforge_engine::workspace_fingerprint(resolved)
    } else {
        String::new()
    };
    let mut last_poll = std::time::Instant::now();

    loop {
        terminal.draw(|frame| draw_dashboard(frame, app))?;
        if app.should_quit {
            break;
        }
        if app.watch_mode && last_poll.elapsed() >= Duration::from_secs(1) {
            last_poll = std::time::Instant::now();
            let fp = reqforge_engine::workspace_fingerprint(resolved);
            if fp != last_fp {
                last_fp = fp;
                app.reload_from(resolved);
            }
        }
        if event::poll(Duration::from_millis(200))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            match key.code {
                KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,
                KeyCode::Char('j') | KeyCode::Down => app.move_down(),
                KeyCode::Char('k') | KeyCode::Up => app.move_up(),
                KeyCode::Char('f') => app.cycle_filter(),
                KeyCode::Char('r') => app.reload_from(resolved),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Render one complete frame of the ReqForge TUI cockpit (also used directly in headless tests).
// @req[impl RF-TUI-001@v1]
pub fn draw_dashboard(f: &mut Frame<'_>, app: &TuiApp) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(5),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(f.area());

    // 1. Header
    let s = &app.report.summary;
    let watch_tag = if app.watch_mode {
        format!("  |  [WATCH #{}]", app.reload_count)
    } else {
        String::new()
    };
    let header = Paragraph::new(Line::from(vec![
        Span::styled(
            " ReqForge ",
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(format!(
            " {} v{} — A requirements tracer for the agentic & human era  |  {} ms ({} hits)  |  Filter: [{}]{}",
            app.report.project,
            app.report.project_version,
            s.elapsed_ms,
            s.cache_hits,
            app.filter.label(),
            watch_tag
        )),
    ]))
    .block(Block::default().borders(Borders::ALL));
    f.render_widget(header, chunks[0]);

    // 2. Top KPI Gauge + Open-Requirements Burn-Down Sparkline
    let top_row = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(55), Constraint::Percentage(45)])
        .split(chunks[1]);

    let ratio = (app.metrics.current.closure_pct / 100.0).clamp(0.0, 1.0);
    let gauge = Gauge::default()
        .block(
            Block::default()
                .title(format!(
                    " Closure: {:.1}% | Open: {} | T4:{} T3:{} T2:{} T1:{} T0:{} W:{} Stale:{} ",
                    app.metrics.current.closure_pct,
                    app.metrics.current.open,
                    s.t4_proven,
                    s.t3_witnessed,
                    s.t2_executed,
                    s.t1_claimed,
                    s.t0_untraced,
                    s.waived,
                    s.stale
                ))
                .borders(Borders::ALL),
        )
        .gauge_style(Style::default().fg(Color::Green).bg(Color::DarkGray))
        .ratio(ratio);
    f.render_widget(gauge, top_row[0]);

    let spark_data: Vec<u64> = app
        .metrics
        .burndown
        .iter()
        .map(|pt| pt.open as u64)
        .collect();
    let spark = Sparkline::default()
        .block(
            Block::default()
                .title(format!(
                    " Open Reqs Burn-Down ({} pts; now {} open) ",
                    spark_data.len(),
                    app.metrics.current.open
                ))
                .borders(Borders::ALL),
        )
        .data(&spark_data)
        .style(Style::default().fg(Color::Yellow));
    f.render_widget(spark, top_row[1]);

    // 3. Main Split: Requirements List (left) + Evidence Inspector (right)
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(45), Constraint::Percentage(55)])
        .split(chunks[2]);

    let filtered = app.filtered_requirements();
    let items: Vec<ListItem<'_>> = filtered
        .iter()
        .map(|v| {
            let color = tier_color(v.tier);
            let stale_mark = if v.staleness.is_empty() { "" } else { " !" };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{:<14} ", v.id),
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    format!("{:<12}", v.tier.short_label()),
                    Style::default().fg(color),
                ),
                Span::styled(stale_mark, Style::default().fg(Color::Red)),
                Span::raw(format!(" {}", v.title)),
            ]))
        })
        .collect();

    let mut list_state = ListState::default();
    if !filtered.is_empty() {
        list_state.select(Some(app.selected.min(filtered.len() - 1)));
    }
    let list = List::new(items)
        .block(
            Block::default()
                .title(format!(" Requirements ({}) ", filtered.len()))
                .borders(Borders::ALL),
        )
        .highlight_style(
            Style::default()
                .bg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");
    f.render_stateful_widget(list, body[0], &mut list_state);

    let detail_lines = if let Some(v) = filtered.get(app.selected.min(filtered.len().saturating_sub(1))) {
        build_inspector_lines(v)
    } else {
        vec![Line::from("No requirements match the current filter.")]
    };

    let inspector = Paragraph::new(detail_lines)
        .block(
            Block::default()
                .title(" Evidence Inspector ")
                .borders(Borders::ALL),
        )
        .wrap(Wrap { trim: false });
    f.render_widget(inspector, body[1]);

    // 4. Footer keybindings
    let footer = Paragraph::new(
        " [j/k or ↑/↓] Navigate   [f] Cycle Filter (ALL/OPEN/STALE/T3+)   [r] Refresh Live   [q/Esc] Quit",
    )
    .style(Style::default().fg(Color::DarkGray));
    f.render_widget(footer, chunks[3]);
}

fn tier_color(tier: ClosureTier) -> Color {
    match tier {
        ClosureTier::T4Proven => Color::Green,
        ClosureTier::T3Witnessed => Color::Cyan,
        ClosureTier::T2Executed => Color::Blue,
        ClosureTier::T1Claimed => Color::Yellow,
        ClosureTier::T0Untraced => Color::Red,
        ClosureTier::Waived => Color::Magenta,
    }
}

fn build_inspector_lines(v: &RequirementVerdict) -> Vec<Line<'static>> {
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{} @{} ", v.id, v.version),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!("[{}]", v.tier.short_label()),
                Style::default()
                    .fg(tier_color(v.tier))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("  (req: {})", v.required_tier.short_label())),
        ]),
        Line::from(v.title.clone()),
        Line::from(Span::styled(
            format!("Spec: {}:{}", v.location.file, v.location.line),
            Style::default().fg(Color::DarkGray),
        )),
        Line::from(""),
        Line::from(v.statement.clone()),
    ];

    if !v.staleness.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Flags: {:?}", v.staleness),
            Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
        )));
    }
    if !v.reasons.is_empty() {
        for r in &v.reasons {
            lines.push(Line::from(Span::styled(
                format!("  • {r}"),
                Style::default().fg(Color::Yellow),
            )));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("Impl Anchors ({}):", v.impl_anchors.len()),
        Style::default().add_modifier(Modifier::BOLD),
    )));
    for imp in &v.impl_anchors {
        let cov = imp
            .coverage
            .as_ref()
            .map(|c| format!(" [{}/{} lines]", c.lines_hit, c.lines_executable))
            .unwrap_or_else(|| " [no coverage]".to_string());
        lines.push(Line::from(format!(
            "  {} ({}:{}..={}){}",
            imp.symbol, imp.file, imp.span[0], imp.span[1], cov
        )));
        if let Some(doc) = &imp.doc_summary {
            lines.push(Line::from(Span::styled(
                format!("    /// {doc}"),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("Verify Anchors ({}):", v.verify_anchors.len()),
        Style::default().add_modifier(Modifier::BOLD),
    )));
    for ver in &v.verify_anchors {
        lines.push(Line::from(format!(
            "  {} ({} matched, assertions={})",
            ver.symbol,
            ver.matched_tests.len(),
            ver.has_assertions
        )));
    }

    if !v.formal_anchors.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            format!("Formal Proofs ({}):", v.formal_anchors.len()),
            Style::default().add_modifier(Modifier::BOLD),
        )));
        for fm in &v.formal_anchors {
            lines.push(Line::from(format!(
                "  {} ({} proof results)",
                fm.symbol,
                fm.matched_proofs.len()
            )));
        }
    }

    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    use reqforge_core::*;
    use std::collections::BTreeMap;

    // @req[verify RF-TUI-001@v1]
    #[test]
    fn renders_tui_dashboard_cleanly_on_headless_test_backend() {
        let mut reqs = BTreeMap::new();
        reqs.insert(
            "TUI-001".to_string(),
            RequirementVerdict {
                id: "TUI-001".to_string(),
                version: "v1".to_string(),
                title: "Terminal Cockpit".to_string(),
                statement: "ReqForge shall render a headless-safe TUI.".to_string(),
                acceptance: String::new(),
                statement_sha256: "a".to_string(),
                acceptance_sha256: "b".to_string(),
                parent: None,
                children: vec![],
                optional: false,
                derived: false,
                manual_verification: false,
                tags: vec!["ui".to_string()],
                location: SourceLocation::new("requirements/reqforge.md", 1, 1),
                required_tier: ClosureTier::T3Witnessed,
                tier: ClosureTier::T3Witnessed,
                staleness: vec![],
                reasons: vec![],
                impl_anchors: vec![],
                verify_anchors: vec![],
                formal_anchors: vec![],
                waiver: None,
            },
        );
        let report = ClosureReport {
            schema_version: 1,
            reqforge_version: "0.1.0".to_string(),
            project: "ReqForge".to_string(),
            project_version: "0.1.0".to_string(),
            git_sha: Some("deadbeef".to_string()),
            dirty_worktree: false,
            spec_lock_sha256: None,
            artifacts: vec![],
            summary: ClosureSummary {
                total: 1,
                t0_untraced: 0,
                t1_claimed: 0,
                t2_executed: 0,
                t3_witnessed: 1,
                t4_proven: 0,
                waived: 0,
                stale: 0,
                failing_policy: 0,
                elapsed_ms: 4,
                cache_hits: 1,
                cache_misses: 0,
            },
            requirements: reqs,
            diagnostics: vec![],
        };
        let snap = reqforge_engine::metrics::snapshot_from_report(&report, Some("now".to_string()));
        let metrics = MetricsReport {
            schema_version: 1,
            project: "ReqForge".to_string(),
            project_version: "0.1.0".to_string(),
            current: snap.clone(),
            open_requirements: vec![],
            by_language: vec![],
            by_tag: vec![],
            burndown: vec![snap],
        };

        let mut app = TuiApp::new(report, metrics);
        let backend = TestBackend::new(110, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw_dashboard(f, &app)).unwrap();

        let buf = terminal.backend().buffer();
        let rendered: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert!(rendered.contains("ReqForge"));
        assert!(rendered.contains("TUI-001"));
        assert!(rendered.contains("Open Reqs Burn-Down"));

        app.cycle_filter();
        assert_eq!(app.filter, FilterMode::Open);
    }
}
