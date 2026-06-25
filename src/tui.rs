use std::collections::{HashMap, VecDeque};
use std::io::Stdout;
use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};

use anyhow::Result;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span, Text},
    widgets::{Block, Borders, Cell, List, ListItem, Paragraph, Row, Sparkline, Table},
    Terminal,
};
use rusqlite::Connection;
use tokio::sync::broadcast;

use crate::{agent, db, proxy::ProxyEvent};

pub struct TuiState {
    pub session_cost: f64,
    pub session_input_tokens: i64,
    pub session_output_tokens: i64,
    pub request_count: u64,
    pub recent_requests: VecDeque<RequestEntry>,
    pub per_agent: HashMap<String, AgentTotals>,
    pub current_tab: usize,
    pub daily_totals: Vec<db::DailyTotal>,
    pub last_db_refresh: Instant,
}

impl TuiState {
    pub fn next_tab(&mut self) {
        self.current_tab = (self.current_tab + 1) % 3;
    }
}

pub struct AgentTotals {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub request_count: u64,
}

pub struct RequestEntry {
    pub agent: String,
    pub model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cost_usd: f64,
    pub timestamp: i64,
}

impl Default for TuiState {
    fn default() -> Self {
        Self {
            session_cost: 0.0,
            session_input_tokens: 0,
            session_output_tokens: 0,
            request_count: 0,
            recent_requests: VecDeque::new(),
            per_agent: HashMap::new(),
            current_tab: 0,
            daily_totals: Vec::new(),
            last_db_refresh: Instant::now(),
        }
    }
}

pub fn refresh_historical(state: &mut TuiState, conn: &Connection) -> anyhow::Result<()> {
    state.daily_totals = db::get_daily_totals(conn, 7)?;
    state.last_db_refresh = Instant::now();
    Ok(())
}

pub fn apply_event(state: &mut TuiState, event: ProxyEvent) {
    match event {
        ProxyEvent::NewRequest {
            agent,
            model,
            input_tokens,
            output_tokens,
            cost_usd,
            timestamp,
        } => {
            state.request_count += 1;
            state.session_cost += cost_usd;
            state.session_input_tokens += input_tokens;
            state.session_output_tokens += output_tokens;

            let totals = state
                .per_agent
                .entry(agent.clone())
                .or_insert_with(|| AgentTotals {
                    input_tokens: 0,
                    output_tokens: 0,
                    cost_usd: 0.0,
                    request_count: 0,
                });
            totals.input_tokens += input_tokens;
            totals.output_tokens += output_tokens;
            totals.cost_usd += cost_usd;
            totals.request_count += 1;

            state.recent_requests.push_front(RequestEntry {
                agent,
                model,
                input_tokens,
                output_tokens,
                cost_usd,
                timestamp,
            });
            while state.recent_requests.len() > 50 {
                state.recent_requests.pop_back();
            }
        }
        ProxyEvent::SessionUpdated {
            total_cost_usd,
            total_input_tokens,
            total_output_tokens,
        } => {
            state.session_cost += total_cost_usd;
            state.session_input_tokens += total_input_tokens;
            state.session_output_tokens += total_output_tokens;
        }
    }
}

fn fmt_tokens(n: i64) -> String {
    let s = n.abs().to_string();
    let len = s.len();
    let mut result = String::with_capacity(len + len / 3);
    for (i, c) in s.bytes().enumerate() {
        result.push(c as char);
        let remaining = len - i - 1;
        if remaining > 0 && remaining % 3 == 0 {
            result.push(',');
        }
    }
    if n < 0 {
        format!("-{}", result)
    } else {
        result
    }
}

fn fmt_cost(usd: f64) -> String {
    format!("${:.6}", usd)
}

fn render_live_feed(f: &mut ratatui::Frame, state: &TuiState, area: Rect) {
    let main = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    let items: Vec<ListItem> = state
        .recent_requests
        .iter()
        .map(|req| {
            let ag = agent::agent_from_str(&req.agent);
            let time = Local
                .timestamp_opt(req.timestamp, 0)
                .single()
                .map(|dt| dt.format("%H:%M:%S").to_string())
                .unwrap_or_default();
            let line1 = Line::from(vec![
                Span::styled(
                    ag.display_name().to_string(),
                    Style::default().fg(ag.color()),
                ),
                Span::raw(format!("  {}  {}", req.model, time)),
            ]);
            let line2 = Line::from(format!(
                "  in: {} out: {}  {}",
                fmt_tokens(req.input_tokens),
                fmt_tokens(req.output_tokens),
                fmt_cost(req.cost_usd),
            ));
            ListItem::new(Text::from(vec![line1, line2]))
        })
        .collect();

    let feed = List::new(items)
        .block(Block::default().title(" LIVE FEED ").borders(Borders::ALL));
    f.render_widget(feed, main[0]);

    let mut lines: Vec<Line> = Vec::new();
    for ag in agent::all_agents() {
        let (inp, out, cost) = state
            .per_agent
            .get(ag.as_str())
            .map(|t| (t.input_tokens, t.output_tokens, t.cost_usd))
            .unwrap_or((0, 0, 0.0));
        lines.push(Line::from(vec![
            Span::styled(
                format!("  {:<12}", ag.display_name()),
                Style::default().fg(ag.color()),
            ),
            Span::raw(format!(
                " {} / {} tok  {}",
                fmt_tokens(inp),
                fmt_tokens(out),
                fmt_cost(cost),
            )),
        ]));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(format!(
        "  Total cost:   {}",
        fmt_cost(state.session_cost)
    )));
    lines.push(Line::from(format!(
        "  Total tokens: {}",
        fmt_tokens(state.session_input_tokens + state.session_output_tokens)
    )));
    lines.push(Line::from(format!(
        "  Requests:     {}",
        state.request_count
    )));

    let totals = Paragraph::new(Text::from(lines))
        .block(Block::default().title(" SESSION TOTALS ").borders(Borders::ALL));
    f.render_widget(totals, main[1]);
}

fn render_daily_spend(f: &mut ratatui::Frame, state: &TuiState, area: Rect) {
    if state.daily_totals.is_empty() {
        let msg = Paragraph::new("no data yet — run some queries through the proxy")
            .block(
                Block::default()
                    .title(" DAILY SPEND — last 7 days ")
                    .borders(Borders::ALL),
            );
        f.render_widget(msg, area);
        return;
    }

    let inner = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(5), Constraint::Min(0)])
        .split(area);

    // Sparkline: daily_totals is DESC from DB, reverse for left→right chronological
    let spark_data: Vec<u64> = state
        .daily_totals
        .iter()
        .rev()
        .map(|d| (d.cost_usd * 1_000_000.0) as u64)
        .collect();

    let sparkline = Sparkline::default()
        .block(
            Block::default()
                .title(" DAILY SPEND — last 7 days ")
                .borders(Borders::ALL),
        )
        .data(&spark_data)
        .style(Style::default().fg(Color::Cyan));
    f.render_widget(sparkline, inner[0]);

    let bold = Style::default().add_modifier(Modifier::BOLD);
    let header = Row::new(vec![
        Cell::from(Span::styled("Date", bold)),
        Cell::from(Span::styled("Cost", bold)),
        Cell::from(Span::styled("Input tok", bold)),
        Cell::from(Span::styled("Output tok", bold)),
    ]);

    let seven_day_total: f64 = state.daily_totals.iter().map(|d| d.cost_usd).sum();

    let mut rows: Vec<Row> = state
        .daily_totals
        .iter()
        .map(|d| {
            Row::new(vec![
                Cell::from(d.date.clone()),
                Cell::from(fmt_cost(d.cost_usd)),
                Cell::from(fmt_tokens(d.input_tokens)),
                Cell::from(fmt_tokens(d.output_tokens)),
            ])
        })
        .collect();

    rows.push(Row::new(vec![
        Cell::from(Span::styled(
            format!("7-day total: {}", fmt_cost(seven_day_total)),
            bold,
        )),
        Cell::from(""),
        Cell::from(""),
        Cell::from(""),
    ]));

    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(12),
            Constraint::Length(14),
            Constraint::Length(14),
        ],
    )
    .header(header)
    .block(Block::default().title(" BREAKDOWN ").borders(Borders::ALL));

    f.render_widget(table, inner[1]);
}

fn render_per_agent(f: &mut ratatui::Frame, state: &TuiState, area: Rect) {
    let bold = Style::default().add_modifier(Modifier::BOLD);
    let header = Row::new(vec![
        Cell::from(Span::styled("Agent", bold)),
        Cell::from(Span::styled("Requests", bold)),
        Cell::from(Span::styled("Input tok", bold)),
        Cell::from(Span::styled("Output tok", bold)),
        Cell::from(Span::styled("Cost", bold)),
    ]);

    let mut rows: Vec<Row> = agent::all_agents()
        .iter()
        .map(|ag| {
            let (req, inp, out, cost) = state
                .per_agent
                .get(ag.as_str())
                .map(|t| (t.request_count, t.input_tokens, t.output_tokens, t.cost_usd))
                .unwrap_or((0, 0, 0, 0.0));
            Row::new(vec![
                Cell::from(Span::styled(
                    ag.display_name().to_string(),
                    Style::default().fg(ag.color()),
                )),
                Cell::from(req.to_string()),
                Cell::from(fmt_tokens(inp)),
                Cell::from(fmt_tokens(out)),
                Cell::from(fmt_cost(cost)),
            ])
        })
        .collect();

    rows.push(Row::new(vec![
        Cell::from("──────────────"),
        Cell::from("──────────"),
        Cell::from("────────────"),
        Cell::from("────────────"),
        Cell::from("──────────"),
    ]));

    rows.push(Row::new(vec![
        Cell::from(Span::styled("TOTAL", bold)),
        Cell::from(Span::styled(state.request_count.to_string(), bold)),
        Cell::from(Span::styled(fmt_tokens(state.session_input_tokens), bold)),
        Cell::from(Span::styled(fmt_tokens(state.session_output_tokens), bold)),
        Cell::from(Span::styled(fmt_cost(state.session_cost), bold)),
    ]));

    let table = Table::new(
        rows,
        [
            Constraint::Length(14),
            Constraint::Length(10),
            Constraint::Length(12),
            Constraint::Length(12),
            Constraint::Length(10),
        ],
    )
    .header(header)
    .block(
        Block::default()
            .title(" PER-AGENT BREAKDOWN — this session ")
            .borders(Borders::ALL),
    );

    f.render_widget(table, area);
}

fn render(f: &mut ratatui::Frame, state: &TuiState, port: u16) {
    let area = f.size();

    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(area);

    let title = Paragraph::new(format!(
        " agentwatch v0.1.0              [tab] switch view   session: {}",
        fmt_cost(state.session_cost)
    ))
    .style(Style::default().fg(Color::White).bg(Color::DarkGray));
    f.render_widget(title, outer[0]);

    match state.current_tab {
        0 => render_live_feed(f, state, outer[1]),
        1 => render_daily_spend(f, state, outer[1]),
        2 => render_per_agent(f, state, outer[1]),
        _ => {}
    }

    let status = Paragraph::new(format!(
        " proxy: http://localhost:{}   [q] quit   [tab] next view",
        port
    ))
    .style(Style::default().fg(Color::DarkGray));
    f.render_widget(status, outer[2]);
}

pub async fn run_tui(
    mut rx: broadcast::Receiver<ProxyEvent>,
    conn: Connection,
    port: u16,
) -> Result<()> {
    enable_raw_mode()?;
    let mut stdout = std::io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut state = TuiState::default();
    refresh_historical(&mut state, &conn)?;
    terminal.draw(|f| render(f, &state, port))?;

    let result = tui_loop(&mut terminal, &mut rx, &mut state, &conn, port).await;

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();

    result
}

async fn tui_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    rx: &mut broadcast::Receiver<ProxyEvent>,
    state: &mut TuiState,
    conn: &Connection,
    port: u16,
) -> Result<()> {
    loop {
        if state.last_db_refresh.elapsed() >= Duration::from_secs(30) {
            let _ = refresh_historical(state, conn);
        }

        if event::poll(Duration::ZERO)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    match key.code {
                        KeyCode::Char('q') => return Ok(()),
                        KeyCode::Char('c')
                            if key.modifiers.contains(KeyModifiers::CONTROL) =>
                        {
                            return Ok(())
                        }
                        KeyCode::Tab => {
                            state.next_tab();
                            terminal.draw(|f| render(f, state, port))?;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
        }

        tokio::select! {
            event = rx.recv() => {
                match event {
                    Ok(e) => apply_event(state, e),
                    Err(broadcast::error::RecvError::Closed) => return Ok(()),
                    Err(broadcast::error::RecvError::Lagged(_)) => {}
                }
            }
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }

        terminal.draw(|f| render(f, state, port))?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proxy::ProxyEvent;
    use rusqlite::Connection;

    fn test_db() -> Connection {
        let conn = Connection::open_in_memory().expect("in-memory db");
        crate::db::run_migrations(&conn).expect("migrations");
        conn
    }

    fn new_request(agent: &str, input: i64, output: i64, cost: f64) -> ProxyEvent {
        ProxyEvent::NewRequest {
            agent: agent.to_string(),
            model: "test-model".to_string(),
            input_tokens: input,
            output_tokens: output,
            cost_usd: cost,
            timestamp: 0,
        }
    }

    #[test]
    fn test_apply_new_request() {
        let mut state = TuiState::default();
        apply_event(&mut state, new_request("claude-code", 100, 50, 0.001));
        assert_eq!(state.request_count, 1);
        assert!((state.session_cost - 0.001).abs() < 1e-9);
        let t = state.per_agent.get("claude-code").expect("per_agent entry created");
        assert_eq!(t.input_tokens, 100);
        assert_eq!(t.output_tokens, 50);
        assert_eq!(t.request_count, 1);
    }

    #[test]
    fn test_recent_requests_cap() {
        let mut state = TuiState::default();
        for _ in 0..55 {
            apply_event(&mut state, new_request("claude-code", 10, 5, 0.0001));
        }
        assert_eq!(state.recent_requests.len(), 50);
    }

    #[test]
    fn test_session_updated() {
        let mut state = TuiState::default();
        apply_event(
            &mut state,
            ProxyEvent::SessionUpdated {
                total_cost_usd: 0.005,
                total_input_tokens: 500,
                total_output_tokens: 200,
            },
        );
        assert!((state.session_cost - 0.005).abs() < 1e-9);
        assert_eq!(state.session_input_tokens, 500);
        assert_eq!(state.session_output_tokens, 200);
    }

    #[test]
    fn test_next_tab_wraps() {
        let mut state = TuiState::default();
        assert_eq!(state.current_tab, 0);
        state.next_tab();
        assert_eq!(state.current_tab, 1);
        state.next_tab();
        assert_eq!(state.current_tab, 2);
        state.next_tab();
        assert_eq!(state.current_tab, 0);
        state.next_tab();
        assert_eq!(state.current_tab, 1);
    }

    #[test]
    fn test_refresh_historical() {
        let conn = test_db();
        db::upsert_daily_total(&conn, "2026-07-11", "all", 1000, 500, 0.01).unwrap();
        db::upsert_daily_total(&conn, "2026-07-12", "all", 2000, 1000, 0.02).unwrap();
        let mut state = TuiState::default();
        refresh_historical(&mut state, &conn).unwrap();
        assert_eq!(state.daily_totals.len(), 2);
    }
}


