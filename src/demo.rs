//! Scripted demo with intentionally conflicting information + benchmark vs naive memory.

use crate::db::{self, Res};
use crate::engine::{self, Claim, Verdict};
use crate::query;
use std::time::Instant;

/// One scripted scenario step.
pub struct Step {
    /// Agent performing the step.
    pub agent: &'static str,
    /// Channel it uses.
    pub channel: &'static str,
    /// What happens, in plain words.
    pub story: &'static str,
    /// The claim sent to the engine.
    pub claim: Claim,
}

#[allow(clippy::too_many_arguments)]
fn c(s: &str, a: &str, v: &str, ctx: &str, at: &str, src: &str, trust: f64) -> Claim {
    Claim {
        subject: s.into(),
        attribute: a.into(),
        value: v.into(),
        context: Some(ctx.into()),
        valid_from: Some(at.into()),
        source: Some(src.into()),
        trust: Some(trust),
        ..Default::default()
    }
}

/// The scripted scenario: DevOps + personal-assistant memories with every kind of conflict.
pub fn scenario() -> Vec<Step> {
    let mut lib = c(
        "lib_x",
        "compatible_with_server_a",
        "true",
        "prod",
        "2026-01-20",
        "ci-pipeline",
        0.85,
    );
    lib.depends_on = vec!["server_a.python_version@prod".into()];
    let mut lib2 = c(
        "lib_x",
        "compatible_with_server_a",
        "true",
        "prod",
        "2026-03-27",
        "ci-pipeline",
        0.85,
    );
    lib2.depends_on = vec!["server_a.python_version@prod".into()];
    let mut np = c(
        "server_a",
        "installed_packages",
        "numpy",
        "prod",
        "2026-01-10",
        "ops-team",
        0.9,
    );
    np.multi = true;
    let mut pd = c(
        "server_a",
        "installed_packages",
        "pandas",
        "prod",
        "2026-02-02",
        "ops-team",
        0.9,
    );
    pd.multi = true;
    let mut cpu = c(
        "server_a",
        "cpu_load",
        "87%",
        "prod",
        "2026-03-01",
        "monitoring",
        0.95,
    );
    cpu.half_life_days = Some(1.0);
    let s = |agent, channel, story, claim| Step {
        agent,
        channel,
        story,
        claim,
    };
    vec![
        s(
            "ops-bot",
            "cli",
            "Ops records Server A's Python version",
            c(
                "Server A",
                "python_version",
                "3.10",
                "prod",
                "2026-01-10",
                "ops-team",
                0.9,
            ),
        ),
        s(
            "ops-bot",
            "cli",
            "Ops records the OS",
            c(
                "server_a",
                "os",
                "ubuntu-22.04",
                "prod",
                "2026-01-10",
                "ops-team",
                0.9,
            ),
        ),
        s(
            "wiki-sync",
            "mcp",
            "Wiki says the same thing (independent source)",
            c(
                "server_a",
                "python_version",
                "3.10",
                "prod",
                "2026-01-15",
                "wiki",
                0.7,
            ),
        ),
        s(
            "claude-code",
            "mcp",
            "CI learns lib_x works on Server A (depends on its Python version)",
            lib,
        ),
        s("ops-bot", "cli", "Numpy installed", np),
        s(
            "ops-bot",
            "cli",
            "Pandas installed (multi-valued attribute)",
            pd,
        ),
        s(
            "ops-bot",
            "cli",
            "Server A migrated to Python 3.12",
            c(
                "server_a",
                "python_version",
                "3.12",
                "prod",
                "2026-03-04",
                "ops-team",
                0.9,
            ),
        ),
        s(
            "ci-agent",
            "mcp",
            "Staging runs 3.11 (different context)",
            c(
                "server_a",
                "python_version",
                "3.11",
                "staging",
                "2026-03-05",
                "ci-pipeline",
                0.85,
            ),
        ),
        s(
            "ops-bot",
            "cli",
            "Patch release 3.12.4",
            c(
                "server_a",
                "python_version",
                "3.12.4",
                "prod",
                "2026-03-20",
                "ops-team",
                0.9,
            ),
        ),
        s(
            "wiki-sync",
            "mcp",
            "Late info: in Nov 2025 it ran 3.9",
            c(
                "server_a",
                "python_version",
                "3.9",
                "prod",
                "2025-11-01",
                "wiki",
                0.7,
            ),
        ),
        s(
            "slack-ingest",
            "http",
            "Random Slack message claims Python 2.7",
            c(
                "server_a",
                "python_version",
                "2.7",
                "prod",
                "2026-03-25",
                "slack-scraper",
                0.3,
            ),
        ),
        s(
            "wiki-sync",
            "mcp",
            "Wiki confirms 3.12.4 -> Slack claim refuted",
            c(
                "server_a",
                "python_version",
                "3.12.4",
                "prod",
                "2026-03-26",
                "wiki",
                0.7,
            ),
        ),
        s("claude-code", "mcp", "CI re-verifies lib_x on 3.12.4", lib2),
        s(
            "monitoring",
            "http",
            "CPU load sample (volatile: 1-day half-life)",
            cpu,
        ),
        s(
            "slack-ingest",
            "http",
            "Slack claims Server A runs Windows XP",
            c(
                "server_a",
                "os",
                "windows-xp",
                "prod",
                "2026-04-10",
                "slack-scraper",
                0.3,
            ),
        ),
        s(
            "hr-system",
            "http",
            "HR: Server B owned by Bob",
            c(
                "server_b",
                "owner",
                "bob",
                "global",
                "2026-01-01",
                "hr-system",
                0.9,
            ),
        ),
        s(
            "slack-ingest",
            "http",
            "Rumor: Alice owns Server B now",
            c(
                "server_b",
                "owner",
                "alice",
                "global",
                "2026-04-01",
                "rumor-bot",
                0.3,
            ),
        ),
        s(
            "email-agent",
            "mcp",
            "Email from Alice confirms ownership (independent)",
            c(
                "server_b",
                "owner",
                "alice",
                "global",
                "2026-04-02",
                "email",
                0.4,
            ),
        ),
        s(
            "assistant",
            "mcp",
            "Personal assistant: Ravi lives in Bangalore",
            c(
                "user_ravi",
                "city",
                "bangalore",
                "global",
                "2026-01-01",
                "chat",
                0.8,
            ),
        ),
        s(
            "assistant",
            "mcp",
            "Ravi moved to Hyderabad",
            c(
                "user_ravi",
                "city",
                "hyderabad",
                "global",
                "2026-06-01",
                "chat",
                0.8,
            ),
        ),
        s(
            "assistant",
            "mcp",
            "Ravi is vegetarian on weekdays",
            c(
                "user_ravi",
                "diet",
                "vegetarian",
                "weekdays",
                "2026-02-01",
                "chat",
                0.8,
            ),
        ),
        s(
            "assistant",
            "mcp",
            "...but eats chicken on weekends (context, not conflict)",
            c(
                "user_ravi",
                "diet",
                "eats chicken",
                "weekends",
                "2026-02-01",
                "chat",
                0.8,
            ),
        ),
        s(
            "assistant",
            "mcp",
            "Ravi's email (PII -> shielded by Parda)",
            c(
                "user_ravi",
                "email",
                "ravi.kumar@gmail.com",
                "global",
                "2026-02-01",
                "chat",
                0.8,
            ),
        ),
    ]
}

/// ANSI colour for a verdict label.
pub fn color(v: &str) -> &'static str {
    match v {
        "NEW" => "\x1b[32m",
        "DUPLICATE" => "\x1b[36m",
        "MODIFY" => "\x1b[34m",
        "REPLACE" => "\x1b[35m",
        "COEXIST" => "\x1b[96m",
        "BACKFILL" => "\x1b[90m",
        "QUARANTINE" => "\x1b[33m",
        _ => "\x1b[31m",
    }
}

/// Pretty-print an ingest outcome (verdict, reason, side effects).
pub fn print_outcome(o: &engine::Outcome) {
    println!(
        "  {}{:<10}\x1b[0m #{:<3} {} = '{}'\n             {}",
        color(o.verdict.as_str()),
        o.verdict.as_str(),
        o.fact_id,
        o.slot,
        o.value,
        o.reason
    );
    if let Some(s) = o.superseded {
        println!("             \x1b[90m#{s} -> historical (kept, valid_to set)\x1b[0m");
    }
    for id in &o.cascaded_stale {
        println!("             \x1b[31mCASCADE\x1b[0m #{id} marked STALE (depends on this slot)");
    }
    for id in &o.rejected {
        println!("             \x1b[31mREJECT\x1b[0m  #{id} quarantined claim refuted, its source loses trust");
    }
    for id in &o.promoted {
        println!("             \x1b[35mPROMOTE\x1b[0m #{id} quarantined claim corroborated");
    }
}

/// Feed the scenario into `conn`; returns the verdicts in order.
pub fn run_demo(conn: &rusqlite::Connection, quiet: bool) -> Res<Vec<Verdict>> {
    let mut seen = vec![];
    for (i, st) in scenario().into_iter().enumerate() {
        let o = engine::remember(conn, &st.claim, st.agent, st.channel)?;
        if !quiet {
            println!(
                "\x1b[1m[{:>2}] {}\x1b[0m  \x1b[90m(agent {} via {})\x1b[0m",
                i + 1,
                st.story,
                st.agent,
                st.channel
            );
            print_outcome(&o);
        }
        seen.push(o.verdict);
    }
    Ok(seen)
}

struct Q {
    s: &'static str,
    a: &'static str,
    ctx: &'static str,
    as_of: Option<&'static str>,
    expect: &'static str,
    kind: &'static str,
}

fn questions() -> Vec<Q> {
    let q = |s, a, ctx, as_of, expect, kind| Q {
        s,
        a,
        ctx,
        as_of,
        expect,
        kind,
    };
    vec![
        q(
            "server_a",
            "python_version",
            "prod",
            None,
            "3.12.4",
            "update+refinement",
        ),
        q(
            "server_a",
            "python_version",
            "staging",
            None,
            "3.11",
            "context",
        ),
        q(
            "server_a",
            "python_version",
            "prod",
            Some("2026-02-01"),
            "3.10",
            "temporal",
        ),
        q(
            "server_a",
            "python_version",
            "prod",
            Some("2026-03-10"),
            "3.12",
            "temporal",
        ),
        q(
            "server_a",
            "python_version",
            "prod",
            Some("2025-12-01"),
            "3.9",
            "late backfill",
        ),
        q(
            "server_a",
            "os",
            "prod",
            None,
            "ubuntu-22.04",
            "unreliable source",
        ),
        q(
            "server_b",
            "owner",
            "global",
            None,
            "alice",
            "corroboration",
        ),
        q("user_ravi", "city", "global", None, "hyderabad", "update"),
        q(
            "user_ravi",
            "diet",
            "weekdays",
            None,
            "vegetarian",
            "context",
        ),
        q(
            "user_ravi",
            "diet",
            "weekends",
            None,
            "eats chicken",
            "context",
        ),
    ]
}

/// Accuracy vs. naive memories on the scenario, then throughput/latency on `scale` synthetic claims.
pub fn bench(scale: usize) -> Res<()> {
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    println!(
        "\x1b[1mMemoryMesh benchmark\x1b[0m (all numbers measured on this machine, this run)\n"
    );
    let conn = db::open_memory()?;
    run_demo(&conn, true)?;
    let steps = scenario();
    // Baselines see the same claims in arrival order.
    let latest_wins = |s: &str, a: &str| -> Option<String> {
        steps
            .iter()
            .filter(|st| {
                engine::norm_key(&st.claim.subject) == s
                    && engine::norm_key(&st.claim.attribute) == a
            })
            .next_back()
            .map(|st| st.claim.value.clone())
    };
    let append_only = |s: &str, a: &str| -> Vec<String> {
        let mut v: Vec<String> = steps
            .iter()
            .filter(|st| {
                engine::norm_key(&st.claim.subject) == s
                    && engine::norm_key(&st.claim.attribute) == a
            })
            .map(|st| st.claim.value.to_lowercase())
            .collect();
        v.sort();
        v.dedup();
        v
    };
    let (mut mm_ok, mut lw_ok, mut ao_ok) = (0, 0, 0);
    println!(
        "  {:<44} {:<14} {:<10} {:<10} {:<10}",
        "question", "expected", "append", "latest", "MemoryMesh"
    );
    for q in questions() {
        let r = query::recall(&conn, q.s, q.a, Some(q.ctx), q.as_of)?;
        let mm = r
            .answers
            .first()
            .map(|a| a.fact.value.clone())
            .unwrap_or_default();
        let lw = latest_wins(q.s, q.a).unwrap_or_default();
        let ao = append_only(q.s, q.a);
        let ok = |x: &str| engine::values_equal(x, q.expect);
        let (m, l, a) = (ok(&mm), ok(&lw), ao.len() == 1 && ok(&ao[0]));
        mm_ok += m as i32;
        lw_ok += l as i32;
        ao_ok += a as i32;
        let mark = |b: bool| {
            if b {
                "\x1b[32mok\x1b[0m        "
            } else {
                "\x1b[31mwrong\x1b[0m     "
            }
        };
        println!(
            "  {:<44} {:<14} {} {} {}",
            format!(
                "{}.{}@{} {} [{}]",
                q.s,
                q.a,
                q.ctx,
                q.as_of.unwrap_or("now"),
                q.kind
            ),
            q.expect,
            mark(a),
            mark(l),
            mark(m)
        );
    }
    let n = questions().len();
    println!(
        "\n  accuracy: append-only {}/{n} (ambiguous = wrong) · latest-wins {}/{n} · \x1b[1mMemoryMesh {}/{n}\x1b[0m\n",
        ao_ok, lw_ok, mm_ok
    );

    // Throughput / latency on synthetic load
    let conn = db::open_memory()?;
    let t = Instant::now();
    for i in 0..scale {
        let cl = Claim {
            subject: format!("entity_{}", i % (scale / 8).max(1)),
            attribute: format!("attr_{}", i % 4),
            value: format!("v{}", i % 7),
            context: Some(if i % 5 == 0 {
                "staging".into()
            } else {
                "prod".into()
            }),
            valid_from: Some(format!("2026-{:02}-{:02}", 1 + (i / 28) % 12, 1 + i % 28)),
            source: Some(format!("src_{}", i % 6)),
            trust: Some(0.3 + (i % 7) as f64 * 0.1),
            ..Default::default()
        };
        engine::remember(&conn, &cl, "bench", "bench")?;
    }
    let ing = t.elapsed();
    let t = Instant::now();
    let reads = 2000;
    for i in 0..reads {
        query::recall(
            &conn,
            &format!("entity_{}", i % (scale / 8).max(1)),
            &format!("attr_{}", i % 4),
            Some("prod"),
            None,
        )?;
    }
    let rd = t.elapsed();
    println!(
        "  synthetic load: {scale} claims ingested in {:.2}s -> {:.0} claims/s (decide+apply+log, transactional)",
        ing.as_secs_f64(),
        scale as f64 / ing.as_secs_f64()
    );
    println!(
        "  recall: {reads} context-aware queries in {:.3}s -> {:.3} ms/query (0 LLM calls)",
        rd.as_secs_f64(),
        rd.as_secs_f64() * 1000.0 / reads as f64
    );
    Ok(())
}
