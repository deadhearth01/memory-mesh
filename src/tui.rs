//! Terminal console: `mm` with no arguments (or `mm tui`).
//!
//! Every control of the web console, in the terminal: an overview, a filterable facts
//! table with time travel, the entity tree, the audit timeline, the privacy shield,
//! conflict review, agent management with live MCP health checks, recall, and teach
//! with a live verdict preview. It reads and writes the same database as the web
//! console and every connected agent, and refreshes when any of them changes memory.

use crate::db::{self, Fact, Res, Source};
use crate::engine::{self, Claim, Outcome};
use crate::{privacy, query, setup};
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, BorderType, Cell, Clear, List, ListItem, ListState, Paragraph, Row, Table, TableState,
    Tabs, Wrap,
};
use ratatui::{DefaultTerminal, Frame, Terminal};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

const ACCENT: Color = Color::Rgb(62, 207, 142);
const DIM: Color = Color::Rgb(124, 135, 150);
const LINE: Color = Color::Rgb(64, 70, 82);
const SEL: Color = Color::Rgb(36, 44, 56);
const AMBER: Color = Color::Rgb(245, 165, 36);
const RED: Color = Color::Rgb(240, 68, 56);
const ORANGE: Color = Color::Rgb(251, 122, 60);
const CYAN: Color = Color::Rgb(34, 195, 230);
const SKY: Color = Color::Rgb(56, 189, 248);
const LIME: Color = Color::Rgb(163, 230, 53);
const TEAL: Color = Color::Rgb(45, 212, 191);

fn status_color(s: &str) -> Color {
    match s {
        "current" => ACCENT,
        "historical" => DIM,
        "quarantined" => AMBER,
        "rejected" => RED,
        "stale" => ORANGE,
        "merged" => CYAN,
        _ => Color::Reset,
    }
}

fn verdict_color(v: &str) -> Color {
    match v {
        "NEW" => ACCENT,
        "DUPLICATE" => SKY,
        "MODIFY" => Color::Rgb(96, 165, 250),
        "REPLACE" => TEAL,
        "COEXIST" => LIME,
        "BACKFILL" => DIM,
        "QUARANTINE" => AMBER,
        "REJECT" => RED,
        "STALE" | "CASCADE" => ORANGE,
        "PROMOTE" => CYAN,
        _ => Color::Reset,
    }
}

fn kind_color(k: &str) -> Color {
    match k {
        "EMAIL" => SKY,
        "PHONE" => AMBER,
        "PAN" => ORANGE,
        "AADHAAR" | "CARD" | "CREDIT_CARD" => RED,
        "IP" => TEAL,
        "NAME" => LIME,
        _ => CYAN,
    }
}

fn trust_color(t: f64) -> Color {
    if t >= 0.7 {
        ACCENT
    } else if t >= 0.4 {
        AMBER
    } else {
        RED
    }
}

fn d10(s: &str) -> &str {
    s.get(..10).unwrap_or(s)
}

fn hms(s: &str) -> &str {
    s.get(11..19).unwrap_or("")
}

fn ago(ts: &str) -> String {
    let Ok(t) = chrono::DateTime::parse_from_rfc3339(ts) else {
        return d10(ts).to_string();
    };
    let s = (chrono::Utc::now().timestamp() - t.timestamp()).max(0);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", s / 60),
        3600..=86399 => format!("{}h ago", s / 3600),
        _ => format!("{}d ago", s / 86400),
    }
}

fn trunc(s: &str, n: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() <= n {
        s
    } else {
        s.chars().take(n.saturating_sub(1)).collect::<String>() + "…"
    }
}

fn dim(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::new().fg(DIM))
}

fn bold(s: impl Into<String>) -> Span<'static> {
    Span::styled(s.into(), Style::new().add_modifier(Modifier::BOLD))
}

fn colored(s: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(s.into(), Style::new().fg(c))
}

fn panel(title: &str) -> Block<'static> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(LINE))
        .title(Span::styled(
            format!(" {title} "),
            Style::new().add_modifier(Modifier::BOLD),
        ))
}

/// Kind of a Parda tag such as `EMAIL_3` → `EMAIL`; `None` if `inner` is not a tag.
fn tag_kind(inner: &str) -> Option<String> {
    let first = inner.chars().next()?;
    if !first.is_ascii_uppercase()
        || !inner
            .chars()
            .all(|c| c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit())
    {
        return None;
    }
    Some(
        inner
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end_matches('_')
            .to_string(),
    )
}

enum Tok {
    Lit(String),
    Tag(String, String),
}

fn tokens(red: &str) -> Vec<Tok> {
    let mut out = vec![];
    let (mut last, mut i) = (0, 0);
    while i < red.len() {
        if red.as_bytes()[i] == b'[' {
            if let Some(end) = red[i + 1..].find(']') {
                let inner = &red[i + 1..i + 1 + end];
                if let Some(k) = tag_kind(inner) {
                    out.push(Tok::Lit(red[last..i].to_string()));
                    out.push(Tok::Tag(format!("[{inner}]"), k));
                    i += end + 2;
                    last = i;
                    continue;
                }
            }
        }
        i += red[i..].chars().next().map_or(1, char::len_utf8);
    }
    out.push(Tok::Lit(red[last..].to_string()));
    out
}

/// Align a raw value with its Parda-redacted form: `(text, Some(kind))` marks a span Parda
/// replaced, `(text, None)` is shared verbatim. Falls back to the whole value unmarked.
pub fn align_redaction(raw: &str, red: &str) -> Vec<(String, Option<String>)> {
    let toks = tokens(red);
    let mut parts = vec![];
    let mut pos = 0;
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Lit(l) => {
                if l.is_empty() {
                    continue;
                }
                match raw[pos..].find(l.as_str()) {
                    Some(at) => {
                        parts.push((l.clone(), None));
                        pos += at + l.len();
                    }
                    None => return vec![(raw.to_string(), None)],
                }
            }
            Tok::Tag(_, k) => {
                let next = toks[i + 1..].iter().find_map(|x| match x {
                    Tok::Lit(l) if !l.is_empty() => Some(l),
                    _ => None,
                });
                let end = next
                    .and_then(|l| raw[pos..].find(l.as_str()).map(|a| pos + a))
                    .unwrap_or(raw.len());
                parts.push((raw[pos..end].to_string(), Some(k.clone())));
                pos = end;
            }
        }
    }
    parts
}

fn marked(raw: &str, red: &str) -> Vec<Span<'static>> {
    align_redaction(raw, red)
        .into_iter()
        .map(|(t, k)| match k {
            Some(k) => Span::styled(
                t,
                Style::new()
                    .fg(kind_color(&k))
                    .add_modifier(Modifier::UNDERLINED | Modifier::BOLD),
            ),
            None => Span::raw(t),
        })
        .collect()
}

fn tagged(red: &str) -> Vec<Span<'static>> {
    tokens(red)
        .into_iter()
        .filter_map(|t| match t {
            Tok::Lit(l) if l.is_empty() => None,
            Tok::Lit(l) => Some(Span::raw(l)),
            Tok::Tag(tag, k) => Some(Span::styled(
                tag,
                Style::new().fg(kind_color(&k)).add_modifier(Modifier::BOLD),
            )),
        })
        .collect()
}

/// One line of editable text with a cursor (counted in characters).
#[derive(Default, Clone, Debug)]
pub struct Input {
    /// Current text.
    pub value: String,
    cur: usize,
}

impl Input {
    fn set(&mut self, s: &str) {
        self.value = s.to_string();
        self.cur = s.chars().count();
    }

    fn clear(&mut self) {
        self.set("");
    }

    fn byte(&self, ci: usize) -> usize {
        self.value
            .char_indices()
            .nth(ci)
            .map(|(b, _)| b)
            .unwrap_or(self.value.len())
    }

    fn at_end(&self) -> bool {
        self.cur == self.value.chars().count()
    }

    /// Apply an editing key; true when the text changed.
    fn key(&mut self, k: KeyEvent) -> bool {
        let n = self.value.chars().count();
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Char('u') if ctrl => {
                self.clear();
                true
            }
            KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => {
                let b = self.byte(self.cur);
                self.value.insert(b, c);
                self.cur += 1;
                true
            }
            KeyCode::Backspace if self.cur > 0 => {
                self.cur -= 1;
                let b = self.byte(self.cur);
                self.value.remove(b);
                true
            }
            KeyCode::Delete if self.cur < n => {
                let b = self.byte(self.cur);
                self.value.remove(b);
                true
            }
            KeyCode::Left => {
                self.cur = self.cur.saturating_sub(1);
                false
            }
            KeyCode::Right => {
                self.cur = (self.cur + 1).min(n);
                false
            }
            KeyCode::Home => {
                self.cur = 0;
                false
            }
            KeyCode::End => {
                self.cur = n;
                false
            }
            _ => false,
        }
    }

    /// Visible window of `w` characters and the cursor column inside it.
    fn view(&self, w: usize) -> (String, u16) {
        let w = w.max(1);
        let start = (self.cur + 1).saturating_sub(w);
        let shown: String = self.value.chars().skip(start).take(w).collect();
        (shown, (self.cur - start) as u16)
    }
}

/// The nine views, in the same order as the web console.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    /// KPIs, verdict mix, source trust, latest decisions.
    Overview,
    /// Every fact with filters, sorting and time travel.
    Facts,
    /// Entity → attribute → value tree with dependencies.
    Graph,
    /// Audit log of every operation by every agent.
    Timeline,
    /// What Parda detected and what agents receive instead.
    Privacy,
    /// Held claims and stale facts awaiting review.
    Conflicts,
    /// Block / allow agents, integration health, source trust.
    Agents,
    /// Recall a belief, now or as of a date.
    Ask,
    /// Add a fact with a live verdict preview.
    Teach,
}

/// Tabs in display order (keys `1`–`9`).
pub const TABS: [Tab; 9] = [
    Tab::Overview,
    Tab::Facts,
    Tab::Graph,
    Tab::Timeline,
    Tab::Privacy,
    Tab::Conflicts,
    Tab::Agents,
    Tab::Ask,
    Tab::Teach,
];

impl Tab {
    /// Display name.
    pub fn title(self) -> &'static str {
        match self {
            Tab::Overview => "Overview",
            Tab::Facts => "Facts",
            Tab::Graph => "Graph",
            Tab::Timeline => "Timeline",
            Tab::Privacy => "Privacy",
            Tab::Conflicts => "Conflicts",
            Tab::Agents => "Agents",
            Tab::Ask => "Ask",
            Tab::Teach => "Teach",
        }
    }

    fn idx(self) -> usize {
        TABS.iter().position(|t| *t == self).unwrap_or(0)
    }
}

/// subject → (attribute, context) → facts with their status at the selected instant.
type Tree<'a> = BTreeMap<&'a str, BTreeMap<(&'a str, &'a str), Vec<(&'a FactRow, String)>>>;

struct FactRow {
    f: Fact,
    eff: f64,
    reverify: bool,
}

struct AgentRow {
    name: String,
    channels: Vec<String>,
    ops: i64,
    last: String,
    blocked: bool,
    wrote: usize,
}

#[derive(Default)]
struct Snap {
    facts: Vec<FactRow>,
    events: Vec<db::Event>,
    agents: Vec<AgentRow>,
    sources: Vec<Source>,
    deps: Vec<db::Dep>,
    stats: Value,
}

fn load(c: &Connection) -> Res<Snap> {
    let mut facts = vec![];
    for f in db::facts_where(c, "1=1 ORDER BY id", &[])? {
        let (eff, reverify) = query::decay(c, &f)?;
        facts.push(FactRow { f, eff, reverify });
    }
    let mut wrote: BTreeMap<String, usize> = BTreeMap::new();
    for r in &facts {
        *wrote.entry(r.f.agent.clone()).or_default() += 1;
    }
    let mut by: BTreeMap<String, AgentRow> = BTreeMap::new();
    for a in db::agents(c)? {
        let e = by.entry(a.name.clone()).or_insert_with(|| AgentRow {
            name: a.name.clone(),
            channels: vec![],
            ops: 0,
            last: String::new(),
            blocked: false,
            wrote: wrote.get(&a.name).copied().unwrap_or(0),
        });
        e.channels.push(a.channel.clone());
        e.ops += a.ops;
        e.blocked |= a.blocked;
        if a.last_seen > e.last {
            e.last = a.last_seen.clone();
        }
    }
    let mut agents: Vec<AgentRow> = by.into_values().collect();
    agents.sort_by(|a, b| b.last.cmp(&a.last));
    let mut sources = db::sources(c)?;
    sources.sort_by(|a, b| b.trust.total_cmp(&a.trust));
    Ok(Snap {
        facts,
        events: db::events(c, 500)?,
        agents,
        sources,
        deps: db::all_deps(c)?,
        stats: query::stats(c)?,
    })
}

/// Cheap fingerprint of the database: changes whenever any agent changes memory.
fn signature(c: &Connection) -> Res<String> {
    Ok(c.query_row(
        "SELECT (SELECT COALESCE(MAX(id),0) FROM events)||':'||(SELECT COUNT(*) FROM facts)||':'||\
         (SELECT COALESCE(SUM(length(status)),0) FROM facts)||':'||\
         (SELECT COALESCE(SUM(ops),0)||'/'||COALESCE(SUM(blocked),0) FROM agents)",
        [],
        |r| r.get(0),
    )?)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Normal,
    Search,
    Form,
    Scan,
    AsOf,
}

enum Pending {
    ConnectAll,
}

struct Inspect {
    id: i64,
    why: Value,
    scroll: u16,
}

struct ScanResult {
    text: String,
    kinds: Vec<String>,
    redacted: Option<String>,
}

const STATUS_FILTERS: [&str; 7] = [
    "all",
    "current",
    "quarantined",
    "stale",
    "historical",
    "merged",
    "rejected",
];
const SORTS: [&str; 4] = ["id", "slot", "confidence", "recorded"];
const ASK_LABELS: [&str; 4] = ["Entity", "Attribute", "Context", "As of (YYYY-MM-DD)"];
const TEACH_LABELS: [&str; 8] = [
    "Entity",
    "Attribute",
    "Value",
    "Context",
    "Valid from",
    "Source",
    "Trust for a new source (0-1)",
    "Depends on (slot, slot …)",
];

/// The terminal console. Public so tests can drive it headlessly with [`App::on_key`]
/// and [`App::render_text`].
pub struct App {
    conn: Connection,
    agent: String,
    snap: Snap,
    sig: String,
    last_poll: Instant,
    /// Visible view.
    pub tab: Tab,
    mode: Mode,
    toast: Option<(String, bool, Instant)>,
    search: Input,
    f_status: usize,
    f_ctx: usize,
    f_sort: usize,
    f_desc: bool,
    as_of: Option<String>,
    as_of_in: Input,
    facts_sel: TableState,
    g_hist: bool,
    g_agents: bool,
    graph_sel: ListState,
    t_agent: usize,
    t_action: usize,
    tl_sel: ListState,
    p_sel: TableState,
    scan_in: Input,
    scan_out: Option<ScanResult>,
    c_sel: ListState,
    a_sel: TableState,
    integ: Vec<Value>,
    health_rx: Option<Receiver<Vec<Value>>>,
    ask: [Input; 4],
    ask_focus: usize,
    ask_res: Option<Result<query::Recall, String>>,
    teach: [Input; 8],
    teach_focus: usize,
    preview: Option<Result<Outcome, String>>,
    stored: Option<Outcome>,
    inspect: Option<Inspect>,
    help: bool,
    confirm: Option<(String, Pending)>,
}

fn step(cur: Option<usize>, len: usize, code: KeyCode) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let c = cur.unwrap_or(0) as i64;
    let n = match code {
        KeyCode::Down | KeyCode::Char('j') => c + 1,
        KeyCode::Up | KeyCode::Char('k') => c - 1,
        KeyCode::PageDown => c + 10,
        KeyCode::PageUp => c - 10,
        KeyCode::Home | KeyCode::Char('g') => 0,
        KeyCode::End | KeyCode::Char('G') => len as i64 - 1,
        _ => return Some(cur.unwrap_or(0).min(len - 1)),
    };
    Some(n.clamp(0, len as i64 - 1) as usize)
}

fn is_nav(code: KeyCode) -> bool {
    matches!(
        code,
        KeyCode::Down
            | KeyCode::Up
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::Char('j' | 'k' | 'g' | 'G')
    )
}

fn centered(area: Rect, w_pct: u16, h_pct: u16) -> Rect {
    let w = area.width * w_pct / 100;
    let h = area.height * h_pct / 100;
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

/// Run the terminal console until the user quits.
pub fn run(agent: &str) -> Res<()> {
    let conn = db::open()?;
    let mut app = App::new(conn, agent)?;
    let mut term = ratatui::try_init()?;
    let r = app.event_loop(&mut term);
    ratatui::restore();
    r
}

impl App {
    /// A console over `conn`; writes are attributed to `agent` on channel `tui`.
    pub fn new(conn: Connection, agent: &str) -> Res<App> {
        let snap = load(&conn)?;
        let sig = signature(&conn)?;
        Ok(App {
            conn,
            agent: agent.to_string(),
            snap,
            sig,
            last_poll: Instant::now(),
            tab: Tab::Overview,
            mode: Mode::Normal,
            toast: None,
            search: Input::default(),
            f_status: 0,
            f_ctx: 0,
            f_sort: 0,
            f_desc: true,
            as_of: None,
            as_of_in: Input::default(),
            facts_sel: TableState::default().with_selected(Some(0)),
            g_hist: false,
            g_agents: false,
            graph_sel: ListState::default().with_selected(Some(0)),
            t_agent: 0,
            t_action: 0,
            tl_sel: ListState::default().with_selected(Some(0)),
            p_sel: TableState::default().with_selected(Some(0)),
            scan_in: Input::default(),
            scan_out: None,
            c_sel: ListState::default().with_selected(Some(0)),
            a_sel: TableState::default().with_selected(Some(0)),
            integ: setup::integrations(),
            health_rx: None,
            ask: Default::default(),
            ask_focus: 0,
            ask_res: None,
            teach: Default::default(),
            teach_focus: 0,
            preview: None,
            stored: None,
            inspect: None,
            help: false,
            confirm: None,
        })
    }

    fn event_loop(&mut self, term: &mut DefaultTerminal) -> Res<()> {
        loop {
            term.draw(|f| self.draw(f))?;
            if event::poll(Duration::from_millis(250))? {
                if let Event::Key(k) = event::read()? {
                    if self.on_key(k) {
                        return Ok(());
                    }
                }
            }
            self.tick();
        }
    }

    /// Background work: health-check results, live refresh, toast expiry.
    pub fn tick(&mut self) {
        if let Some(rx) = &self.health_rx {
            if let Ok(v) = rx.try_recv() {
                self.integ = v;
                self.health_rx = None;
                let bad = self
                    .integ
                    .iter()
                    .filter(|i| i["configured"] == true && i["health"]["ok"] != true)
                    .count();
                let ok = self
                    .integ
                    .iter()
                    .filter(|i| i["health"]["ok"] == true)
                    .count();
                if bad > 0 {
                    self.say(
                        format!("{bad} connected agent(s) failed the MCP handshake"),
                        true,
                    );
                } else {
                    self.say(format!("{ok} agent(s) passed a live MCP handshake"), false);
                }
            }
        }
        if self.last_poll.elapsed() > Duration::from_millis(1500) {
            self.last_poll = Instant::now();
            if let Ok(s) = signature(&self.conn) {
                if s != self.sig {
                    let _ = self.reload();
                }
            }
        }
        if let Some((_, _, t)) = &self.toast {
            if t.elapsed() > Duration::from_secs(5) {
                self.toast = None;
            }
        }
    }

    fn reload(&mut self) -> Res<()> {
        self.snap = load(&self.conn)?;
        self.sig = signature(&self.conn)?;
        if let Some(ins) = &self.inspect {
            let (id, scroll) = (ins.id, ins.scroll);
            if let Ok(why) = query::why(&self.conn, id) {
                self.inspect = Some(Inspect { id, why, scroll });
            }
        }
        Ok(())
    }

    fn say(&mut self, msg: impl Into<String>, err: bool) {
        self.toast = Some((msg.into(), err, Instant::now()));
    }

    /// The database connection the console works on (for tests).
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Last status message, if any (for tests).
    pub fn message(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.0.as_str())
    }

    fn goto(&mut self, t: Tab) {
        self.tab = t;
        self.mode = if matches!(t, Tab::Ask | Tab::Teach) {
            Mode::Form
        } else {
            Mode::Normal
        };
    }

    fn open(&mut self, id: i64) {
        match query::why(&self.conn, id) {
            Ok(why) => self.inspect = Some(Inspect { id, why, scroll: 0 }),
            Err(e) => self.say(e.to_string(), true),
        }
    }

    // ---------- derived views ----------

    fn contexts(&self) -> Vec<String> {
        self.snap
            .facts
            .iter()
            .map(|r| r.f.context.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn ctx_filter(&self) -> Option<String> {
        (self.f_ctx > 0)
            .then(|| self.contexts().get(self.f_ctx - 1).cloned())
            .flatten()
    }

    fn times(&self) -> Vec<String> {
        self.snap
            .facts
            .iter()
            .map(|r| d10(&r.f.valid_from).to_string())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn status_at(&self, f: &Fact) -> Option<String> {
        let Some(t) = &self.as_of else {
            return Some(f.status.clone());
        };
        let end = format!("{t}T23:59:59Z");
        if f.valid_from > end {
            return None;
        }
        if ["quarantined", "rejected", "merged"].contains(&f.status.as_str()) {
            return (f.recorded_at <= end).then(|| f.status.clone());
        }
        if f.valid_to.as_deref().map_or(true, |v| v > end.as_str()) {
            Some("current".into())
        } else {
            Some("historical".into())
        }
    }

    fn matches(&self, f: &Fact) -> bool {
        let q = self.search.value.trim().to_lowercase();
        if q.is_empty() {
            return true;
        }
        if let Some(id) = q.strip_prefix('#') {
            return f.id.to_string() == id;
        }
        [
            &f.subject,
            &f.attribute,
            &f.value,
            &f.context,
            &f.source,
            &f.agent,
        ]
        .iter()
        .any(|s| s.to_lowercase().contains(&q))
    }

    fn facts_view(&self) -> Vec<(&FactRow, String)> {
        let st = STATUS_FILTERS[self.f_status];
        let ctx = self.ctx_filter();
        let mut v: Vec<(&FactRow, String)> = self
            .snap
            .facts
            .iter()
            .filter_map(|r| self.status_at(&r.f).map(|s| (r, s)))
            .filter(|(_, s)| st == "all" || s == st)
            .filter(|(r, _)| ctx.as_ref().map_or(true, |c| &r.f.context == c))
            .filter(|(r, _)| self.matches(&r.f))
            .collect();
        match SORTS[self.f_sort] {
            "slot" => v.sort_by(|a, b| {
                (&a.0.f.subject, &a.0.f.attribute, &a.0.f.context, a.0.f.id).cmp(&(
                    &b.0.f.subject,
                    &b.0.f.attribute,
                    &b.0.f.context,
                    b.0.f.id,
                ))
            }),
            "confidence" => v.sort_by(|a, b| a.0.eff.total_cmp(&b.0.eff)),
            "recorded" => v.sort_by(|a, b| a.0.f.recorded_at.cmp(&b.0.f.recorded_at)),
            _ => v.sort_by_key(|x| x.0.f.id),
        }
        if self.f_desc {
            v.reverse();
        }
        v
    }

    fn graph_rows(&self) -> Vec<(Line<'static>, Option<i64>)> {
        let ctx = self.ctx_filter();
        let mut tree: Tree = BTreeMap::new();
        for r in &self.snap.facts {
            let Some(s) = self.status_at(&r.f) else {
                continue;
            };
            if !self.g_hist && matches!(s.as_str(), "historical" | "rejected" | "merged") {
                continue;
            }
            if ctx.as_ref().is_some_and(|c| &r.f.context != c) || !self.matches(&r.f) {
                continue;
            }
            tree.entry(&r.f.subject)
                .or_default()
                .entry((&r.f.attribute, &r.f.context))
                .or_default()
                .push((r, s));
        }
        let mut out = vec![];
        for (subject, slots) in tree {
            out.push((
                Line::from(vec![
                    colored("◆ ", ACCENT),
                    bold(subject.to_string()),
                    dim(format!("  {} slot(s)", slots.len())),
                ]),
                None,
            ));
            for ((attr, ctx), mut facts) in slots {
                out.push((
                    Line::from(vec![
                        dim("  ├─ "),
                        Span::raw(attr.to_string()),
                        dim(format!(" @{ctx}")),
                    ]),
                    None,
                ));
                facts.sort_by_key(|(r, s)| (s != "current", s == "historical", r.f.id));
                for (r, s) in facts {
                    let mut spans = vec![
                        dim("  │    "),
                        colored("● ", status_color(&s)),
                        Span::styled(
                            trunc(&r.f.value, 48),
                            Style::new()
                                .fg(status_color(&s))
                                .add_modifier(Modifier::BOLD),
                        ),
                        dim(format!(
                            "  #{} {s} · conf {:.2} · ← {}",
                            r.f.id, r.eff, r.f.source
                        )),
                    ];
                    if self.g_agents {
                        spans.push(colored(format!(" · via {}", r.f.agent), SKY));
                    }
                    if r.f.pii.is_some() {
                        spans.push(colored(" · PII shielded", SKY));
                    }
                    out.push((Line::from(spans), Some(r.f.id)));
                    for d in self.snap.deps.iter().filter(|d| d.fact_id == r.f.id) {
                        out.push((
                            Line::from(vec![
                                dim("  │        ↳ depends on "),
                                colored(
                                    format!("{}.{}@{}", d.subject, d.attribute, d.context),
                                    ORANGE,
                                ),
                            ]),
                            Some(r.f.id),
                        ));
                    }
                }
            }
        }
        out
    }

    fn tl_agents(&self) -> Vec<String> {
        self.snap
            .events
            .iter()
            .map(|e| e.agent.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn tl_actions(&self) -> Vec<String> {
        self.snap
            .events
            .iter()
            .map(|e| e.action.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    fn timeline_rows(&self) -> Vec<(Line<'static>, Option<i64>)> {
        let agent = (self.t_agent > 0)
            .then(|| self.tl_agents().get(self.t_agent - 1).cloned())
            .flatten();
        let action = (self.t_action > 0)
            .then(|| self.tl_actions().get(self.t_action - 1).cloned())
            .flatten();
        let q = self.search.value.trim().to_lowercase();
        let mut out = vec![];
        let mut day = String::new();
        for e in &self.snap.events {
            if agent.as_ref().is_some_and(|a| &e.agent != a)
                || action.as_ref().is_some_and(|a| &e.action != a)
            {
                continue;
            }
            if !q.is_empty() {
                let hay = format!(
                    "{} {} {} {}",
                    e.agent,
                    e.action,
                    e.input,
                    e.reason.as_deref().unwrap_or("")
                )
                .to_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }
            if d10(&e.ts) != day {
                day = d10(&e.ts).to_string();
                out.push((Line::from(colored(format!("── {day} ──"), DIM)), None));
            }
            let fact = e
                .fact_id
                .and_then(|id| self.snap.facts.iter().find(|r| r.f.id == id));
            let what = match (fact, &e.reason) {
                (Some(r), _) if e.verdict.is_some() || e.action == "remember" => {
                    format!("{} = {}", r.f.slot(), trunc(&r.f.value, 40))
                }
                (_, Some(reason)) => reason.clone(),
                _ => trunc(&e.input, 60),
            };
            let mut spans = vec![
                dim(format!("  {} ", hms(&e.ts))),
                Span::styled(format!("{:<14}", trunc(&e.agent, 14)), Style::new().fg(SKY)),
                dim(format!("{:<8}", e.channel)),
                Span::raw(format!("{:<10}", e.action)),
            ];
            match &e.verdict {
                Some(v) => spans.push(Span::styled(
                    format!("{v:<11}"),
                    Style::new()
                        .fg(verdict_color(v))
                        .add_modifier(Modifier::BOLD),
                )),
                None => spans.push(Span::raw(format!("{:<11}", ""))),
            }
            if let Some(id) = e.fact_id {
                spans.push(dim(format!("#{id:<4} ")));
            }
            spans.push(Span::raw(trunc(&what, 90)));
            out.push((Line::from(spans), e.fact_id));
        }
        out
    }

    fn pii_facts(&self) -> Vec<&FactRow> {
        self.snap
            .facts
            .iter()
            .filter(|r| r.f.pii.is_some() && self.matches(&r.f))
            .collect()
    }

    fn conflict_facts(&self) -> Vec<&FactRow> {
        let mut v: Vec<&FactRow> = self
            .snap
            .facts
            .iter()
            .filter(|r| r.f.status == "quarantined")
            .collect();
        v.extend(self.snap.facts.iter().filter(|r| r.f.status == "stale"));
        v
    }

    // ---------- actions ----------

    fn review(&mut self, id: i64, accept: bool) {
        match engine::review(&self.conn, id, accept, &self.agent) {
            Ok(o) => {
                let msg = if accept {
                    format!("#{id} accepted: {} {}", o.verdict.as_str(), o.slot)
                } else {
                    format!("#{id} rejected; its source loses trust")
                };
                self.say(msg, false);
            }
            Err(e) => self.say(e.to_string(), true),
        }
        let _ = self.reload();
    }

    fn toggle_block(&mut self, name: &str, blocked: bool) {
        if name == self.agent || name == "web-console" {
            self.say("A console cannot block itself", true);
            return;
        }
        let r = db::set_agent_blocked(&self.conn, name, blocked).and_then(|_| {
            let verb = if blocked { "blocked" } else { "unblocked" };
            db::log_event(
                &self.conn,
                &self.agent,
                "tui",
                if blocked { "block" } else { "unblock" },
                name,
                None,
                None,
                Some(&format!("agent '{name}' {verb} from the terminal console")),
            )
        });
        match r {
            Ok(()) if blocked => self.say(
                format!("{name} blocked: its reads and writes are now refused"),
                false,
            ),
            Ok(()) => self.say(format!("{name} allowed again"), false),
            Err(e) => self.say(e.to_string(), true),
        }
        let _ = self.reload();
    }

    fn start_health(&mut self) {
        if self.health_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(setup::doctor());
        });
        self.health_rx = Some(rx);
        self.say(
            "Launching each agent's configured MCP command for a live handshake…",
            false,
        );
    }

    fn connect_all(&mut self) {
        match setup::configure(false) {
            Ok(rows) => {
                let ok: Vec<String> = rows
                    .iter()
                    .filter(|(_, r)| r.contains("configured"))
                    .map(|(n, _)| n.clone())
                    .collect();
                self.integ = setup::integrations();
                self.say(
                    if ok.is_empty() {
                        "No installed agents found to connect".to_string()
                    } else {
                        format!("{} ready. Restart them to load the tools.", ok.join(", "))
                    },
                    false,
                );
            }
            Err(e) => self.say(e.to_string(), true),
        }
    }

    fn export_csv(&mut self) {
        let esc = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut out = String::from(
            "id,status,subject,attribute,value,context,source,agent,confidence,valid_from,valid_to,recorded_at,verdict,reason\n",
        );
        for (r, s) in self.facts_view() {
            let f = &r.f;
            out += &format!(
                "{},{},{},{},{},{},{},{},{:.3},{},{},{},{},{}\n",
                f.id,
                s,
                esc(&f.subject),
                esc(&f.attribute),
                esc(&f.value),
                esc(&f.context),
                esc(&f.source),
                esc(&f.agent),
                r.eff,
                f.valid_from,
                f.valid_to.as_deref().unwrap_or(""),
                f.recorded_at,
                f.verdict,
                esc(&f.reason)
            );
        }
        let path = std::env::current_dir()
            .unwrap_or_default()
            .join("memorymesh-facts.csv");
        match std::fs::write(&path, out) {
            Ok(()) => self.say(format!("Exported to {}", path.display()), false),
            Err(e) => self.say(format!("Export failed: {e}"), true),
        }
    }

    fn run_scan(&mut self) {
        let text = self.scan_in.value.clone();
        if text.trim().is_empty() {
            return;
        }
        if !privacy::enabled() {
            self.say("Parda is not installed: the privacy shield is off", true);
            return;
        }
        let sh = privacy::scan(&text);
        self.scan_out = Some(ScanResult {
            text,
            kinds: sh.as_ref().map(|s| s.kinds.clone()).unwrap_or_default(),
            redacted: sh.map(|s| s.redacted),
        });
    }

    fn recall(&mut self) {
        let [s, a, c, t] = &self.ask;
        if s.value.trim().is_empty() || a.value.trim().is_empty() {
            self.say("Entity and attribute are required", true);
            return;
        }
        let ctx = Some(c.value.trim()).filter(|x| !x.is_empty());
        let at = Some(t.value.trim()).filter(|x| !x.is_empty());
        let r = query::recall(&self.conn, &s.value, &a.value, ctx, at);
        if let Ok(rec) = &r {
            let _ = db::touch_agent(&self.conn, &self.agent, "tui");
            let _ = db::log_event(
                &self.conn,
                &self.agent,
                "tui",
                "recall",
                &rec.slot,
                None,
                rec.answers.first().map(|a| a.fact.id),
                None,
            );
        }
        self.ask_res = Some(r.map_err(|e| e.to_string()));
        let _ = self.reload();
    }

    fn claim(&self) -> Result<Option<Claim>, String> {
        let v = |i: usize| self.teach[i].value.trim().to_string();
        if v(0).is_empty() || v(1).is_empty() || v(2).is_empty() {
            return Ok(None);
        }
        let opt = |i: usize| Some(v(i)).filter(|x| !x.is_empty());
        let trust = match opt(6) {
            Some(t) => Some(
                t.parse::<f64>()
                    .map_err(|_| "trust must be a number between 0 and 1".to_string())?,
            ),
            None => None,
        };
        Ok(Some(Claim {
            subject: v(0),
            attribute: v(1),
            value: self.teach[2].value.clone(),
            context: opt(3),
            valid_from: opt(4),
            source: opt(5),
            trust,
            depends_on: v(7)
                .split([',', ' '])
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .collect(),
            ..Default::default()
        }))
    }

    fn refresh_preview(&mut self) {
        self.preview = match self.claim() {
            Ok(Some(c)) => {
                Some(engine::preview(&self.conn, &c, &self.agent, "tui").map_err(|e| e.to_string()))
            }
            Ok(None) => None,
            Err(e) => Some(Err(e)),
        };
    }

    fn commit(&mut self) {
        match self.claim() {
            Ok(Some(c)) => match engine::remember(&self.conn, &c, &self.agent, "tui") {
                Ok(o) => {
                    self.say(
                        format!(
                            "Stored #{} {} {} = {}",
                            o.fact_id,
                            o.verdict.as_str(),
                            o.slot,
                            o.value
                        ),
                        false,
                    );
                    self.stored = Some(o);
                    self.teach[2].clear();
                    self.teach[4].clear();
                    self.teach_focus = 2;
                    let _ = self.reload();
                    self.refresh_preview();
                }
                Err(e) => self.say(e.to_string(), true),
            },
            Ok(None) => self.say("Entity, attribute and value are required", true),
            Err(e) => self.say(e, true),
        }
    }

    fn prefill_teach(&mut self, id: i64) {
        if let Some(r) = self.snap.facts.iter().find(|r| r.f.id == id) {
            let f = r.f.clone();
            for (i, v) in [&f.subject, &f.attribute, &f.value, &f.context]
                .into_iter()
                .enumerate()
            {
                self.teach[i].set(v);
            }
            self.teach[4].clear();
            self.teach[5].clear();
            self.teach[6].clear();
            self.teach[7].clear();
            self.teach_focus = 2;
            self.inspect = None;
            self.goto(Tab::Teach);
            self.refresh_preview();
        }
    }

    fn suggestions(&self) -> Vec<String> {
        let (field, inputs) = match self.tab {
            Tab::Ask => (self.ask_focus, &self.ask[..]),
            Tab::Teach => (self.teach_focus, &self.teach[..]),
            _ => return vec![],
        };
        let pick: fn(&Fact) -> &str = match field {
            0 => |f| &f.subject,
            1 => |f| &f.attribute,
            3 if self.tab == Tab::Teach => |f| &f.context,
            2 if self.tab == Tab::Ask => |f| &f.context,
            5 if self.tab == Tab::Teach => |f| &f.source,
            _ => return vec![],
        };
        let q = inputs[field].value.trim().to_lowercase();
        let subj = inputs[0].value.trim().to_lowercase();
        self.snap
            .facts
            .iter()
            .filter(|r| field == 0 || subj.is_empty() || r.f.subject == subj)
            .map(|r| pick(&r.f).to_string())
            .filter(|s| s.starts_with(&q) && *s != q)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .take(6)
            .collect()
    }

    // ---------- keys ----------

    /// Handle one key press; returns true when the console should quit.
    pub fn on_key(&mut self, k: KeyEvent) -> bool {
        if k.kind != KeyEventKind::Press {
            return false;
        }
        if k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL) {
            return true;
        }
        if let Some((_, p)) = self.confirm.take() {
            if matches!(k.code, KeyCode::Char('y' | 'Y')) {
                match p {
                    Pending::ConnectAll => self.connect_all(),
                }
            } else {
                self.say("Cancelled", false);
            }
            return false;
        }
        if self.help {
            self.help = false;
            return false;
        }
        if self.inspect.is_some() {
            self.key_inspect(k);
            return false;
        }
        match self.mode {
            Mode::Search => {
                match k.code {
                    KeyCode::Esc => {
                        self.search.clear();
                        self.mode = Mode::Normal;
                    }
                    KeyCode::Enter | KeyCode::Down => self.mode = Mode::Normal,
                    _ => {
                        if self.search.key(k) {
                            self.facts_sel.select(Some(0));
                            self.graph_sel.select(Some(0));
                            self.tl_sel.select(Some(0));
                            self.p_sel.select(Some(0));
                        }
                    }
                }
                return false;
            }
            Mode::AsOf => {
                match k.code {
                    KeyCode::Esc => self.mode = Mode::Normal,
                    KeyCode::Enter => {
                        let v = self.as_of_in.value.trim().to_string();
                        if v.is_empty() || v == "now" {
                            self.as_of = None;
                            self.mode = Mode::Normal;
                        } else {
                            match engine::norm_time(Some(&v)) {
                                Ok(t) => {
                                    self.as_of = Some(d10(&t).to_string());
                                    self.mode = Mode::Normal;
                                }
                                Err(e) => self.say(e, true),
                            }
                        }
                    }
                    _ => {
                        self.as_of_in.key(k);
                    }
                }
                return false;
            }
            Mode::Scan => {
                match k.code {
                    KeyCode::Esc => self.mode = Mode::Normal,
                    KeyCode::Enter => self.run_scan(),
                    _ => {
                        self.scan_in.key(k);
                    }
                }
                return false;
            }
            Mode::Form => return self.key_form(k),
            Mode::Normal => {}
        }
        match k.code {
            KeyCode::Char('q') => return true,
            KeyCode::Char('?') => self.help = true,
            KeyCode::Char(d @ '1'..='9') => self.goto(TABS[(d as u8 - b'1') as usize]),
            KeyCode::Tab => self.goto(TABS[(self.tab.idx() + 1) % TABS.len()]),
            KeyCode::BackTab => self.goto(TABS[(self.tab.idx() + TABS.len() - 1) % TABS.len()]),
            KeyCode::Char('/') => {
                if !matches!(
                    self.tab,
                    Tab::Facts | Tab::Graph | Tab::Timeline | Tab::Privacy
                ) {
                    self.goto(Tab::Facts);
                }
                self.mode = Mode::Search;
            }
            KeyCode::Char('R') => match self.reload() {
                Ok(()) => self.say("Reloaded", false),
                Err(e) => self.say(e.to_string(), true),
            },
            KeyCode::Char('[') | KeyCode::Char(']') => self.time_step(k.code == KeyCode::Char(']')),
            KeyCode::Char('n') if self.as_of.is_some() => self.as_of = None,
            _ => self.key_tab(k),
        }
        false
    }

    fn time_step(&mut self, forward: bool) {
        let ts = self.times();
        if ts.is_empty() {
            return;
        }
        let i = match &self.as_of {
            None => ts.len(),
            Some(t) => ts.iter().position(|x| x == t).unwrap_or(ts.len()),
        };
        let j = if forward { i + 1 } else { i.saturating_sub(1) };
        self.as_of = ts.get(j).cloned();
    }

    fn key_tab(&mut self, k: KeyEvent) {
        let code = k.code;
        match self.tab {
            Tab::Overview => match code {
                KeyCode::Char('c') => self.goto(Tab::Conflicts),
                KeyCode::Char('a') => self.goto(Tab::Agents),
                _ => {}
            },
            Tab::Facts => {
                let n = self.facts_view().len();
                if is_nav(code) {
                    self.facts_sel
                        .select(step(self.facts_sel.selected(), n, code));
                    return;
                }
                match code {
                    KeyCode::Enter => {
                        let id = self
                            .facts_view()
                            .get(self.facts_sel.selected().unwrap_or(0))
                            .map(|x| x.0.f.id);
                        if let Some(id) = id {
                            self.open(id);
                        }
                    }
                    KeyCode::Char('s') => {
                        self.f_status = (self.f_status + 1) % STATUS_FILTERS.len()
                    }
                    KeyCode::Char('c') => {
                        self.f_ctx = (self.f_ctx + 1) % (self.contexts().len() + 1)
                    }
                    KeyCode::Char('o') => self.f_sort = (self.f_sort + 1) % SORTS.len(),
                    KeyCode::Char('r') => self.f_desc = !self.f_desc,
                    KeyCode::Char('t') => {
                        self.as_of_in.set(self.as_of.as_deref().unwrap_or(""));
                        self.mode = Mode::AsOf;
                    }
                    KeyCode::Char('e') => self.export_csv(),
                    _ => {}
                }
                self.facts_sel.select(Some(0));
            }
            Tab::Graph => {
                let rows = self.graph_rows();
                if is_nav(code) {
                    self.graph_sel
                        .select(step(self.graph_sel.selected(), rows.len(), code));
                    return;
                }
                match code {
                    KeyCode::Enter => {
                        if let Some(id) = rows
                            .get(self.graph_sel.selected().unwrap_or(0))
                            .and_then(|r| r.1)
                        {
                            self.open(id);
                        }
                    }
                    KeyCode::Char('h') => self.g_hist = !self.g_hist,
                    KeyCode::Char('a') => self.g_agents = !self.g_agents,
                    KeyCode::Char('c') => {
                        self.f_ctx = (self.f_ctx + 1) % (self.contexts().len() + 1)
                    }
                    KeyCode::Char('t') => {
                        self.as_of_in.set(self.as_of.as_deref().unwrap_or(""));
                        self.mode = Mode::AsOf;
                    }
                    _ => {}
                }
            }
            Tab::Timeline => {
                let rows = self.timeline_rows();
                if is_nav(code) {
                    self.tl_sel
                        .select(step(self.tl_sel.selected(), rows.len(), code));
                    return;
                }
                match code {
                    KeyCode::Enter => {
                        if let Some(id) = rows
                            .get(self.tl_sel.selected().unwrap_or(0))
                            .and_then(|r| r.1)
                        {
                            self.open(id);
                        }
                    }
                    KeyCode::Char('a') => {
                        self.t_agent = (self.t_agent + 1) % (self.tl_agents().len() + 1);
                        self.tl_sel.select(Some(0));
                    }
                    KeyCode::Char('v') => {
                        self.t_action = (self.t_action + 1) % (self.tl_actions().len() + 1);
                        self.tl_sel.select(Some(0));
                    }
                    _ => {}
                }
            }
            Tab::Privacy => {
                let n = self.pii_facts().len();
                if is_nav(code) {
                    self.p_sel.select(step(self.p_sel.selected(), n, code));
                    return;
                }
                match code {
                    KeyCode::Enter => {
                        let id = self
                            .pii_facts()
                            .get(self.p_sel.selected().unwrap_or(0))
                            .map(|r| r.f.id);
                        if let Some(id) = id {
                            self.open(id);
                        }
                    }
                    KeyCode::Char('s') => self.mode = Mode::Scan,
                    _ => {}
                }
            }
            Tab::Conflicts => {
                let items: Vec<(i64, String)> = self
                    .conflict_facts()
                    .iter()
                    .map(|r| (r.f.id, r.f.status.clone()))
                    .collect();
                if is_nav(code) {
                    self.c_sel
                        .select(step(self.c_sel.selected(), items.len(), code));
                    return;
                }
                let Some((id, status)) = items.get(self.c_sel.selected().unwrap_or(0)).cloned()
                else {
                    return;
                };
                match code {
                    KeyCode::Enter => self.open(id),
                    KeyCode::Char('a') => self.review(id, true),
                    KeyCode::Char('x') if status == "quarantined" => self.review(id, false),
                    KeyCode::Char('x') => {
                        self.say("Stale facts are re-verified (a) or updated (u)", true)
                    }
                    KeyCode::Char('u') => self.prefill_teach(id),
                    _ => {}
                }
            }
            Tab::Agents => {
                let n = self.snap.agents.len();
                if is_nav(code) {
                    self.a_sel.select(step(self.a_sel.selected(), n, code));
                    return;
                }
                match code {
                    KeyCode::Char(' ') | KeyCode::Char('b') | KeyCode::Enter => {
                        if let Some(a) = self.snap.agents.get(self.a_sel.selected().unwrap_or(0)) {
                            let (name, blocked) = (a.name.clone(), a.blocked);
                            self.toggle_block(&name, !blocked);
                        }
                    }
                    KeyCode::Char('h') => self.start_health(),
                    KeyCode::Char('c') => {
                        self.confirm = Some((
                            "Register MemoryMesh in every installed agent (edits their MCP config files)?".into(),
                            Pending::ConnectAll,
                        ))
                    }
                    _ => {}
                }
            }
            Tab::Ask | Tab::Teach => {
                if matches!(
                    code,
                    KeyCode::Enter | KeyCode::Char('i') | KeyCode::Char('e')
                ) {
                    self.mode = Mode::Form;
                }
            }
        }
    }

    fn key_form(&mut self, k: KeyEvent) -> bool {
        let n = if self.tab == Tab::Ask { 4 } else { 8 };
        let focus = if self.tab == Tab::Ask {
            self.ask_focus
        } else {
            self.teach_focus
        };
        let mut nf = focus;
        match k.code {
            KeyCode::Esc => {
                self.mode = Mode::Normal;
                return false;
            }
            KeyCode::Tab | KeyCode::Down => nf = (focus + 1) % n,
            KeyCode::BackTab | KeyCode::Up => nf = (focus + n - 1) % n,
            KeyCode::Enter => {
                if self.tab == Tab::Ask {
                    self.recall();
                } else {
                    self.commit();
                }
                return false;
            }
            KeyCode::Char('l') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                if self.tab == Tab::Ask {
                    self.ask = Default::default();
                    self.ask_res = None;
                } else {
                    self.teach = Default::default();
                    self.preview = None;
                    self.stored = None;
                }
                nf = 0;
            }
            KeyCode::Right => {
                let at_end = if self.tab == Tab::Ask {
                    self.ask[focus].at_end()
                } else {
                    self.teach[focus].at_end()
                };
                let sug = self.suggestions();
                if at_end && !sug.is_empty() {
                    if self.tab == Tab::Ask {
                        self.ask[focus].set(&sug[0]);
                    } else {
                        self.teach[focus].set(&sug[0]);
                        self.refresh_preview();
                    }
                } else if self.tab == Tab::Ask {
                    self.ask[focus].key(k);
                } else {
                    self.teach[focus].key(k);
                }
            }
            _ => {
                if self.tab == Tab::Ask {
                    self.ask[focus].key(k);
                } else if self.teach[focus].key(k) {
                    self.refresh_preview();
                }
            }
        }
        if self.tab == Tab::Ask {
            self.ask_focus = nf;
        } else {
            self.teach_focus = nf;
        }
        false
    }

    fn key_inspect(&mut self, k: KeyEvent) {
        let Some(ins) = self.inspect.as_mut() else {
            return;
        };
        let id = ins.id;
        let status = ins.why["fact"]["status"].as_str().unwrap_or("").to_string();
        match k.code {
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Enter | KeyCode::Backspace => {
                self.inspect = None
            }
            KeyCode::Down | KeyCode::Char('j') => ins.scroll = ins.scroll.saturating_add(1),
            KeyCode::Up | KeyCode::Char('k') => ins.scroll = ins.scroll.saturating_sub(1),
            KeyCode::PageDown => ins.scroll = ins.scroll.saturating_add(10),
            KeyCode::PageUp => ins.scroll = ins.scroll.saturating_sub(10),
            KeyCode::Char('a') if status == "quarantined" || status == "stale" => {
                self.review(id, true)
            }
            KeyCode::Char('x') if status == "quarantined" => self.review(id, false),
            KeyCode::Char('u') => self.prefill_teach(id),
            _ => {}
        }
    }

    // ---------- drawing ----------

    /// Render the whole console into `f`.
    pub fn draw(&mut self, f: &mut Frame) {
        let [top, tabs, body, foot] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(f.area());
        self.draw_top(f, top);
        self.draw_tabs(f, tabs);
        match self.tab {
            Tab::Overview => self.draw_overview(f, body),
            Tab::Facts => self.draw_facts(f, body),
            Tab::Graph => self.draw_graph(f, body),
            Tab::Timeline => self.draw_timeline(f, body),
            Tab::Privacy => self.draw_privacy(f, body),
            Tab::Conflicts => self.draw_conflicts(f, body),
            Tab::Agents => self.draw_agents(f, body),
            Tab::Ask => self.draw_ask(f, body),
            Tab::Teach => self.draw_teach(f, body),
        }
        self.draw_footer(f, foot);
        if self.inspect.is_some() {
            self.draw_inspect(f, f.area());
        }
        if self.help {
            self.draw_help(f, f.area());
        }
        if let Some((q, _)) = &self.confirm {
            let a = centered(f.area(), 60, 20);
            f.render_widget(Clear, a);
            f.render_widget(
                Paragraph::new(vec![
                    Line::from(""),
                    Line::from(bold(q.clone())),
                    Line::from(""),
                    Line::from(vec![
                        colored("y", ACCENT),
                        dim(" confirm · any other key cancels"),
                    ]),
                ])
                .wrap(Wrap { trim: true })
                .alignment(Alignment::Center)
                .block(panel("Confirm")),
                a,
            );
        }
    }

    /// Render into an in-memory `w`×`h` terminal and return its cells (text and colours).
    pub fn render_buffer(&mut self, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut t = Terminal::new(TestBackend::new(w, h)).expect("test backend");
        t.draw(|f| self.draw(f)).expect("draw");
        t.backend().buffer().clone()
    }

    /// Render into an in-memory `w`×`h` terminal and return the screen as text.
    pub fn render_text(&mut self, w: u16, h: u16) -> String {
        self.render_buffer(w, h)
            .content
            .chunks(w as usize)
            .map(|row| row.iter().map(|c| c.symbol()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn draw_top(&self, f: &mut Frame, a: Rect) {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                colored(" ◆ ", ACCENT),
                bold("MemoryMesh"),
                dim("  conflict-aware agent memory"),
            ])),
            a,
        );
        let live = if self.health_rx.is_some() {
            colored("● checking agents", AMBER)
        } else {
            colored("● live", ACCENT)
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                dim(format!(
                    "privacy {} · {} · as {} · ",
                    self.snap.stats["privacy"].as_str().unwrap_or("off"),
                    self.snap.stats["db"].as_str().unwrap_or(""),
                    self.agent
                )),
                live,
                Span::raw(" "),
            ]))
            .alignment(Alignment::Right),
            a,
        );
    }

    fn draw_tabs(&self, f: &mut Frame, a: Rect) {
        let conflicts = self.conflict_facts().len();
        let titles: Vec<Line> = TABS
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let badge = match t {
                    Tab::Facts => format!(" {}", self.snap.facts.len()),
                    Tab::Privacy => format!(
                        " {}",
                        self.snap.facts.iter().filter(|r| r.f.pii.is_some()).count()
                    ),
                    Tab::Conflicts if conflicts > 0 => format!(" {conflicts}"),
                    Tab::Agents => format!(" {}", self.snap.agents.len()),
                    _ => String::new(),
                };
                Line::from(vec![
                    dim(format!("{} ", i + 1)),
                    Span::raw(t.title()),
                    Span::styled(
                        badge,
                        Style::new().fg(if *t == Tab::Conflicts { AMBER } else { DIM }),
                    ),
                ])
            })
            .collect();
        f.render_widget(
            Tabs::new(titles)
                .select(self.tab.idx())
                .divider(dim("│"))
                .highlight_style(
                    Style::new()
                        .fg(Color::Black)
                        .bg(ACCENT)
                        .add_modifier(Modifier::BOLD),
                ),
            a,
        );
    }

    fn draw_footer(&self, f: &mut Frame, a: Rect) {
        if let Some((m, err, _)) = &self.toast {
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    colored(
                        if *err { " ✕ " } else { " ✓ " },
                        if *err { RED } else { ACCENT },
                    ),
                    Span::raw(m.clone()),
                ])),
                a,
            );
            return;
        }
        let hints: &str = match (self.mode, self.tab) {
            (Mode::Search, _) => "type to filter · Enter keep · Esc clear",
            (Mode::AsOf, _) => "YYYY-MM-DD · empty or 'now' = present · Enter apply · Esc cancel",
            (Mode::Scan, _) => "type text · Enter scan with Parda (nothing is stored) · Esc done",
            (Mode::Form, Tab::Ask) => "↑↓/Tab field · → complete · Enter recall · Ctrl+L clear · Esc leave form",
            (Mode::Form, _) => "↑↓/Tab field · → complete · Enter store · Ctrl+L clear · Esc leave form",
            (_, Tab::Overview) => "1-9/Tab views · / search · c conflicts · a agents · ? help · q quit",
            (_, Tab::Facts) => "↑↓ select · Enter inspect · s status · c context · o sort · r reverse · t/[ ] time travel · e export CSV · / search",
            (_, Tab::Graph) => "↑↓ select · Enter inspect · h history · a agents · c context · t/[ ] time travel · / search",
            (_, Tab::Timeline) => "↑↓ select · Enter inspect fact · a agent filter · v action filter · / search",
            (_, Tab::Privacy) => "↑↓ select · Enter inspect · s test the shield · / search",
            (_, Tab::Conflicts) => "↑↓ select · a accept / re-verify · x reject · u update value · Enter inspect",
            (_, Tab::Agents) => "↑↓ select · Space block/allow · h live health check · c connect all detected",
            (_, _) => "Enter / i edit the form · 1-9 views · q quit",
        };
        f.render_widget(Paragraph::new(Line::from(dim(format!(" {hints}")))), a);
    }

    fn kpi(f: &mut Frame, a: Rect, label: &str, value: String, sub: String, c: Color) {
        f.render_widget(
            Paragraph::new(vec![
                Line::from(dim(label.to_string())),
                Line::from(Span::styled(
                    value,
                    Style::new().fg(c).add_modifier(Modifier::BOLD),
                )),
                Line::from(dim(sub)),
            ])
            .block(
                Block::bordered()
                    .border_type(BorderType::Rounded)
                    .border_style(Style::new().fg(LINE)),
            ),
            a,
        );
    }

    fn bar(n: f64, max: f64, w: usize) -> String {
        let len = if max > 0.0 {
            ((n / max) * w as f64).round() as usize
        } else {
            0
        };
        "█".repeat(len.max(usize::from(n > 0.0)))
    }

    fn draw_overview(&self, f: &mut Frame, a: Rect) {
        let st = &self.snap.stats;
        let n = |k: &str| st["by_status"][k].as_i64().unwrap_or(0);
        let believed = n("current") + n("stale");
        let held = n("quarantined");
        let stale = n("stale");
        let recheck = self
            .snap
            .facts
            .iter()
            .filter(|r| r.reverify && matches!(r.f.status.as_str(), "current" | "stale"))
            .count();
        let blocked = self.snap.agents.iter().filter(|a| a.blocked).count();
        let [kpis, mid, bot] = Layout::vertical([
            Constraint::Length(5),
            Constraint::Fill(1),
            Constraint::Fill(1),
        ])
        .areas(a);
        let c = Layout::horizontal([Constraint::Ratio(1, 6); 6]).split(kpis);
        Self::kpi(
            f,
            c[0],
            "Believed facts",
            believed.to_string(),
            format!("{} entities", st["entities"]),
            ACCENT,
        );
        Self::kpi(
            f,
            c[1],
            "Open conflicts",
            (held + stale).to_string(),
            format!("{held} held · {stale} stale"),
            if held + stale > 0 { AMBER } else { ACCENT },
        );
        Self::kpi(
            f,
            c[2],
            "Need re-check",
            recheck.to_string(),
            "decayed or upstream changed".into(),
            if recheck > 0 { ORANGE } else { ACCENT },
        );
        Self::kpi(
            f,
            c[3],
            "History kept",
            n("historical").to_string(),
            "nothing is deleted".into(),
            DIM,
        );
        Self::kpi(
            f,
            c[4],
            "PII shielded",
            st["pii_shielded"].to_string(),
            "raw values stay local".into(),
            SKY,
        );
        Self::kpi(
            f,
            c[5],
            "Agents",
            self.snap.agents.len().to_string(),
            format!("{blocked} blocked"),
            Color::Reset,
        );

        let [vm, tr] =
            Layout::horizontal([Constraint::Percentage(50), Constraint::Percentage(50)]).areas(mid);
        let mut verdicts: Vec<(String, i64)> = st["by_verdict"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_i64().unwrap_or(0)))
                    .collect()
            })
            .unwrap_or_default();
        verdicts.sort_by_key(|v| std::cmp::Reverse(v.1));
        let max = verdicts.first().map(|v| v.1).unwrap_or(1) as f64;
        let w = vm.width.saturating_sub(22) as usize;
        let lines: Vec<Line> = verdicts
            .iter()
            .map(|(k, v)| {
                Line::from(vec![
                    Span::raw(format!(" {k:<11}")),
                    colored(Self::bar(*v as f64, max, w), verdict_color(k)),
                    dim(format!(" {v}")),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines).block(panel("Verdict mix")), vm);
        let w = tr.width.saturating_sub(30) as usize;
        let lines: Vec<Line> = self
            .snap
            .sources
            .iter()
            .map(|s| {
                Line::from(vec![
                    Span::raw(format!(" {:<18}", trunc(&s.name, 18))),
                    colored(Self::bar(s.trust, 1.0, w), trust_color(s.trust)),
                    dim(format!(" {:.2}", s.trust)),
                ])
            })
            .collect();
        f.render_widget(
            Paragraph::new(lines).block(panel("Source trust · learned from outcomes")),
            tr,
        );

        let [ld, na] =
            Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(bot);
        let lines: Vec<Line> = self
            .snap
            .events
            .iter()
            .filter(|e| e.verdict.is_some())
            .take(bot.height as usize)
            .map(|e| {
                let v = e.verdict.clone().unwrap_or_default();
                let what = e
                    .fact_id
                    .and_then(|id| self.snap.facts.iter().find(|r| r.f.id == id))
                    .map(|r| format!("{} = {}", r.f.slot(), trunc(&r.f.value, 30)))
                    .unwrap_or_default();
                Line::from(vec![
                    dim(format!(" {:<9}", ago(&e.ts))),
                    Span::styled(format!("{:<13}", trunc(&e.agent, 12)), Style::new().fg(SKY)),
                    Span::styled(
                        format!("{v:<11}"),
                        Style::new()
                            .fg(verdict_color(&v))
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(what),
                ])
            })
            .collect();
        f.render_widget(Paragraph::new(lines).block(panel("Latest decisions")), ld);
        let mut lines: Vec<Line> = vec![];
        for r in &self.snap.facts {
            let (tag, c) = match r.f.status.as_str() {
                "quarantined" => ("held   ", AMBER),
                "stale" => ("stale  ", ORANGE),
                "current" if r.reverify => ("decayed", ORANGE),
                _ => continue,
            };
            lines.push(Line::from(vec![
                colored(format!(" {tag} "), c),
                dim(format!("#{:<4}", r.f.id)),
                Span::raw(format!("{} = {}", r.f.slot(), trunc(&r.f.value, 24))),
            ]));
        }
        if lines.is_empty() {
            lines.push(Line::from(colored(" Nothing needs attention", ACCENT)));
        }
        f.render_widget(
            Paragraph::new(lines).block(panel("Needs attention · c to review")),
            na,
        );
    }

    fn filter_bar(&self, extra: Vec<Span<'static>>) -> Line<'static> {
        let mut s = vec![];
        if self.mode == Mode::Search || !self.search.value.is_empty() {
            s.push(dim(" search "));
            s.push(Span::styled(
                format!("/{}", self.search.value),
                Style::new().fg(if self.mode == Mode::Search {
                    ACCENT
                } else {
                    Color::Reset
                }),
            ));
            s.push(dim("  "));
        } else {
            s.push(dim(" "));
        }
        s.extend(extra);
        Line::from(s)
    }

    fn opt_label(label: &str, value: String, key: &str) -> Vec<Span<'static>> {
        vec![
            dim(format!("{label} ")),
            colored(value, ACCENT),
            dim(format!(" ({key})   ")),
        ]
    }

    fn as_of_spans(&self) -> Vec<Span<'static>> {
        if self.mode == Mode::AsOf {
            vec![
                dim("as of "),
                Span::styled(
                    format!("{}▏", self.as_of_in.value),
                    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
            ]
        } else {
            Self::opt_label(
                "as of",
                self.as_of.clone().unwrap_or_else(|| "now".into()),
                "t / [ ]",
            )
        }
    }

    fn draw_facts(&mut self, f: &mut Frame, a: Rect) {
        let [bar, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(a);
        let mut extra = Self::opt_label("status", STATUS_FILTERS[self.f_status].into(), "s");
        extra.extend(Self::opt_label(
            "context",
            self.ctx_filter().unwrap_or_else(|| "all".into()),
            "c",
        ));
        extra.extend(Self::opt_label(
            "sort",
            format!(
                "{} {}",
                SORTS[self.f_sort],
                if self.f_desc { "↓" } else { "↑" }
            ),
            "o/r",
        ));
        extra.extend(self.as_of_spans());
        f.render_widget(Paragraph::new(self.filter_bar(extra)), bar);
        let (rows, n): (Vec<Row>, usize) = {
            let v = self.facts_view();
            let n = v.len();
            (
                v.into_iter()
                    .map(|(r, s)| {
                        let fx = &r.f;
                        let mut val = vec![Span::raw(fx.value.replace('\n', " "))];
                        if fx.pii.is_some() {
                            val.insert(0, colored("⛨ ", SKY));
                        }
                        Row::new(vec![
                            Cell::from(dim(format!("#{}", fx.id))),
                            Cell::from(colored(s.clone(), status_color(&s))),
                            Cell::from(format!("{}.{}", fx.subject, fx.attribute)),
                            Cell::from(Line::from(val)),
                            Cell::from(fx.context.clone()),
                            Cell::from(fx.source.clone()),
                            Cell::from(Span::styled(
                                format!("{:.2}", r.eff),
                                Style::new().fg(if r.reverify { ORANGE } else { Color::Reset }),
                            )),
                            Cell::from(Span::styled(fx.agent.clone(), Style::new().fg(SKY))),
                            Cell::from(dim(d10(&fx.valid_from).to_string())),
                        ])
                    })
                    .collect(),
                n,
            )
        };
        if self.facts_sel.selected().map_or(true, |s| s >= n) {
            self.facts_sel.select(Some(
                n.saturating_sub(1)
                    .min(self.facts_sel.selected().unwrap_or(0)),
            ));
        }
        let header = Row::new([
            "#",
            "status",
            "entity.attribute",
            "value",
            "context",
            "source",
            "conf",
            "agent",
            "valid from",
        ])
        .style(Style::new().fg(DIM).add_modifier(Modifier::BOLD));
        let t = Table::new(
            rows,
            [
                Constraint::Length(5),
                Constraint::Length(11),
                Constraint::Percentage(22),
                Constraint::Percentage(30),
                Constraint::Length(10),
                Constraint::Length(14),
                Constraint::Length(5),
                Constraint::Length(13),
                Constraint::Length(10),
            ],
        )
        .header(header)
        .block(panel(&format!(
            "Facts · {n} shown of {}",
            self.snap.facts.len()
        )))
        .row_highlight_style(Style::new().bg(SEL).add_modifier(Modifier::BOLD))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(t, body, &mut self.facts_sel);
        if n == 0 {
            f.render_widget(
                Paragraph::new(dim("No facts match these filters")).alignment(Alignment::Center),
                Rect::new(body.x, body.y + body.height / 2, body.width, 1),
            );
        }
    }

    fn draw_graph(&mut self, f: &mut Frame, a: Rect) {
        let [bar, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(a);
        let mut extra = Self::opt_label(
            "history",
            if self.g_hist { "shown" } else { "hidden" }.into(),
            "h",
        );
        extra.extend(Self::opt_label(
            "agents",
            if self.g_agents { "shown" } else { "hidden" }.into(),
            "a",
        ));
        extra.extend(Self::opt_label(
            "context",
            self.ctx_filter().unwrap_or_else(|| "all".into()),
            "c",
        ));
        extra.extend(self.as_of_spans());
        f.render_widget(Paragraph::new(self.filter_bar(extra)), bar);
        let rows = self.graph_rows();
        let entities = rows
            .iter()
            .filter(|r| r.1.is_none() && r.0.spans.first().is_some_and(|s| s.content.contains('◆')))
            .count();
        if self.graph_sel.selected().map_or(true, |s| s >= rows.len()) {
            self.graph_sel.select(Some(0));
        }
        let items: Vec<ListItem> = rows.into_iter().map(|(l, _)| ListItem::new(l)).collect();
        f.render_stateful_widget(
            List::new(items)
                .block(panel(&format!("Memory graph · {entities} entities")))
                .highlight_style(Style::new().bg(SEL)),
            body,
            &mut self.graph_sel,
        );
    }

    fn draw_timeline(&mut self, f: &mut Frame, a: Rect) {
        let [bar, body] = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(a);
        let agent = (self.t_agent > 0)
            .then(|| self.tl_agents().get(self.t_agent - 1).cloned())
            .flatten()
            .unwrap_or_else(|| "all".into());
        let action = (self.t_action > 0)
            .then(|| self.tl_actions().get(self.t_action - 1).cloned())
            .flatten()
            .unwrap_or_else(|| "all".into());
        let mut extra = Self::opt_label("agent", agent, "a");
        extra.extend(Self::opt_label("action", action, "v"));
        f.render_widget(Paragraph::new(self.filter_bar(extra)), bar);
        let rows = self.timeline_rows();
        let n = rows
            .iter()
            .filter(|r| {
                !r.0.spans
                    .first()
                    .is_some_and(|s| s.content.starts_with("──"))
            })
            .count();
        if self.tl_sel.selected().map_or(true, |s| s >= rows.len()) {
            self.tl_sel.select(Some(0));
        }
        let items: Vec<ListItem> = rows.into_iter().map(|(l, _)| ListItem::new(l)).collect();
        f.render_stateful_widget(
            List::new(items)
                .block(panel(&format!("Timeline · {n} events, newest first")))
                .highlight_style(Style::new().bg(SEL)),
            body,
            &mut self.tl_sel,
        );
    }

    fn draw_privacy(&mut self, f: &mut Frame, a: Rect) {
        let [head, body] = Layout::vertical([Constraint::Length(4), Constraint::Min(0)]).areas(a);
        let on = privacy::enabled();
        let pf = self.pii_facts();
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for r in &pf {
            for k in r.f.pii.as_deref().unwrap_or("").split(',') {
                *kinds.entry(k.to_string()).or_default() += 1;
            }
        }
        let mut kline = vec![dim(" PII kinds  ")];
        for (k, n) in &kinds {
            kline.push(colored(format!("{k} {n}  "), kind_color(k)));
        }
        if kinds.is_empty() {
            kline.push(dim("none yet"));
        }
        f.render_widget(
            Paragraph::new(vec![
                Line::from(vec![
                    dim(" Shield "),
                    Span::styled(
                        if on { "On" } else { "Off" },
                        Style::new().fg(if on { ACCENT } else { DIM }).add_modifier(Modifier::BOLD),
                    ),
                    dim(if on {
                        " · Parda scans every value at ingest · values shielded "
                    } else {
                        " · install Parda (github.com/deadhearth01/parda) to enable · values shielded "
                    }),
                    bold(format!("{}", pf.len())),
                    dim(format!(" of {} · raw values sent to agents ", self.snap.facts.len())),
                    colored("0", ACCENT),
                ]),
                Line::from(kline),
            ])
            .block(panel("Privacy · what Parda detected, and what agents receive instead")),
            head,
        );
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(62), Constraint::Percentage(38)])
                .areas(body);
        let n = pf.len();
        let rows: Vec<Row> = pf
            .iter()
            .map(|r| {
                let red = r.f.redacted.clone().unwrap_or_default();
                Row::new(vec![
                    Cell::from(dim(format!("#{}", r.f.id))),
                    Cell::from(format!("{}.{}", r.f.subject, r.f.attribute)),
                    Cell::from(Line::from(marked(&r.f.value, &red))),
                    Cell::from(Line::from(tagged(&red))),
                    Cell::from(Line::from(
                        r.f.pii
                            .as_deref()
                            .unwrap_or("")
                            .split(',')
                            .map(|k| colored(format!("{k} "), kind_color(k)))
                            .collect::<Vec<_>>(),
                    )),
                ])
            })
            .collect();
        if self.p_sel.selected().map_or(true, |s| s >= n) {
            self.p_sel.select(Some(0));
        }
        let t = Table::new(
            rows,
            [
                Constraint::Length(5),
                Constraint::Percentage(25),
                Constraint::Percentage(32),
                Constraint::Percentage(28),
                Constraint::Min(8),
            ],
        )
        .header(
            Row::new([
                "#",
                "slot",
                "stored locally (detected marked)",
                "shared with agents",
                "kinds",
            ])
            .style(Style::new().fg(DIM).add_modifier(Modifier::BOLD)),
        )
        .block(panel("Detected in memory"))
        .row_highlight_style(Style::new().bg(SEL))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(t, left, &mut self.p_sel);
        if n == 0 {
            f.render_widget(
                Paragraph::new(dim(if on {
                    "No PII detected yet. Emails, phones, PANs … stored by agents show up here."
                } else {
                    "The shield is off."
                }))
                .alignment(Alignment::Center)
                .wrap(Wrap { trim: true }),
                Rect::new(
                    left.x + 1,
                    left.y + left.height / 2,
                    left.width.saturating_sub(2),
                    2,
                ),
            );
        }
        let mut lines = vec![
            Line::from(dim("Runs Parda locally and stores nothing.")),
            Line::from(""),
            Line::from(vec![
                colored("› ", if self.mode == Mode::Scan { ACCENT } else { DIM }),
                if self.scan_in.value.is_empty() && self.mode != Mode::Scan {
                    dim("press s, then type e.g. Reach Ravi at ravi@gmail.com, pan: ABCDE1234F")
                } else {
                    Span::raw(self.scan_in.value.clone())
                },
            ]),
            Line::from(""),
        ];
        if let Some(s) = &self.scan_out {
            match &s.redacted {
                Some(red) => {
                    lines.push(Line::from(dim("Detected")));
                    lines.push(Line::from(marked(&s.text, red)));
                    lines.push(Line::from(""));
                    lines.push(Line::from(dim("An agent would receive")));
                    lines.push(Line::from(tagged(red)));
                    lines.push(Line::from(""));
                    lines.push(Line::from(
                        s.kinds
                            .iter()
                            .map(|k| colored(format!("{k}  "), kind_color(k)))
                            .collect::<Vec<_>>(),
                    ));
                }
                None => lines.push(Line::from(colored(
                    "No PII found. This text would be shared as is.",
                    ACCENT,
                ))),
            }
        }
        lines.push(Line::from(""));
        lines.push(Line::from(dim(
            "Raw values stay on this machine so conflict detection stays exact. Every MCP result and every non-console API response is scrubbed.",
        )));
        let inner = right.inner(ratatui::layout::Margin::new(1, 1));
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel("Test the shield · s")),
            right,
        );
        if self.mode == Mode::Scan {
            let (_, cx) = self.scan_in.view(inner.width.saturating_sub(2) as usize);
            f.set_cursor_position((
                inner.x + 2 + cx.min(inner.width.saturating_sub(3)),
                inner.y + 2,
            ));
        }
    }

    fn draw_conflicts(&mut self, f: &mut Frame, a: Rect) {
        let items: Vec<ListItem> = self
            .conflict_facts()
            .iter()
            .map(|r| {
                let fx = &r.f;
                let mut lines = vec![];
                if fx.status == "quarantined" {
                    lines.push(Line::from(vec![
                        Span::styled(
                            " HELD ",
                            Style::new()
                                .fg(Color::Black)
                                .bg(AMBER)
                                .add_modifier(Modifier::BOLD),
                        ),
                        dim(format!(" #{} ", fx.id)),
                        Span::raw(fx.slot()),
                        dim(" = "),
                        Span::styled(
                            trunc(&fx.value, 60),
                            Style::new().fg(AMBER).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    lines.push(Line::from(dim(format!(
                        "      claimed by {} (trust {:.2}) via {} · {}",
                        fx.source,
                        fx.trust,
                        fx.agent,
                        ago(&fx.recorded_at)
                    ))));
                    let cur: Vec<&FactRow> = self
                        .snap
                        .facts
                        .iter()
                        .filter(|c| {
                            c.f.status == "current"
                                && c.f.subject == fx.subject
                                && c.f.attribute == fx.attribute
                                && c.f.context == fx.context
                        })
                        .collect();
                    if cur.is_empty() {
                        lines.push(Line::from(dim("      no current belief in this slot")));
                    }
                    for c in cur {
                        lines.push(Line::from(vec![
                            dim("      current belief "),
                            dim(format!("#{} ", c.f.id)),
                            Span::styled(
                                trunc(&c.f.value, 50),
                                Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
                            ),
                            dim(format!(" from {} (trust {:.2})", c.f.source, c.f.trust)),
                        ]));
                    }
                    lines.push(Line::from(dim(format!(
                        "      why held: {}",
                        trunc(&fx.reason, 110)
                    ))));
                } else {
                    lines.push(Line::from(vec![
                        Span::styled(
                            " STALE ",
                            Style::new()
                                .fg(Color::Black)
                                .bg(ORANGE)
                                .add_modifier(Modifier::BOLD),
                        ),
                        dim(format!(" #{} ", fx.id)),
                        Span::raw(fx.slot()),
                        dim(" = "),
                        Span::styled(
                            trunc(&fx.value, 60),
                            Style::new().add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    lines.push(Line::from(dim(format!(
                        "      {}",
                        trunc(fx.note.as_deref().unwrap_or(&fx.reason), 120)
                    ))));
                }
                lines.push(Line::from(""));
                ListItem::new(Text::from(lines))
            })
            .collect();
        let n = items.len();
        if self.c_sel.selected().map_or(true, |s| s >= n) {
            self.c_sel.select(Some(0));
        }
        f.render_stateful_widget(
            List::new(items)
                .block(panel(&format!(
                    "Conflicts · {n} open · low-trust contradictions wait here for evidence or for you"
                )))
                .highlight_style(Style::new().bg(SEL))
                .highlight_symbol("▶"),
            a,
            &mut self.c_sel,
        );
        if n == 0 {
            f.render_widget(
                Paragraph::new(colored("No open conflicts. Memory is consistent.", ACCENT))
                    .alignment(Alignment::Center),
                Rect::new(a.x, a.y + a.height / 2, a.width, 1),
            );
        }
    }

    fn draw_agents(&mut self, f: &mut Frame, a: Rect) {
        let [left, right] =
            Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(a);
        let rows: Vec<Row> = self
            .snap
            .agents
            .iter()
            .map(|ag| {
                let is_self = ag.name == self.agent || ag.name == "web-console";
                Row::new(vec![
                    Cell::from(bold(ag.name.clone())),
                    Cell::from(dim(ag.channels.join(","))),
                    Cell::from(ag.ops.to_string()),
                    Cell::from(ag.wrote.to_string()),
                    Cell::from(dim(ago(&ag.last))),
                    Cell::from(if is_self {
                        dim("console")
                    } else if ag.blocked {
                        Span::styled(
                            "■ Blocked",
                            Style::new().fg(RED).add_modifier(Modifier::BOLD),
                        )
                    } else {
                        colored("● Allowed", ACCENT)
                    }),
                ])
            })
            .collect();
        let n = rows.len();
        if self.a_sel.selected().map_or(true, |s| s >= n) {
            self.a_sel.select(Some(0));
        }
        let t = Table::new(
            rows,
            [
                Constraint::Fill(2),
                Constraint::Length(9),
                Constraint::Length(5),
                Constraint::Length(6),
                Constraint::Length(9),
                Constraint::Length(10),
            ],
        )
        .header(
            Row::new(["agent", "via", "ops", "facts", "active", "access"])
                .style(Style::new().fg(DIM).add_modifier(Modifier::BOLD)),
        )
        .block(panel(&format!(
            "Connected agents · {n} known · Space blocks / allows"
        )))
        .row_highlight_style(Style::new().bg(SEL))
        .highlight_symbol("▶ ");
        f.render_stateful_widget(t, left, &mut self.a_sel);

        let [integ, trust] = Layout::vertical([
            Constraint::Length(2 + 2 * self.integ.len() as u16),
            Constraint::Min(0),
        ])
        .areas(right);
        let mut lines = vec![];
        for i in &self.integ {
            let (chip, c) = match (
                i["configured"] == true,
                i["installed"] == true,
                i["health"]["ok"].as_bool(),
            ) {
                (true, _, Some(false)) => ("Broken", RED),
                (true, _, _) => ("Connected", ACCENT),
                (false, true, _) => ("Installed · not connected", AMBER),
                _ => ("Not installed", DIM),
            };
            lines.push(Line::from(vec![
                Span::raw(format!(" {:<15}", i["name"].as_str().unwrap_or(""))),
                Span::styled(chip, Style::new().fg(c).add_modifier(Modifier::BOLD)),
            ]));
            let h = &i["health"];
            lines.push(Line::from(if h["ok"] == true {
                colored(
                    format!(
                        "   ✓ MCP handshake ok · {} tools · {} ms",
                        h["tools"].as_array().map(|a| a.len()).unwrap_or(0),
                        h["latency_ms"]
                    ),
                    ACCENT,
                )
            } else if h.get("error").and_then(|e| e.as_str()).is_some() && i["configured"] == true {
                colored(format!("   ✕ {}", h["error"].as_str().unwrap_or("")), RED)
            } else {
                dim(format!(
                    "   {}",
                    trunc(i["config"].as_str().unwrap_or(""), 60)
                ))
            }));
        }
        let title = if self.health_rx.is_some() {
            "Integrations · checking…".to_string()
        } else {
            "Integrations · h health check · c connect all".to_string()
        };
        f.render_widget(Paragraph::new(lines).block(panel(&title)), integ);
        let w = trust.width.saturating_sub(30) as usize;
        let lines: Vec<Line> = self
            .snap
            .sources
            .iter()
            .map(|s| {
                Line::from(vec![
                    Span::raw(format!(" {:<18}", trunc(&s.name, 18))),
                    colored(Self::bar(s.trust, 1.0, w), trust_color(s.trust)),
                    dim(format!(" {:.2}", s.trust)),
                ])
            })
            .collect();
        f.render_widget(
            Paragraph::new(lines).block(panel("Source trust · α+1 corroborated, β+2 refuted")),
            trust,
        );
    }

    fn draw_form(
        &self,
        f: &mut Frame,
        a: Rect,
        title: &str,
        labels: &[&str],
        inputs: &[Input],
        focus: usize,
    ) {
        let block = panel(title);
        let inner = block.inner(a);
        f.render_widget(block, a);
        let editing = self.mode == Mode::Form;
        let w = inner.width.saturating_sub(4) as usize;
        let mut lines = vec![];
        let mut cursor = None;
        for (i, (l, inp)) in labels.iter().zip(inputs).enumerate() {
            let active = editing && i == focus;
            lines.push(Line::from(Span::styled(
                format!(" {l}"),
                Style::new().fg(if active { ACCENT } else { DIM }),
            )));
            let (shown, cx) = inp.view(w);
            if active {
                cursor = Some((inner.x + 3 + cx, inner.y + lines.len() as u16));
            }
            lines.push(Line::from(vec![
                colored(if active { " › " } else { "   " }, ACCENT),
                if shown.is_empty() && !active {
                    dim("—")
                } else {
                    Span::styled(
                        shown,
                        if active {
                            Style::new().add_modifier(Modifier::BOLD)
                        } else {
                            Style::new()
                        },
                    )
                },
            ]));
        }
        let sug = if editing { self.suggestions() } else { vec![] };
        lines.push(Line::from(""));
        if !sug.is_empty() {
            lines.push(Line::from(vec![dim(" → "), colored(sug.join("  "), SKY)]));
        }
        if !editing {
            lines.push(Line::from(dim(" press Enter or i to edit")));
        }
        f.render_widget(Paragraph::new(lines), inner);
        if let Some(c) = cursor {
            f.set_cursor_position(c);
        }
    }

    fn draw_ask(&self, f: &mut Frame, a: Rect) {
        let [form, res] = Layout::horizontal([Constraint::Length(44), Constraint::Min(0)]).areas(a);
        self.draw_form(
            f,
            form,
            "Recall a belief",
            &ASK_LABELS,
            &self.ask,
            self.ask_focus,
        );
        let mut lines: Vec<Line> = vec![];
        match &self.ask_res {
            None => {
                lines.push(Line::from(dim(
                    "Ask what your agents believe about any entity, now or at any past date.",
                )));
                lines.push(Line::from(dim(
                    "Leave “As of” empty for now. Context narrows to one scope (prod, weekends …).",
                )));
            }
            Some(Err(e)) => lines.push(Line::from(colored(e.clone(), RED))),
            Some(Ok(r)) => {
                lines.push(Line::from(vec![
                    dim("slot "),
                    bold(r.slot.clone()),
                    dim(format!(
                        "   as of {}",
                        r.as_of.as_deref().map(d10).unwrap_or("now")
                    )),
                ]));
                lines.push(Line::from(""));
                if r.answers.is_empty() {
                    lines.push(Line::from(colored(
                        "Nothing is believed about this slot.",
                        AMBER,
                    )));
                }
                for an in &r.answers {
                    lines.push(Line::from(Span::styled(
                        format!("  {}", an.fact.value),
                        Style::new()
                            .fg(status_color(&an.fact.status))
                            .add_modifier(Modifier::BOLD),
                    )));
                    lines.push(Line::from(dim(format!(
                        "  #{} · confidence {:.2} (effective {:.2}) · source {} · context {} · since {}",
                        an.fact.id,
                        an.fact.confidence,
                        an.effective_confidence,
                        an.fact.source,
                        an.fact.context,
                        d10(&an.fact.valid_from)
                    ))));
                }
                for w in &r.warnings {
                    lines.push(Line::from(colored(format!("  ⚠ {w}"), AMBER)));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(bold("History in valid time")));
                for h in &r.history {
                    lines.push(Line::from(vec![
                        dim(format!(
                            "  {} → {:<10} ",
                            d10(&h.valid_from),
                            h.valid_to.as_deref().map(d10).unwrap_or("now")
                        )),
                        Span::styled(
                            format!("{:<24}", trunc(&h.value, 24)),
                            Style::new().fg(status_color(&h.status)),
                        ),
                        dim(format!(" {} · {} · #{}", h.status, h.source, h.id)),
                    ]));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(bold("What an agent receives over MCP")));
                for l in query::render_recall(r, true).lines() {
                    lines.push(Line::from(dim(format!("  {l}"))));
                }
            }
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel("Answer")),
            res,
        );
    }

    fn draw_teach(&self, f: &mut Frame, a: Rect) {
        let [form, res] = Layout::horizontal([Constraint::Length(44), Constraint::Min(0)]).areas(a);
        self.draw_form(
            f,
            form,
            "Teach a fact",
            &TEACH_LABELS,
            &self.teach,
            self.teach_focus,
        );
        let mut lines: Vec<Line> = vec![];
        match &self.preview {
            None => {
                lines.push(Line::from(dim("Fill entity, attribute and value: the verdict appears here before anything is stored.")));
            }
            Some(Err(e)) => lines.push(Line::from(colored(e.clone(), RED))),
            Some(Ok(o)) => {
                let v = o.verdict.as_str();
                lines.push(Line::from(vec![
                    dim("If stored now:  "),
                    Span::styled(
                        format!(" {v} "),
                        Style::new()
                            .fg(Color::Black)
                            .bg(verdict_color(v))
                            .add_modifier(Modifier::BOLD),
                    ),
                    dim(format!("  {} = {}", o.slot, o.value)),
                ]));
                lines.push(Line::from(""));
                lines.push(Line::from(vec![dim("Why  "), Span::raw(o.reason.clone())]));
                lines.push(Line::from(dim(format!("Source trust {:.2}", o.trust))));
                lines.push(Line::from(""));
                if let Some(s) = o.superseded {
                    lines.push(Line::from(colored(
                        format!("  ↳ moves #{s} to history"),
                        TEAL,
                    )));
                }
                if !o.cascaded_stale.is_empty() {
                    lines.push(Line::from(colored(
                        format!(
                            "  ↳ marks stale (dependency cascade): {}",
                            ids(&o.cascaded_stale)
                        ),
                        ORANGE,
                    )));
                }
                if !o.rejected.is_empty() {
                    lines.push(Line::from(colored(
                        format!("  ↳ refutes held claims: {}", ids(&o.rejected)),
                        RED,
                    )));
                }
                if !o.promoted.is_empty() {
                    lines.push(Line::from(colored(
                        format!("  ↳ promotes held claims: {}", ids(&o.promoted)),
                        CYAN,
                    )));
                }
                lines.push(Line::from(""));
                lines.push(Line::from(dim(format!(
                    "Enter stores it as agent '{}'. Nothing is written until then.",
                    self.agent
                ))));
            }
        }
        if let Some(o) = &self.stored {
            lines.push(Line::from(""));
            lines.push(Line::from(vec![
                colored("Last stored  ", ACCENT),
                bold(format!("#{} {} ", o.fact_id, o.verdict.as_str())),
                dim(format!("{} = {}", o.slot, o.value)),
            ]));
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .block(panel("Live verdict preview")),
            res,
        );
    }

    fn draw_inspect(&self, f: &mut Frame, area: Rect) {
        let Some(ins) = &self.inspect else { return };
        let a = centered(area, 86, 88);
        f.render_widget(Clear, a);
        let w = &ins.why;
        let fx = &w["fact"];
        let s = |v: &Value| v.as_str().unwrap_or("").to_string();
        let status = s(&fx["status"]);
        let mut lines = vec![
            Line::from(Span::styled(
                s(&fx["value"]),
                Style::new()
                    .fg(status_color(&status))
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(dim(format!(
                "{}.{}@{}",
                s(&fx["subject"]),
                s(&fx["attribute"]),
                s(&fx["context"])
            ))),
            Line::from(""),
            Line::from(vec![
                Span::styled(
                    format!(" {status} "),
                    Style::new()
                        .fg(Color::Black)
                        .bg(status_color(&status))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw("  "),
                Span::styled(
                    s(&fx["verdict"]),
                    Style::new()
                        .fg(verdict_color(&s(&fx["verdict"])))
                        .add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![dim("Why  "), Span::raw(s(&fx["reason"]))]),
        ];
        if let Some(n) = fx["note"].as_str() {
            lines.push(Line::from(vec![
                dim("Note "),
                colored(n.to_string(), ORANGE),
            ]));
        }
        lines.push(Line::from(""));
        let kv = |k: &str, v: String| Line::from(vec![dim(format!("{k:<16}")), Span::raw(v)]);
        lines.push(kv(
            "source",
            format!(
                "{} (learned trust {:.2})",
                s(&fx["source"]),
                w["source"]["trust"]
                    .as_f64()
                    .unwrap_or(fx["trust"].as_f64().unwrap_or(0.0))
            ),
        ));
        lines.push(kv(
            "written by",
            format!("{} via {}", s(&fx["agent"]), s(&fx["channel"])),
        ));
        lines.push(kv(
            "confidence",
            format!(
                "{:.2} (effective {:.2})",
                fx["confidence"].as_f64().unwrap_or(0.0),
                w["effective_confidence"].as_f64().unwrap_or(0.0)
            ),
        ));
        lines.push(kv("corroborations", fx["corroborations"].to_string()));
        lines.push(kv(
            "valid",
            format!(
                "{} → {}",
                s(&fx["valid_from"]),
                fx["valid_to"].as_str().unwrap_or("now")
            ),
        ));
        lines.push(kv("recorded", s(&fx["recorded_at"])));
        lines.push(kv("last verified", s(&fx["last_verified"])));
        if let Some(p) = fx["pii"].as_str() {
            lines.push(Line::from(vec![
                dim(format!("{:<16}", "PII (Parda)")),
                colored(p.to_string(), SKY),
                dim(" · agents receive "),
                Span::raw(s(&fx["redacted"])),
            ]));
        }
        if w["needs_reverification"] == true {
            lines.push(Line::from(colored("⚠ needs re-verification", ORANGE)));
        }
        let section = |lines: &mut Vec<Line>, t: &str| {
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                t.to_uppercase(),
                Style::new().fg(DIM).add_modifier(Modifier::BOLD),
            )));
        };
        if let Some(d) = w["depends_on"].as_array().filter(|d| !d.is_empty()) {
            section(&mut lines, "Depends on");
            for x in d {
                let cur = x["current"]
                    .as_array()
                    .map(|c| {
                        c.iter()
                            .map(|f| s(&f["value"]))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                lines.push(Line::from(vec![
                    colored(format!("  {}", s(&x["slot"])), ORANGE),
                    dim(" = "),
                    Span::raw(cur),
                ]));
            }
        }
        if let Some(d) = w["dependents"].as_array().filter(|d| !d.is_empty()) {
            section(&mut lines, "Dependents");
            for x in d {
                lines.push(Line::from(vec![
                    dim(format!("  #{} ", x["id"])),
                    Span::raw(format!(
                        "{}.{}@{} = {}",
                        s(&x["subject"]),
                        s(&x["attribute"]),
                        s(&x["context"]),
                        s(&x["value"])
                    )),
                    dim(format!("  {}", s(&x["status"]))),
                ]));
            }
        }
        if let Some(l) = w["lineage"].as_array() {
            section(&mut lines, "Lineage in valid time");
            for x in l {
                let me = x["id"].as_i64() == Some(ins.id);
                let st = s(&x["status"]);
                lines.push(Line::from(vec![
                    colored(if me { "  ▶ " } else { "    " }, ACCENT),
                    dim(format!(
                        "#{:<4} {} → {:<10} ",
                        x["id"],
                        d10(&s(&x["valid_from"])),
                        x["valid_to"].as_str().map(d10).unwrap_or("now")
                    )),
                    Span::styled(
                        format!("{:<20}", trunc(&s(&x["value"]), 20)),
                        Style::new().fg(status_color(&st)),
                    ),
                    dim(format!(
                        " {st} · {} · ← {}",
                        s(&x["verdict"]),
                        s(&x["source"])
                    )),
                ]));
            }
        }
        if let Some(ev) = w["events"].as_array() {
            section(&mut lines, "Audit trail");
            for e in ev {
                lines.push(Line::from(vec![
                    dim(format!(
                        "  {} ",
                        s(&e["ts"]).replace('T', " ").trim_end_matches('Z')
                    )),
                    colored(format!("{} ", s(&e["agent"])), SKY),
                    Span::raw(format!("{} ", s(&e["action"]))),
                    Span::styled(
                        e["verdict"].as_str().unwrap_or("").to_string(),
                        Style::new().fg(verdict_color(e["verdict"].as_str().unwrap_or(""))),
                    ),
                    dim(format!(" {}", e["reason"].as_str().unwrap_or(""))),
                ]));
            }
        }
        let acts = match status.as_str() {
            "quarantined" => "a accept · x reject · u update · Esc close",
            "stale" => "a re-verify · u update · Esc close",
            _ => "u update value · ↑↓ scroll · Esc close",
        };
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((ins.scroll, 0))
                .block(panel(&format!("Fact #{} · {acts}", ins.id))),
            a,
        );
    }

    fn draw_help(&self, f: &mut Frame, area: Rect) {
        let a = centered(area, 70, 80);
        f.render_widget(Clear, a);
        let k = |key: &str, what: &str| {
            Line::from(vec![
                colored(format!("  {key:<14}"), ACCENT),
                Span::raw(what.to_string()),
            ])
        };
        let lines = vec![
            Line::from(bold("Everywhere")),
            k(
                "1 … 9",
                "Overview · Facts · Graph · Timeline · Privacy · Conflicts · Agents · Ask · Teach",
            ),
            k("Tab / Shift+Tab", "next / previous view"),
            k(
                "/",
                "search entities, values, sources, agents (#id jumps to a fact)",
            ),
            k(
                "[ ]  t  n",
                "time travel: step back / forward, type a date, back to now",
            ),
            k(
                "Enter",
                "inspect the selected fact: why, lineage, dependencies, audit",
            ),
            k(
                "R",
                "reload now (it also refreshes live when any agent writes)",
            ),
            k("? / q", "this help / quit"),
            Line::from(""),
            Line::from(bold("Facts")),
            k(
                "s c o r e",
                "status filter · context · sort · reverse · export CSV",
            ),
            Line::from(bold("Graph")),
            k("h a c", "show history · show agents · context"),
            Line::from(bold("Timeline")),
            k("a v", "filter by agent · by action"),
            Line::from(bold("Privacy")),
            k("s", "test the Parda shield on any text (nothing is stored)"),
            Line::from(bold("Conflicts and inspector")),
            k(
                "a x u",
                "accept or re-verify · reject (lowers the source's trust) · update value",
            ),
            Line::from(bold("Agents")),
            k(
                "Space h c",
                "block / allow · live MCP health check · connect all installed agents",
            ),
            Line::from(bold("Ask and Teach")),
            k("↑↓ Tab →", "move between fields · complete a suggestion"),
            k("Enter Esc", "recall or store · leave the form"),
        ];
        f.render_widget(
            Paragraph::new(lines).block(panel("Keys · any key closes")),
            a,
        );
    }
}

fn ids(v: &[i64]) -> String {
    v.iter()
        .map(|i| format!("#{i}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_alignment_marks_only_the_detected_spans() {
        let p = align_redaction("mail ravi@x.com or 98765", "mail [EMAIL_1] or [PHONE_2]");
        assert_eq!(
            p,
            vec![
                ("mail ".into(), None),
                ("ravi@x.com".into(), Some("EMAIL".into())),
                (" or ".into(), None),
                ("98765".into(), Some("PHONE".into())),
            ]
        );
        assert_eq!(align_redaction("abc", "zzz"), vec![("abc".into(), None)]);
        assert_eq!(tag_kind("CREDIT_CARD_12").as_deref(), Some("CREDIT_CARD"));
        assert_eq!(tag_kind("not a tag"), None);
    }

    #[test]
    fn input_edits_unicode_safely() {
        let mut i = Input::default();
        for c in "héllo".chars() {
            i.key(KeyEvent::from(KeyCode::Char(c)));
        }
        i.key(KeyEvent::from(KeyCode::Left));
        i.key(KeyEvent::from(KeyCode::Backspace));
        assert_eq!(i.value, "hélo");
        i.key(KeyEvent::from(KeyCode::Home));
        i.key(KeyEvent::from(KeyCode::Delete));
        assert_eq!(i.value, "élo");
        let (shown, cx) = i.view(2);
        assert_eq!((shown.as_str(), cx), ("él", 0));
    }
}
