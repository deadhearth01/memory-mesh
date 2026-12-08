//! One test per requirement of SNH-AI-03 "MemoryMesh: Conflict-Aware Long-Term AI Memory".

mod common;
use common::*;
use memorymesh::engine::{Claim, Verdict};
use memorymesh::{db, demo, engine, query};

// ---- the example from the problem statement ---------------------------------------------

#[test]
fn ps_example_python_migration_is_not_appended() {
    let c = mem();
    let a = put(
        &c,
        cl(
            "Server A",
            "python_version",
            "3.10",
            "global",
            "2026-01-10",
            "ops",
            0.9,
        ),
    );
    let b = put(
        &c,
        cl(
            "Server A",
            "python_version",
            "3.12",
            "global",
            "2026-03-04",
            "ops",
            0.9,
        ),
    );
    assert_eq!(a.verdict, Verdict::New);
    assert_eq!(b.verdict, Verdict::Replace);

    let old = get(&c, a.fact_id);
    let new = get(&c, b.fact_id);
    assert_eq!(old.status, "historical", "3.10 → historically valid");
    assert_eq!(old.valid_to.as_deref(), Some("2026-03-04T00:00:00Z"));
    assert_eq!(old.superseded_by, Some(new.id));
    assert_eq!(new.status, "current", "3.12 → currently valid");
    assert!(new.valid_to.is_none());

    let now = query::recall(&c, "server_a", "python_version", None, None).unwrap();
    assert_eq!(
        now.answers.len(),
        1,
        "only one current belief, not two appended memories"
    );
    assert_eq!(now.answers[0].fact.value, "3.12");
    let then = query::recall(&c, "server_a", "python_version", None, Some("2026-02-01")).unwrap();
    assert_eq!(then.answers[0].fact.value, "3.10");
    assert_eq!(now.history.len(), 2);
}

// ---- replace / modify / coexist / reject -----------------------------------------------

#[test]
fn replace_modify_coexist_reject() {
    let c = mem();
    put(
        &c,
        cl("srv", "py", "3.10", "prod", "2026-01-01", "ops", 0.9),
    );
    assert_eq!(
        put(
            &c,
            cl("srv", "py", "3.12", "prod", "2026-02-01", "ops", 0.9)
        )
        .verdict,
        Verdict::Replace
    );
    assert_eq!(
        put(
            &c,
            cl("srv", "py", "3.12.4", "prod", "2026-02-10", "ops", 0.9)
        )
        .verdict,
        Verdict::Modify
    );
    assert_eq!(
        put(
            &c,
            cl("srv", "py", "3.11", "staging", "2026-02-11", "ci", 0.8)
        )
        .verdict,
        Verdict::Coexist
    );
    let q = put(
        &c,
        cl("srv", "py", "2.7", "prod", "2026-02-12", "rumor", 0.2),
    );
    assert_eq!(
        q.verdict,
        Verdict::Quarantine,
        "low-trust contradiction is not believed"
    );

    let r = query::recall(&c, "srv", "py", Some("prod"), None).unwrap();
    assert_eq!(r.answers.len(), 1);
    assert_eq!(r.answers[0].fact.value, "3.12.4");
    assert!(r.answers.iter().all(|a| a.fact.status != "quarantined"));
    assert!(r.warnings.iter().any(|w| w.contains("quarantined")));

    // trusted confirmation of the current value refutes (REJECTs) the quarantined claim
    let d = put(
        &c,
        cl("srv", "py", "3.12.4", "prod", "2026-02-13", "wiki", 0.7),
    );
    assert_eq!(d.verdict, Verdict::Duplicate);
    assert_eq!(d.rejected, vec![q.fact_id]);
    assert_eq!(get(&c, q.fact_id).status, "rejected");
}

#[test]
fn duplicates_corroborate_instead_of_appending() {
    let c = mem();
    let first = put(
        &c,
        cl("svc", "owner", "bob", "global", "2026-01-01", "hr", 0.6),
    );
    let mut last_conf = get(&c, first.fact_id).confidence;
    for (i, src) in ["wiki", "email", "slack", "jira"].iter().enumerate() {
        let o = put(
            &c,
            cl("svc", "owner", " BOB ", "global", "2026-02-01", src, 0.6),
        );
        assert_eq!(o.verdict, Verdict::Duplicate);
        assert_eq!(o.fact_id, first.fact_id);
        let f = get(&c, first.fact_id);
        assert_eq!(f.corroborations, i as i64 + 1);
        assert!(f.confidence > last_conf && f.confidence <= 0.99);
        last_conf = f.confidence;
    }
    // the same source repeating itself is not independent evidence
    put(
        &c,
        cl("svc", "owner", "bob", "global", "2026-03-01", "hr", 0.6),
    );
    assert_eq!(get(&c, first.fact_id).corroborations, 4);
    assert_eq!(
        lineage(&c, "svc", "owner", "global").len(),
        1,
        "no duplicate rows"
    );
}

// ---- temporal validity ------------------------------------------------------------------

#[test]
fn temporal_reasoning_with_late_and_out_of_order_information() {
    let c = mem();
    let a = put(&c, cl("app", "version", "A", "g", "2026-01-01", "ops", 0.9)).fact_id;
    put(&c, cl("app", "version", "B", "g", "2026-03-01", "ops", 0.9));
    put(&c, cl("app", "version", "C", "g", "2026-06-01", "ops", 0.9));
    // late news: in February it was X  → splits A's interval
    let x = put(
        &c,
        cl("app", "version", "X", "g", "2026-02-01", "wiki", 0.8),
    );
    assert_eq!(x.verdict, Verdict::Backfill);
    assert_eq!(get(&c, a).valid_to.as_deref(), Some("2026-02-01T00:00:00Z"));
    assert_eq!(
        get(&c, x.fact_id).valid_to.as_deref(),
        Some("2026-03-01T00:00:00Z")
    );
    // even later news about before anything was known
    let z = put(
        &c,
        cl("app", "version", "Z", "g", "2025-06-01", "wiki", 0.8),
    );
    assert_eq!(z.verdict, Verdict::Backfill);
    assert_eq!(
        get(&c, z.fact_id).valid_to.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
    // confirming history is corroboration, not a new row
    assert_eq!(
        put(
            &c,
            cl("app", "version", "B", "g", "2026-04-01", "audit", 0.8)
        )
        .verdict,
        Verdict::Duplicate
    );

    for (t, want) in [
        ("2025-07-01", "Z"),
        ("2026-01-15", "A"),
        ("2026-02-15", "X"),
        ("2026-03-15", "B"),
        ("2026-05-31", "B"),
        ("2026-06-01", "C"),
        ("2027-01-01", "C"),
    ] {
        let r = query::recall(&c, "app", "version", Some("g"), Some(t)).unwrap();
        assert_eq!(r.answers.len(), 1, "exactly one belief at {t}");
        assert_eq!(r.answers[0].fact.value, want, "as of {t}");
    }
    let r = query::recall(&c, "app", "version", Some("g"), Some("2025-01-01")).unwrap();
    assert!(r.answers.is_empty(), "nothing was known before 2025-06-01");
    assert_eq!(
        query::recall(&c, "app", "version", Some("g"), None)
            .unwrap()
            .answers[0]
            .fact
            .value,
        "C"
    );
}

#[test]
fn low_trust_rewrite_of_history_is_quarantined() {
    let c = mem();
    put(&c, cl("app", "version", "A", "g", "2026-01-01", "ops", 0.9));
    put(&c, cl("app", "version", "B", "g", "2026-03-01", "ops", 0.9));
    let o = put(
        &c,
        cl("app", "version", "EVIL", "g", "2026-02-01", "troll", 0.1),
    );
    assert_eq!(o.verdict, Verdict::Quarantine);
    let r = query::recall(&c, "app", "version", Some("g"), Some("2026-02-15")).unwrap();
    assert_eq!(r.answers[0].fact.value, "A");
}

// ---- provenance -------------------------------------------------------------------------

#[test]
fn provenance_is_complete() {
    let c = mem();
    let o = engine::remember(
        &c,
        &cl(
            "db",
            "engine",
            "postgres",
            "prod",
            "2026-01-01",
            "ops-team",
            0.9,
        ),
        "claude-code",
        "mcp",
    )
    .unwrap();
    engine::remember(
        &c,
        &cl(
            "db",
            "engine",
            "postgres",
            "prod",
            "2026-01-02",
            "wiki",
            0.7,
        ),
        "cursor",
        "mcp",
    )
    .unwrap();
    let f = get(&c, o.fact_id);
    assert_eq!(
        (f.source.as_str(), f.agent.as_str(), f.channel.as_str()),
        ("ops-team", "claude-code", "mcp")
    );
    assert!(!f.recorded_at.is_empty(), "transaction time recorded");
    assert_eq!(
        f.last_verified, "2026-01-02T00:00:00Z",
        "latest evidence = cursor's observation"
    );

    let why = query::why(&c, o.fact_id).unwrap();
    assert_eq!(why["fact"]["source"], "ops-team");
    assert_eq!(why["source"]["name"], "ops-team");
    let actions: Vec<&str> = why["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["agent"].as_str().unwrap())
        .collect();
    assert!(
        actions.contains(&"claude-code") && actions.contains(&"cursor"),
        "audit trail lists every agent: {actions:?}"
    );

    let agents = db::agents(&c).unwrap();
    assert!(agents
        .iter()
        .any(|a| a.name == "claude-code" && a.channel == "mcp"));
    assert!(agents.iter().any(|a| a.name == "cursor"));
    let ev = db::events(&c, 100).unwrap();
    assert_eq!(ev.iter().filter(|e| e.action == "remember").count(), 2);
    assert!(
        ev.iter().all(|e| e.input.starts_with('{')),
        "raw input kept for replay"
    );
}

// ---- confidence & learned trust ---------------------------------------------------------

#[test]
fn source_trust_is_learned_from_outcomes() {
    let c = mem();
    let liar0 = db::source_trust(&c, "liar", Some(0.4)).unwrap();
    let honest0 = db::source_trust(&c, "honest", Some(0.6)).unwrap();
    for i in 0..5 {
        let day = format!("2026-01-{:02}", 10 + i);
        let subj = format!("host{i}");
        put(&c, cl(&subj, "os", "linux", "g", "2026-01-01", "ops", 0.95));
        assert_eq!(
            put(&c, cl(&subj, "os", "windows", "g", &day, "liar", 0.4)).verdict,
            Verdict::Quarantine
        );
        put(&c, cl(&subj, "os", "linux", "g", &day, "honest", 0.6)); // refutes the liar
    }
    let liar = db::source_trust(&c, "liar", None).unwrap();
    let honest = db::source_trust(&c, "honest", None).unwrap();
    assert!(
        liar < liar0 && liar < 0.25,
        "liar trust fell: {liar0:.2} → {liar:.2}"
    );
    assert!(
        honest > honest0,
        "honest trust rose: {honest0:.2} → {honest:.2}"
    );
}

#[test]
fn quarantine_needs_independent_corroboration() {
    let c = mem();
    put(
        &c,
        cl("srv_b", "owner", "bob", "g", "2026-01-01", "hr", 0.9),
    );
    let q = put(
        &c,
        cl("srv_b", "owner", "alice", "g", "2026-04-01", "rumor", 0.3),
    );
    assert_eq!(q.verdict, Verdict::Quarantine);
    // the same rumor source again is NOT corroboration
    assert_eq!(
        put(
            &c,
            cl("srv_b", "owner", "alice", "g", "2026-04-02", "rumor", 0.3)
        )
        .verdict,
        Verdict::Quarantine
    );
    // an independent source promotes it
    let p = put(
        &c,
        cl("srv_b", "owner", "alice", "g", "2026-04-03", "email", 0.45),
    );
    assert_eq!(p.verdict, Verdict::Replace);
    assert!(p.promoted.contains(&q.fact_id));
    assert_eq!(get(&c, q.fact_id).status, "merged");
    let f = get(&c, p.fact_id);
    assert!(
        f.confidence > 0.45,
        "combined evidence is stronger than either source alone"
    );
    assert_eq!(
        query::recall(&c, "srv_b", "owner", None, None)
            .unwrap()
            .answers[0]
            .fact
            .value,
        "alice"
    );
}

#[test]
fn volatile_facts_decay_and_ask_for_reverification() {
    let c = mem();
    let mut cpu = cl("srv", "cpu_load", "87%", "g", "2026-01-01", "monitor", 0.95);
    cpu.half_life_days = Some(0.5);
    let o = put(&c, cpu);
    put(
        &c,
        cl(
            "srv",
            "region",
            "ap-south-1",
            "g",
            "2026-01-01",
            "monitor",
            0.95,
        ),
    );
    let r = query::recall(&c, "srv", "cpu_load", None, None).unwrap();
    assert!(r.answers[0].effective_confidence < 0.01);
    assert!(r.answers[0].needs_reverification);
    let stable = query::recall(&c, "srv", "region", None, None).unwrap();
    assert!(
        !stable.answers[0].needs_reverification,
        "no half-life → no decay"
    );
    assert!(query::why(&c, o.fact_id).unwrap()["needs_reverification"]
        .as_bool()
        .unwrap());
}

// ---- context ---------------------------------------------------------------------------

#[test]
fn context_aware_retrieval() {
    let c = mem();
    for (ctx, v) in [("prod", "3.12"), ("staging", "3.11"), ("dev", "3.13")] {
        put(&c, cl("srv", "py", v, ctx, "2026-01-01", "ops", 0.9));
    }
    put(
        &c,
        cl(
            "user",
            "diet",
            "vegetarian",
            "weekdays",
            "2026-01-01",
            "chat",
            0.8,
        ),
    );
    assert_eq!(
        put(
            &c,
            cl(
                "user",
                "diet",
                "eats chicken",
                "weekends",
                "2026-01-01",
                "chat",
                0.8
            )
        )
        .verdict,
        Verdict::Coexist
    );
    for (ctx, v) in [("prod", "3.12"), ("staging", "3.11"), ("dev", "3.13")] {
        let r = query::recall(&c, "srv", "py", Some(ctx), None).unwrap();
        assert_eq!(r.answers.len(), 1);
        assert_eq!(r.answers[0].fact.value, v);
    }
    assert_eq!(
        query::recall(&c, "srv", "py", None, None)
            .unwrap()
            .answers
            .len(),
        3
    );
    assert_eq!(
        query::recall(&c, "user", "diet", Some("weekends"), None)
            .unwrap()
            .answers[0]
            .fact
            .value,
        "eats chicken"
    );
    assert_eq!(query::search(&c, "chicken").unwrap().len(), 1);
}

#[test]
fn multi_valued_attributes_coexist() {
    let c = mem();
    let mut p = cl("srv", "packages", "numpy", "g", "2026-01-01", "ops", 0.9);
    p.multi = true;
    put(&c, p);
    let pandas = cl("srv", "packages", "pandas", "g", "2026-01-02", "ops", 0.9); // schema remembered
    assert_eq!(put(&c, pandas).verdict, Verdict::Coexist);
    assert_eq!(
        put(
            &c,
            cl("srv", "packages", "numpy", "g", "2026-01-03", "ci", 0.9)
        )
        .verdict,
        Verdict::Duplicate
    );
    assert_eq!(
        query::recall(&c, "srv", "packages", None, None)
            .unwrap()
            .answers
            .len(),
        2
    );
}

// ---- dependencies ----------------------------------------------------------------------

#[test]
fn dependency_cascade_is_transitive_and_recoverable() {
    let c = mem();
    put(
        &c,
        cl("srv", "py", "3.10", "prod", "2026-01-01", "ops", 0.9),
    );
    let mut lib = cl(
        "lib_x",
        "works_on_srv",
        "yes",
        "prod",
        "2026-01-02",
        "ci",
        0.85,
    );
    lib.depends_on = vec!["srv.py".into()]; // context defaults to the claim's own (prod)
    let lib = put(&c, lib);
    let mut app = cl(
        "app_y",
        "deployable",
        "yes",
        "prod",
        "2026-01-03",
        "ci",
        0.85,
    );
    app.depends_on = vec!["lib_x.works_on_srv@prod".into()];
    let app = put(&c, app);
    let mut other = cl(
        "app_z",
        "deployable",
        "yes",
        "staging",
        "2026-01-03",
        "ci",
        0.85,
    );
    other.depends_on = vec!["srv.py@staging".into()];
    let other = put(&c, other);

    let up = put(
        &c,
        cl("srv", "py", "3.12", "prod", "2026-03-01", "ops", 0.9),
    );
    let mut stale = up.cascaded_stale.clone();
    stale.sort();
    assert_eq!(
        stale,
        vec![lib.fact_id, app.fact_id],
        "direct and transitive dependents"
    );
    assert_eq!(get(&c, app.fact_id).status, "stale");
    assert_eq!(
        get(&c, other.fact_id).status,
        "current",
        "other context untouched"
    );
    assert!(get(&c, app.fact_id).note.unwrap().contains("became stale"));
    let r = query::recall(&c, "lib_x", "works_on_srv", None, None).unwrap();
    assert!(r.answers[0].needs_reverification && r.warnings[0].contains("STALE"));

    // CI re-verifies lib_x → current again
    put(
        &c,
        cl(
            "lib_x",
            "works_on_srv",
            "yes",
            "prod",
            "2026-03-02",
            "qa",
            0.85,
        ),
    );
    assert_eq!(get(&c, lib.fact_id).status, "current");
    let why = query::why(&c, up.fact_id).unwrap();
    assert_eq!(why["dependents"].as_array().unwrap().len(), 1);
}

// ---- input hygiene ----------------------------------------------------------------------

#[test]
fn identifiers_are_normalised() {
    let c = mem();
    let a = put(
        &c,
        cl(
            "Server A",
            "Python Version",
            "3.10",
            "PROD",
            "2026-01-01",
            "ops",
            0.9,
        ),
    );
    for s in ["server-a", "SERVER_A", "  server a  "] {
        let o = put(
            &c,
            cl(s, "python-version", "3.10", "prod", "2026-01-02", s, 0.9),
        );
        assert_eq!(o.fact_id, a.fact_id, "'{s}' is the same entity");
    }
}

#[test]
fn invalid_input_is_rejected_without_side_effects() {
    let c = mem();
    let bad: Vec<Claim> = vec![
        Claim {
            subject: "".into(),
            attribute: "a".into(),
            value: "v".into(),
            ..Default::default()
        },
        Claim {
            subject: "s".into(),
            attribute: "a".into(),
            value: "  ".into(),
            ..Default::default()
        },
        Claim {
            valid_from: Some("last tuesday".into()),
            ..cl("s", "a", "v", "g", "", "x", 0.5)
        },
        Claim {
            trust: Some(1.5),
            ..cl("s", "a", "v", "g", "2026-01-01", "x", 0.5)
        },
        Claim {
            depends_on: vec!["nodot".into()],
            ..cl("s", "a", "v", "g", "2026-01-01", "x", 0.5)
        },
        Claim {
            depends_on: vec!["s.a".into()],
            ..cl("s", "a", "v", "g", "2026-01-01", "x", 0.5)
        },
        Claim {
            half_life_days: Some(-1.0),
            ..cl("s", "a", "v", "g", "2026-01-01", "x", 0.5)
        },
    ];
    for b in bad {
        assert!(
            engine::remember(&c, &b, "t", "test").is_err(),
            "{b:?} should be rejected"
        );
    }
    assert_eq!(db::facts_where(&c, "1=1", &[]).unwrap().len(), 0);
    assert_eq!(
        db::events(&c, 10).unwrap().len(),
        0,
        "failed writes leave no trace (transaction rolled back)"
    );
}

// ---- the scripted demonstration ---------------------------------------------------------

#[test]
fn demo_exercises_every_verdict() {
    let c = mem();
    let verdicts = demo::run_demo(&c, true).unwrap();
    for v in [
        Verdict::New,
        Verdict::Duplicate,
        Verdict::Modify,
        Verdict::Replace,
        Verdict::Coexist,
        Verdict::Backfill,
        Verdict::Quarantine,
    ] {
        assert!(verdicts.contains(&v), "demo must show {v:?}");
    }
    let st = query::stats(&c).unwrap();
    for s in ["current", "historical", "rejected", "merged"] {
        assert!(
            st["by_status"][s].as_i64().unwrap_or(0) > 0,
            "demo leaves a {s} fact"
        );
    }
    assert!(st["by_verdict"]["STALE"].as_i64().unwrap() > 0);
    assert!(st["by_verdict"]["REJECT"].as_i64().unwrap() > 0);
    assert_eq!(
        query::recall(&c, "server_a", "python_version", Some("prod"), None)
            .unwrap()
            .answers[0]
            .fact
            .value,
        "3.12.4"
    );
}
