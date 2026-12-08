//! Shared helpers for integration tests.
#![allow(dead_code)]

use memorymesh::db::{self, Fact};
use memorymesh::engine::{self, Claim, Outcome};
use rusqlite::Connection;

/// Fresh in-memory memory with the Parda shield disabled (deterministic, no external process).
pub fn mem() -> Connection {
    std::env::set_var("MEMORYMESH_PRIVACY", "off");
    db::open_memory().unwrap()
}

/// Build a claim.
pub fn cl(s: &str, a: &str, v: &str, ctx: &str, at: &str, src: &str, trust: f64) -> Claim {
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

/// Ingest as agent `test` over channel `test`.
pub fn put(c: &Connection, claim: Claim) -> Outcome {
    engine::remember(c, &claim, "test-agent", "test").unwrap()
}

/// Load one fact.
pub fn get(c: &Connection, id: i64) -> Fact {
    db::fact(c, id).unwrap().unwrap()
}

/// Facts of one slot+context ordered by valid time.
pub fn lineage(c: &Connection, s: &str, a: &str, ctx: &str) -> Vec<Fact> {
    db::facts_where(
        c,
        "subject=?1 AND attribute=?2 AND context=?3 ORDER BY valid_from, id",
        &[&s, &a, &ctx],
    )
    .unwrap()
}
