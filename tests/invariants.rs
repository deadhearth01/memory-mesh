//! Large randomised workload (30k claims): the engine must keep memory consistent
//! no matter how conflicting, late, duplicated or untrustworthy the input is.

mod common;
use common::*;
use memorymesh::db::{self, Fact};
use memorymesh::engine::{self, Claim, Verdict};
use memorymesh::query;
use std::collections::HashMap;
use std::time::Instant;

/// Small deterministic PRNG (xorshift64*) so the workload is reproducible without extra crates.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

const SOURCES: [(&str, f64); 8] = [
    ("ops", 0.95),
    ("ci", 0.85),
    ("wiki", 0.7),
    ("email", 0.6),
    ("chat", 0.5),
    ("slack", 0.35),
    ("rumor", 0.2),
    ("troll", 0.05),
];

fn workload(n: usize, seed: u64) -> Vec<Claim> {
    let mut r = Rng(seed);
    let ctxs = ["prod", "staging", "dev"];
    (0..n)
        .map(|_| {
            let subj = format!("svc_{}", r.below(60));
            let multi = r.below(20) == 0;
            let attr = if multi {
                "tags".to_string()
            } else {
                format!("attr_{}", r.below(5))
            };
            let (src, trust) = SOURCES[r.below(SOURCES.len() as u64) as usize];
            // second-resolution timestamps across 2024–2026, deliberately out of order
            let day = r.below(3 * 365);
            let secs = r.below(86_400);
            let date =
                chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap() + chrono::Days::new(day);
            let at = format!(
                "{}T{:02}:{:02}:{:02}Z",
                date.format("%Y-%m-%d"),
                secs / 3600,
                secs / 60 % 60,
                secs % 60
            );
            let mut v = format!("v{}", r.below(6));
            if r.below(10) == 0 {
                v = format!("{v}.{}", r.below(3)); // refinements
            }
            let mut c = cl(&subj, &attr, &v, ctxs[r.below(3) as usize], &at, src, trust);
            c.multi = multi;
            if !multi && r.below(10) == 0 {
                let dep = format!("svc_{}.attr_{}@prod", r.below(60), r.below(5));
                if !(dep.starts_with(&format!("{subj}.{attr}@"))) {
                    c.depends_on = vec![dep];
                }
            }
            c
        })
        .collect()
}

fn ingest(claims: &[Claim]) -> (rusqlite::Connection, Vec<Verdict>) {
    let c = mem();
    let v = claims
        .iter()
        .map(|cl| {
            engine::remember(&c, cl, "fuzz", "test")
                .expect("valid claim must ingest")
                .verdict
        })
        .collect();
    (c, v)
}

fn believed(f: &Fact) -> bool {
    matches!(f.status.as_str(), "current" | "stale" | "historical")
}

#[test]
fn thirty_thousand_conflicting_claims_keep_memory_consistent() {
    let claims = workload(30_000, 0x5EED_2026);
    let t = Instant::now();
    let (c, verdicts) = ingest(&claims);
    let took = t.elapsed();
    eprintln!(
        "ingested {} claims in {:.2?} ({:.0}/s)",
        claims.len(),
        took,
        claims.len() as f64 / took.as_secs_f64()
    );

    // every verdict occurs under this much conflict
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for v in &verdicts {
        *seen.entry(v.as_str()).or_default() += 1;
    }
    eprintln!("verdict mix: {seen:?}");
    for v in [
        "NEW",
        "DUPLICATE",
        "MODIFY",
        "REPLACE",
        "COEXIST",
        "BACKFILL",
        "QUARANTINE",
    ] {
        assert!(seen.get(v).copied().unwrap_or(0) > 0, "{v} never happened");
    }

    let facts = db::facts_where(&c, "1=1 ORDER BY id", &[]).unwrap();
    let by_id: HashMap<i64, &Fact> = facts.iter().map(|f| (f.id, f)).collect();
    let multi_attr = |a: &str| a == "tags";
    let mut slots: HashMap<(String, String, String), Vec<&Fact>> = HashMap::new();
    for f in &facts {
        slots
            .entry((f.subject.clone(), f.attribute.clone(), f.context.clone()))
            .or_default()
            .push(f);

        // I1: interval sanity
        if let Some(to) = &f.valid_to {
            assert!(to >= &f.valid_from, "#{} ends before it starts", f.id);
        }
        if f.status == "historical" {
            assert!(f.valid_to.is_some(), "historical #{} has no end", f.id);
        }
        // I2: supersession points inside the same slot+context
        if let Some(s) = f.superseded_by {
            let n = by_id.get(&s).expect("superseded_by points to a fact");
            assert_eq!(
                (&n.subject, &n.attribute, &n.context),
                (&f.subject, &f.attribute, &f.context)
            );
        }
        // I3: probabilities stay probabilities
        assert!((0.0..=1.0).contains(&f.confidence) && (0.0..=1.0).contains(&f.trust));
    }

    for ((s, a, ctx), fs) in &slots {
        if multi_attr(a) {
            continue;
        }
        // I4: at most one current belief per single-valued slot+context
        let cur = fs
            .iter()
            .filter(|f| f.status == "current" || f.status == "stale")
            .count();
        assert!(cur <= 1, "{s}.{a}@{ctx} has {cur} current facts");
        // I5: believed valid-time intervals never overlap
        let mut iv: Vec<(&str, Option<&str>, i64)> = fs
            .iter()
            .filter(|f| believed(f))
            .map(|f| (f.valid_from.as_str(), f.valid_to.as_deref(), f.id))
            .collect();
        iv.sort();
        for w in iv.windows(2) {
            let end = w[0].1.expect("only the last interval may be open");
            assert!(
                end <= w[1].0,
                "{s}.{a}@{ctx}: #{} overlaps #{}",
                w[0].2,
                w[1].2
            );
        }
    }

    // I6: the audit log has one `remember` per claim
    let n: i64 = c
        .query_row(
            "SELECT COUNT(*) FROM events WHERE action='remember'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n as usize, claims.len());

    // I7: random time-travel queries return at most one belief whose interval contains t,
    //     and never a quarantined/rejected claim
    let mut r = Rng(42);
    let t = Instant::now();
    for _ in 0..3_000 {
        let s = format!("svc_{}", r.below(60));
        let a = format!("attr_{}", r.below(5));
        let ctx = ["prod", "staging", "dev"][r.below(3) as usize];
        let date = chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap()
            + chrono::Days::new(r.below(3 * 365));
        let at = date.format("%Y-%m-%d").to_string();
        let rec = query::recall(&c, &s, &a, Some(ctx), Some(&at)).unwrap();
        assert!(
            rec.answers.len() <= 1,
            "{s}.{a}@{ctx} as of {at}: {} answers",
            rec.answers.len()
        );
        for ans in &rec.answers {
            let f = &ans.fact;
            assert!(believed(f));
            let tt = format!("{at}T00:00:00Z");
            assert!(
                f.valid_from <= tt
                    && f.valid_to
                        .as_deref()
                        .map(|e| e > tt.as_str())
                        .unwrap_or(true)
            );
        }
        let now = query::recall(&c, &s, &a, Some(ctx), None).unwrap();
        assert!(now
            .answers
            .iter()
            .all(|x| x.fact.status == "current" || x.fact.status == "stale"));
    }
    eprintln!("3000 time-travel recalls in {:.2?}", t.elapsed());

    // I8: stale facts really depend on something
    for f in facts.iter().filter(|f| f.status == "stale") {
        assert!(
            !db::deps_of(&c, f.id).unwrap().is_empty(),
            "stale #{} has no dependency",
            f.id
        );
    }
}

#[test]
fn replaying_the_same_stream_gives_the_same_memory() {
    let claims = workload(5_000, 7);
    let (a, va) = ingest(&claims);
    let (b, vb) = ingest(&claims);
    assert_eq!(va, vb, "verdict sequence is deterministic");
    let snap = |c: &rusqlite::Connection| -> Vec<String> {
        db::facts_where(c, "1=1 ORDER BY id", &[])
            .unwrap()
            .iter()
            .map(|f| {
                format!(
                    "{}|{}|{}|{}|{}|{:?}|{}|{:.9}|{}|{:?}",
                    f.id,
                    f.slot(),
                    f.value,
                    f.status,
                    f.valid_from,
                    f.valid_to,
                    f.verdict,
                    f.confidence,
                    f.corroborations,
                    f.superseded_by
                )
            })
            .collect()
    };
    assert_eq!(snap(&a), snap(&b), "final state is deterministic");
}
