//! The terminal console, driven headlessly: every view renders real data, and every
//! control (filters, search, time travel, inspector, review, block, recall, teach,
//! privacy, live refresh) does what the web console does, against the same database.

use memorymesh::tui::{App, Tab};
use memorymesh::{db, demo, engine};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn seeded() -> rusqlite::Connection {
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    let c = db::open_memory().unwrap();
    demo::run_demo(&c, true).unwrap();
    c
}

fn app() -> App {
    App::new(seeded(), "tui").unwrap()
}

fn key(a: &mut App, code: KeyCode) -> bool {
    a.on_key(KeyEvent::from(code))
}

fn typ(a: &mut App, s: &str) {
    for ch in s.chars() {
        key(a, KeyCode::Char(ch));
    }
}

fn screen(a: &mut App) -> String {
    a.render_text(170, 50)
}

/// The `N` in the facts panel title `Facts · N shown of M`.
fn shown(s: &str) -> usize {
    let i = s.find(" shown of ").expect("facts title");
    s[..i].rsplit(' ').next().unwrap().parse().expect("count")
}

fn current(c: &rusqlite::Connection, slot: (&str, &str, &str)) -> Vec<String> {
    db::facts_where(
        c,
        "subject=?1 AND attribute=?2 AND context=?3 AND status='current'",
        &[&slot.0, &slot.1, &slot.2],
    )
    .unwrap()
    .into_iter()
    .map(|f| f.value)
    .collect()
}

#[test]
fn every_view_renders_real_data_at_any_size() {
    let mut a = app();
    let expect: [(char, Tab, &[&str]); 9] = [
        (
            '1',
            Tab::Overview,
            &[
                "Believed facts",
                "Verdict mix",
                "Source trust",
                "Latest decisions",
                "Needs attention",
                "QUARANTINE",
            ],
        ),
        (
            '2',
            Tab::Facts,
            &[
                "Facts · 20 shown of 20",
                "server_a.os",
                "windows-xp",
                "quarantined",
            ],
        ),
        (
            '3',
            Tab::Graph,
            &[
                "Memory graph",
                "◆ server_a",
                "python_version",
                "3.12.4",
                "depends on server_a.python_version@prod",
            ],
        ),
        (
            '4',
            Tab::Timeline,
            &["Timeline ·", "remember", "REPLACE", "ops-bot"],
        ),
        (
            '5',
            Tab::Privacy,
            &["Privacy", "Test the shield", "Detected in memory"],
        ),
        (
            '6',
            Tab::Conflicts,
            &[
                "Conflicts · 1 open",
                "HELD",
                "windows-xp",
                "current belief",
                "ubuntu-22.04",
                "slack-scraper",
            ],
        ),
        (
            '7',
            Tab::Agents,
            &[
                "Connected agents",
                "ops-bot",
                "Allowed",
                "Integrations",
                "Claude Code",
            ],
        ),
        ('8', Tab::Ask, &["Recall a belief", "Entity", "As of"]),
        (
            '9',
            Tab::Teach,
            &["Teach a fact", "Live verdict preview", "Depends on"],
        ),
    ];
    for (k, tab, words) in expect {
        key(&mut a, KeyCode::Esc);
        key(&mut a, KeyCode::Char(k));
        assert_eq!(a.tab, tab);
        let s = screen(&mut a);
        for w in words {
            assert!(s.contains(w), "{tab:?} view is missing {w:?}:\n{s}");
        }
        // small and tiny terminals must not panic
        a.render_text(80, 24);
        a.render_text(30, 8);
    }
    key(&mut a, KeyCode::Esc);
    key(&mut a, KeyCode::Char('?'));
    assert!(screen(&mut a).contains("Keys · any key closes"));
    key(&mut a, KeyCode::Char('x'));
    assert!(!screen(&mut a).contains("Keys · any key closes"));
    assert!(key(&mut a, KeyCode::Char('q')), "q quits");
}

#[test]
fn facts_filters_search_sort_and_time_travel() {
    let mut a = app();
    key(&mut a, KeyCode::Char('2'));
    assert_eq!(shown(&screen(&mut a)), 20);
    key(&mut a, KeyCode::Char('s')); // current
    let s = screen(&mut a);
    assert!(s.contains("status current"));
    assert!(
        !s.contains("windows-xp"),
        "quarantined claim hidden from the current filter"
    );
    key(&mut a, KeyCode::Char('s')); // quarantined
    let s = screen(&mut a);
    assert_eq!(shown(&s), 1);
    assert!(s.contains("windows-xp"));
    for _ in 0..5 {
        key(&mut a, KeyCode::Char('s'));
    }
    assert_eq!(
        shown(&screen(&mut a)),
        20,
        "status filter cycles back to all"
    );

    key(&mut a, KeyCode::Char('/'));
    typ(&mut a, "python");
    key(&mut a, KeyCode::Enter);
    let s = screen(&mut a);
    assert_eq!(shown(&s), 6);
    assert!(s.contains("/python"));
    key(&mut a, KeyCode::Char('/'));
    key(&mut a, KeyCode::Esc);
    assert_eq!(shown(&screen(&mut a)), 20, "Esc clears the search");

    // time travel: step back to the earliest instant
    for _ in 0..30 {
        key(&mut a, KeyCode::Char('['));
    }
    let s = screen(&mut a);
    assert!(s.contains("as of 2025-11-01"), "{s}");
    assert_eq!(shown(&s), 1, "only python 3.9 existed on 2025-11-01");
    // type a date
    key(&mut a, KeyCode::Char('t'));
    for _ in 0..12 {
        key(&mut a, KeyCode::Backspace);
    }
    typ(&mut a, "2026-02-15");
    key(&mut a, KeyCode::Enter);
    let s = screen(&mut a);
    assert!(s.contains("as of 2026-02-15"), "{s}");
    assert!(s.contains("3.10") && !s.contains("3.12.4"), "{s}");
    // back to now
    key(&mut a, KeyCode::Char('n'));
    assert!(screen(&mut a).contains("as of now"));

    key(&mut a, KeyCode::Char('o')); // sort by slot
    key(&mut a, KeyCode::Char('r'));
    assert!(screen(&mut a).contains("sort slot ↑"));
}

#[test]
fn inspector_explains_a_fact_and_reject_lowers_trust() {
    let mut a = app();
    key(&mut a, KeyCode::Char('6'));
    key(&mut a, KeyCode::Enter);
    let s = screen(&mut a);
    for w in [
        "Fact #12",
        "a accept · x reject",
        "LINEAGE IN VALID TIME",
        "AUDIT TRAIL",
        "slack-scraper",
        "ubuntu-22.04",
    ] {
        assert!(s.contains(w), "inspector missing {w:?}:\n{s}");
    }
    let before = db::source_trust(a.conn(), "slack-scraper", None).unwrap();
    key(&mut a, KeyCode::Char('x'));
    assert!(
        a.message().unwrap().contains("#12 rejected"),
        "{:?}",
        a.message()
    );
    let f = db::fact(a.conn(), 12).unwrap().unwrap();
    assert_eq!(f.status, "rejected");
    assert!(db::source_trust(a.conn(), "slack-scraper", None).unwrap() < before);
    key(&mut a, KeyCode::Esc);
    assert!(screen(&mut a).contains("No open conflicts"));
}

#[test]
fn accepting_a_held_claim_makes_it_the_belief() {
    let mut a = app();
    key(&mut a, KeyCode::Char('6'));
    key(&mut a, KeyCode::Char('a'));
    assert!(
        a.message().unwrap().contains("#12 accepted"),
        "{:?}",
        a.message()
    );
    assert_eq!(
        current(a.conn(), ("server_a", "os", "prod")),
        vec!["windows-xp"]
    );
    let events: i64 = a
        .conn()
        .query_row("SELECT COUNT(*) FROM events WHERE agent='tui'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert!(events > 0, "the review is attributed to the tui agent");
}

#[test]
fn teach_previews_without_writing_then_stores_and_cascades() {
    let mut a = app();
    key(&mut a, KeyCode::Char('9'));
    typ(&mut a, "server_a");
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "python_version");
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "3.13");
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "prod");
    // an unknown source cannot overturn a trusted belief: it would be held for review
    let s = screen(&mut a);
    assert!(s.contains("QUARANTINE"), "{s}");
    key(&mut a, KeyCode::Tab);
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "ops-team");
    let s = screen(&mut a);
    assert!(s.contains("If stored now") && s.contains("REPLACE"), "{s}");
    assert!(s.contains("moves #8 to history"), "{s}");
    assert!(s.contains("marks stale"), "{s}");
    assert_eq!(
        current(a.conn(), ("server_a", "python_version", "prod")),
        vec!["3.12.4"],
        "preview wrote nothing"
    );
    key(&mut a, KeyCode::Enter);
    assert!(
        a.message().unwrap().starts_with("Stored #"),
        "{:?}",
        a.message()
    );
    assert_eq!(
        current(a.conn(), ("server_a", "python_version", "prod")),
        vec!["3.13"]
    );
    let stale = db::facts_where(a.conn(), "subject='lib_x' AND status='stale'", &[]).unwrap();
    assert_eq!(stale.len(), 1, "dependent fact cascaded to stale");
    // the stale fact shows in Conflicts and can be re-verified there
    key(&mut a, KeyCode::Esc);
    key(&mut a, KeyCode::Char('6'));
    let s = screen(&mut a);
    assert!(s.contains("STALE") && s.contains("lib_x"), "{s}");
    for _ in 0..3 {
        key(&mut a, KeyCode::Down);
    }
    key(&mut a, KeyCode::Char('a'));
    assert!(
        db::facts_where(a.conn(), "subject='lib_x' AND status='stale'", &[])
            .unwrap()
            .is_empty(),
        "re-verified: {:?}",
        a.message()
    );
}

#[test]
fn ask_recalls_now_in_the_past_and_shows_what_agents_receive() {
    let mut a = app();
    key(&mut a, KeyCode::Char('8'));
    typ(&mut a, "serv");
    assert!(screen(&mut a).contains("server_a"), "suggestions offered");
    key(&mut a, KeyCode::Right); // complete the suggestion
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "python_version");
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "prod");
    key(&mut a, KeyCode::Enter);
    let s = screen(&mut a);
    assert!(
        s.contains("3.12.4")
            && s.contains("History in valid time")
            && s.contains("What an agent receives over MCP"),
        "{s}"
    );
    key(&mut a, KeyCode::Tab);
    typ(&mut a, "2026-02-01");
    key(&mut a, KeyCode::Enter);
    let s = screen(&mut a);
    assert!(s.contains("as of 2026-02-01"), "{s}");
    assert!(
        s.lines()
            .any(|l| l.contains("  3.10 ") || l.trim_end().ends_with("  3.10")),
        "python was 3.10 on 2026-02-01:\n{s}"
    );
}

#[test]
fn agents_are_blocked_and_allowed_from_the_terminal() {
    let mut a = app();
    key(&mut a, KeyCode::Char('7'));
    key(&mut a, KeyCode::Char(' '));
    let name: String = a
        .conn()
        .query_row("SELECT name FROM agents WHERE blocked=1", [], |r| r.get(0))
        .expect("one agent blocked");
    assert!(screen(&mut a).contains("Blocked"));
    let claim = engine::Claim {
        subject: "x".into(),
        attribute: "y".into(),
        value: "z".into(),
        ..Default::default()
    };
    let err = engine::remember(a.conn(), &claim, &name, "mcp").unwrap_err();
    assert!(err.to_string().contains("blocked"));
    key(&mut a, KeyCode::Char(' '));
    assert!(!db::is_blocked(a.conn(), &name).unwrap());
    assert!(engine::remember(a.conn(), &claim, &name, "mcp").is_ok());
}

#[test]
fn privacy_view_marks_detected_spans_and_shows_what_agents_get() {
    let c = seeded();
    c.execute(
        "UPDATE facts SET pii='EMAIL', redacted='[EMAIL_1]' WHERE subject='user_ravi' AND attribute='email'",
        [],
    )
    .unwrap();
    let mut a = App::new(c, "tui").unwrap();
    key(&mut a, KeyCode::Char('5'));
    let s = screen(&mut a);
    for w in [
        "ravi.kumar@gmail.com",
        "[EMAIL_1]",
        "EMAIL 1",
        "user_ravi.email",
    ] {
        assert!(s.contains(w), "privacy view missing {w:?}:\n{s}");
    }
    key(&mut a, KeyCode::Char('2'));
    assert!(
        screen(&mut a).contains("⛨ ravi.kumar@gmail.com"),
        "PII marker in the facts table"
    );
}

#[test]
fn global_search_jumps_to_a_fact_by_id_and_ctrl_c_quits() {
    let mut a = app();
    key(&mut a, KeyCode::Char('/'));
    assert_eq!(a.tab, Tab::Facts);
    typ(&mut a, "#12");
    key(&mut a, KeyCode::Enter);
    assert_eq!(shown(&screen(&mut a)), 1);
    key(&mut a, KeyCode::Enter);
    assert!(screen(&mut a).contains("Fact #12"));
    assert!(!a.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE)));
    assert!(
        a.on_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        "Ctrl+C quits"
    );
}

#[test]
fn live_refresh_shows_writes_from_other_agents() {
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    let dir = std::env::temp_dir().join(format!("mm-tui-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.db");
    let mut a = App::new(db::open_at(&path).unwrap(), "tui").unwrap();
    key(&mut a, KeyCode::Char('2'));
    assert_eq!(shown(&screen(&mut a)), 0);
    let other = db::open_at(&path).unwrap();
    let claim = engine::Claim {
        subject: "deploy".into(),
        attribute: "region".into(),
        value: "ap-south-1".into(),
        ..Default::default()
    };
    engine::remember(&other, &claim, "codex", "mcp").unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1600));
    a.tick();
    let s = screen(&mut a);
    assert!(s.contains("ap-south-1") && s.contains("codex"), "{s}");
    let _ = std::fs::remove_dir_all(dir);
}
