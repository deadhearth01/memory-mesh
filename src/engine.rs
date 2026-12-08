//! The contradiction engine.
//!
//! LLM agents *extract* claims; MemoryMesh *reasons* about them with a
//! deterministic, explainable decision table (same input ⇒ same verdict).
//!
//! | verdict | when | effect |
//! |---|---|---|
//! | `NEW` | first fact for a slot | stored as `current` |
//! | `DUPLICATE` | same value again (now or in history) | corroboration: confidence ↑, both sources' trust ↑, stale fact re-validated |
//! | `MODIFY` | more specific value (`3.12` → `3.12.4`) | old fact → `historical` |
//! | `REPLACE` | newer value from a trusted source | old fact → `historical` with `valid_to` |
//! | `COEXIST` | other context, or multi-valued attribute | both remain valid |
//! | `BACKFILL` | information about the past arrives late | inserted into history; a covering historical interval is split |
//! | `QUARANTINE` | low-trust contradiction (of the present or of history) | held, not believed |
//!
//! Side effects of a write:
//! * **PROMOTE** — a quarantined claim independently corroborated by another source becomes current.
//! * **REJECT** — quarantined claims contradicted by trusted evidence are refuted; their source loses trust.
//! * **CASCADE** — facts that (transitively) depend on a changed slot become `stale`.
//!
//! Invariant maintained for single-valued attributes: within one
//! `subject.attribute@context`, the valid-time intervals of believed facts
//! (`current`, `stale`, `historical`) never overlap.

use crate::db::{self, Fact, Res};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

/// A challenger must be within this trust margin of the fact it contradicts; otherwise it is quarantined.
pub const TRUST_MARGIN: f64 = 0.2;

/// A claim as extracted by an agent (input to [`remember`]).
#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Claim {
    /// Entity (normalised to `snake_case`).
    pub subject: String,
    /// Property (normalised to `snake_case`).
    pub attribute: String,
    /// Value.
    pub value: String,
    /// Scope; defaults to `global`.
    #[serde(default)]
    pub context: Option<String>,
    /// When it became true (`YYYY-MM-DD` / RFC 3339); defaults to now.
    #[serde(default)]
    pub valid_from: Option<String>,
    /// Information source; defaults to the agent name.
    #[serde(default)]
    pub source: Option<String>,
    /// Initial trust for a *new* source (0..1); learned afterwards.
    #[serde(default)]
    pub trust: Option<f64>,
    /// Slots this fact depends on: `subject.attribute` or `subject.attribute@context`.
    #[serde(default)]
    pub depends_on: Vec<String>,
    /// Attribute can hold many current values (e.g. `installed_packages`).
    #[serde(default)]
    pub multi: bool,
    /// Volatility: confidence half-life in days for this attribute.
    #[serde(default)]
    pub half_life_days: Option<f64>,
}

/// What the engine decided to do with a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    /// First fact for the slot.
    New,
    /// Same value again (corroboration).
    Duplicate,
    /// More specific value.
    Modify,
    /// Newer value supersedes the current one.
    Replace,
    /// Holds alongside existing facts (other context / multi-valued).
    Coexist,
    /// Information about the past, inserted into history.
    Backfill,
    /// Low-trust contradiction held until corroborated.
    Quarantine,
}

impl Verdict {
    /// Upper-case label used in logs and APIs.
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::New => "NEW",
            Verdict::Duplicate => "DUPLICATE",
            Verdict::Modify => "MODIFY",
            Verdict::Replace => "REPLACE",
            Verdict::Coexist => "COEXIST",
            Verdict::Backfill => "BACKFILL",
            Verdict::Quarantine => "QUARANTINE",
        }
    }
}

/// A claim after normalisation, with its source's learned trust resolved.
#[derive(Debug, Clone)]
pub struct NormClaim {
    /// Subject.
    pub subject: String,
    /// Attribute.
    pub attribute: String,
    /// Value.
    pub value: String,
    /// Context.
    pub context: String,
    /// Valid-from timestamp (canonical UTC).
    pub valid_from: String,
    /// Source.
    pub source: String,
    /// Learned source trust.
    pub trust: f64,
    /// Dependency slots `(subject, attribute, context)`.
    pub deps: Vec<(String, String, String)>,
    /// Attribute is multi-valued.
    pub multi: bool,
}

/// Output of the pure [`decide`] function.
#[derive(Debug, Clone)]
pub struct Decision {
    /// Verdict.
    pub verdict: Verdict,
    /// Existing fact the verdict refers to.
    pub target: Option<i64>,
    /// Justification.
    pub reason: String,
    /// Quarantined facts promoted by this claim.
    pub promoted: Vec<i64>,
    /// BACKFILL: end of the new fact's validity (`None` = until now).
    pub valid_to: Option<String>,
    /// BACKFILL: historical fact whose interval must be cut at the claim's `valid_from`.
    pub split: Option<i64>,
}

impl Decision {
    fn new(verdict: Verdict, target: Option<i64>, reason: String) -> Self {
        Decision {
            verdict,
            target,
            reason,
            promoted: vec![],
            valid_to: None,
            split: None,
        }
    }
}

/// Result of [`remember`], including side effects.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    /// Verdict.
    pub verdict: Verdict,
    /// Fact created or updated.
    pub fact_id: i64,
    /// `subject.attribute@context`.
    pub slot: String,
    /// Value as supplied.
    pub value: String,
    /// Justification.
    pub reason: String,
    /// Learned trust of the source.
    pub trust: f64,
    /// Facts marked stale by the (transitive) dependency cascade.
    pub cascaded_stale: Vec<i64>,
    /// Quarantined claims refuted by this one.
    pub rejected: Vec<i64>,
    /// Quarantined claims promoted by this one.
    pub promoted: Vec<i64>,
    /// Fact moved to history.
    pub superseded: Option<i64>,
}

/// Normalise identifiers: trimmed, lower-case, whitespace/dashes to `_`.
pub fn norm_key(s: &str) -> String {
    s.trim()
        .to_lowercase()
        .chars()
        .map(|ch| {
            if ch.is_whitespace() || ch == '-' {
                '_'
            } else {
                ch
            }
        })
        .collect()
}

/// Parse `YYYY-MM-DD`, RFC 3339 or naive ISO time into canonical UTC; `None`/`now` = current time.
pub fn norm_time(s: Option<&str>) -> Result<String, String> {
    let s = match s.map(str::trim).filter(|s| !s.is_empty() && *s != "now") {
        None => return Ok(db::now()),
        Some(s) => s,
    };
    if let Ok(d) = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d") {
        return Ok(format!("{}T00:00:00Z", d.format("%Y-%m-%d")));
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(s) {
        return Ok(dt
            .with_timezone(&chrono::Utc)
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string());
    }
    if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return Ok(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string());
    }
    Err(format!(
        "cannot parse time '{s}' (use YYYY-MM-DD or RFC3339)"
    ))
}

/// Parse `"server_a.python_version@prod"` into `(server_a, python_version, prod)`.
/// Without `@context`, `default_ctx` is used.
pub fn parse_slot(s: &str, default_ctx: &str) -> Option<(String, String, String)> {
    let (left, ctx) = match s.split_once('@') {
        Some((l, c)) => (l, norm_key(c)),
        None => (s, default_ctx.to_string()),
    };
    let (subj, attr) = left.split_once('.')?;
    let (subj, attr) = (norm_key(subj), norm_key(attr));
    if subj.is_empty() || attr.is_empty() || ctx.is_empty() {
        return None;
    }
    Some((subj, attr, ctx))
}

/// Case-insensitive, whitespace-trimmed value equality.
pub fn values_equal(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// `"3.12"` → `"3.12.4"` or `"ubuntu"` → `"ubuntu-22.04"` are refinements.
pub fn is_refinement(old: &str, new: &str) -> bool {
    let o = old.trim().to_lowercase();
    let n = new.trim().to_lowercase();
    n.len() > o.len()
        && n.starts_with(&o)
        && matches!(
            n.as_bytes()[o.len()],
            b'.' | b'-' | b' ' | b'+' | b'_' | b'/'
        )
}

fn d10(t: &str) -> &str {
    t.get(..10).unwrap_or(t)
}

fn is_believed(f: &Fact) -> bool {
    matches!(f.status.as_str(), "current" | "stale" | "historical")
}

/// The decision table. Pure: no I/O, fully deterministic, unit-tested.
///
/// `slot` must contain **every** fact (any status, any context) of the claim's
/// `subject.attribute`.
pub fn decide(c: &NormClaim, slot: &[Fact]) -> Decision {
    let current: Vec<&Fact> = slot
        .iter()
        .filter(|f| f.status == "current" || f.status == "stale")
        .collect();
    let same: Vec<&Fact> = current
        .iter()
        .copied()
        .filter(|f| f.context == c.context)
        .collect();

    if same.is_empty() {
        let mut others: Vec<String> = current.iter().map(|f| f.context.clone()).collect();
        others.sort();
        others.dedup();
        if !others.is_empty() {
            return Decision::new(
                Verdict::Coexist,
                None,
                format!(
                    "context '{}' differs from existing [{}]; both stay valid in their own context",
                    c.context,
                    others.join(", ")
                ),
            );
        }
        return Decision::new(Verdict::New, None, "first fact for this slot".into());
    }

    if c.multi {
        if let Some(f) = same.iter().find(|f| values_equal(&f.value, &c.value)) {
            return Decision::new(
                Verdict::Duplicate,
                Some(f.id),
                format!("value already present as #{}; corroborated", f.id),
            );
        }
        let vals: Vec<&str> = same.iter().map(|f| f.value.as_str()).collect();
        return Decision::new(
            Verdict::Coexist,
            None,
            format!(
                "multi-valued attribute: added alongside [{}]",
                vals.join(", ")
            ),
        );
    }

    let cur = same
        .iter()
        .max_by(|a, b| a.valid_from.cmp(&b.valid_from).then(a.id.cmp(&b.id)))
        .expect("same is non-empty");

    if values_equal(&cur.value, &c.value) && c.valid_from >= cur.valid_from {
        return Decision::new(
            Verdict::Duplicate,
            Some(cur.id),
            format!("matches current fact #{}; corroboration", cur.id),
        );
    }

    // ---- information about the past -------------------------------------------------
    if c.valid_from < cur.valid_from {
        let history: Vec<&Fact> = slot
            .iter()
            .filter(|f| f.context == c.context && is_believed(f))
            .collect();
        let covering = history
            .iter()
            .filter(|h| {
                h.valid_from <= c.valid_from
                    && h.valid_to
                        .as_deref()
                        .map(|t| t > c.valid_from.as_str())
                        .unwrap_or(true)
            })
            .max_by(|a, b| a.valid_from.cmp(&b.valid_from));
        let next_start = history
            .iter()
            .filter(|h| h.valid_from > c.valid_from)
            .map(|h| h.valid_from.clone())
            .min();
        return match covering {
            Some(h) if values_equal(&h.value, &c.value) => Decision::new(
                Verdict::Duplicate,
                Some(h.id),
                format!(
                    "confirms historical fact #{} ('{}' from {}); corroboration",
                    h.id,
                    h.value,
                    d10(&h.valid_from)
                ),
            ),
            Some(h) if h.valid_from == c.valid_from => Decision::new(
                Verdict::Quarantine,
                Some(h.id),
                format!(
                    "conflicting account of {}: #{} says '{}'; held until independently corroborated",
                    d10(&c.valid_from),
                    h.id,
                    h.value
                ),
            ),
            Some(h) if c.trust + TRUST_MARGIN < h.trust => Decision::new(
                Verdict::Quarantine,
                Some(h.id),
                format!(
                    "source '{}' (trust {:.2}) contradicts historical #{} backed by '{}' (trust {:.2}); held until corroborated",
                    c.source, c.trust, h.id, h.source, h.trust
                ),
            ),
            Some(h) => Decision {
                verdict: Verdict::Backfill,
                target: Some(h.id),
                reason: format!(
                    "late information for {}: splits historical #{} ('{}'), current belief unchanged",
                    d10(&c.valid_from),
                    h.id,
                    h.value
                ),
                promoted: vec![],
                valid_to: h.valid_to.clone().or(next_start),
                split: Some(h.id),
            },
            None => Decision {
                verdict: Verdict::Backfill,
                target: Some(cur.id),
                reason: format!(
                    "event time {} precedes everything known for this slot; stored as history, current belief (#{}) unchanged",
                    d10(&c.valid_from),
                    cur.id
                ),
                promoted: vec![],
                valid_to: next_start.or_else(|| Some(cur.valid_from.clone())),
                split: None,
            },
        };
    }

    if is_refinement(&cur.value, &c.value) {
        return Decision::new(
            Verdict::Modify,
            Some(cur.id),
            format!("'{}' refines '{}' (more specific)", c.value, cur.value),
        );
    }

    let backers: Vec<&Fact> = slot
        .iter()
        .filter(|q| {
            q.status == "quarantined"
                && q.context == c.context
                && values_equal(&q.value, &c.value)
                && q.source != c.source
        })
        .collect();
    if !backers.is_empty() {
        let mut names: Vec<&str> = backers.iter().map(|b| b.source.as_str()).collect();
        names.dedup();
        let mut dec = Decision::new(
            Verdict::Replace,
            Some(cur.id),
            format!(
                "independently corroborated by quarantined claim(s) from [{}]; combined evidence supersedes #{}",
                names.join(", "),
                cur.id
            ),
        );
        dec.promoted = backers.iter().map(|b| b.id).collect();
        return dec;
    }

    if c.trust + TRUST_MARGIN < cur.trust {
        return Decision::new(
            Verdict::Quarantine,
            Some(cur.id),
            format!(
                "source '{}' (trust {:.2}) contradicts #{} backed by '{}' (trust {:.2}); held until independently corroborated",
                c.source, c.trust, cur.id, cur.source, cur.trust
            ),
        );
    }
    Decision::new(
        Verdict::Replace,
        Some(cur.id),
        format!(
            "newer information (valid from {}) from '{}' (trust {:.2}) supersedes #{} '{}'; old value kept as history",
            d10(&c.valid_from),
            c.source,
            c.trust,
            cur.id,
            cur.value
        ),
    )
}

/// Columns needed to insert a fact.
struct NewFact<'a> {
    status: &'a str,
    verdict: Verdict,
    reason: &'a str,
    confidence: f64,
    valid_to: Option<&'a str>,
}

fn insert_fact(
    tx: &Connection,
    c: &NormClaim,
    nf: NewFact,
    agent: &str,
    channel: &str,
) -> Res<i64> {
    let t = db::now();
    tx.execute(
        "INSERT INTO facts(subject,attribute,value,context,valid_from,valid_to,recorded_at,last_verified,
                           source,agent,channel,trust,confidence,corroborations,status,superseded_by,verdict,reason,note)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?5,?8,?9,?10,?11,?12,0,?13,NULL,?14,?15,NULL)",
        params![
            c.subject,
            c.attribute,
            c.value,
            c.context,
            c.valid_from,
            nf.valid_to,
            t,
            c.source,
            agent,
            channel,
            c.trust,
            nf.confidence,
            nf.status,
            nf.verdict.as_str(),
            nf.reason
        ],
    )?;
    let id = tx.last_insert_rowid();
    if let Some(sh) = crate::privacy::scan_in_context(&c.attribute, &c.value) {
        tx.execute(
            "UPDATE facts SET pii=?2, redacted=?3 WHERE id=?1",
            params![id, sh.kinds.join(","), sh.redacted],
        )?;
    }
    for (s, a, ctx) in &c.deps {
        tx.execute(
            "INSERT INTO deps(fact_id,dep_subject,dep_attribute,dep_context) VALUES(?1,?2,?3,?4)",
            params![id, s, a, ctx],
        )?;
    }
    Ok(id)
}

/// Reject quarantined claims in the same slot/context that disagree with `truth`.
fn refute_quarantined(
    tx: &Connection,
    c: &NormClaim,
    truth: &str,
    by: i64,
    who: (&str, &str),
) -> Res<Vec<i64>> {
    let q = db::facts_where(
        tx,
        "subject=?1 AND attribute=?2 AND context=?3 AND status='quarantined' ORDER BY id",
        &[&c.subject, &c.attribute, &c.context],
    )?;
    let mut out = vec![];
    for f in q.iter().filter(|f| !values_equal(&f.value, truth)) {
        let note = format!(
            "refuted by trusted evidence #{by}; source '{}' penalised",
            f.source
        );
        tx.execute(
            "UPDATE facts SET status='rejected', note=?2 WHERE id=?1",
            params![f.id, note],
        )?;
        db::penalize_source(tx, &f.source)?;
        db::log_event(
            tx,
            who.0,
            who.1,
            "reject",
            "{}",
            Some("REJECT"),
            Some(f.id),
            Some(&note),
        )?;
        out.push(f.id);
    }
    Ok(out)
}

/// Mark every fact that (transitively) depends on the changed slot as `stale`.
fn cascade(tx: &Connection, c: &NormClaim, new_id: i64, who: (&str, &str)) -> Res<Vec<i64>> {
    let mut stale = vec![];
    let mut seen: HashSet<(String, String, String)> = HashSet::new();
    let mut queue: VecDeque<(String, String, String, String)> = VecDeque::new();
    let root = format!(
        "upstream {}.{}@{} changed to '{}' (#{new_id}); needs re-verification",
        c.subject, c.attribute, c.context, c.value
    );
    queue.push_back((
        c.subject.clone(),
        c.attribute.clone(),
        c.context.clone(),
        root,
    ));
    while let Some((s, a, ctx, note)) = queue.pop_front() {
        if !seen.insert((s.clone(), a.clone(), ctx.clone())) {
            continue;
        }
        let dependents: Vec<Fact> = db::facts_where(
            tx,
            "status='current' AND id IN (SELECT fact_id FROM deps
               WHERE dep_subject=?1 AND dep_attribute=?2 AND dep_context=?3) ORDER BY id",
            &[&s, &a, &ctx],
        )?;
        for f in dependents {
            tx.execute(
                "UPDATE facts SET status='stale', note=?2 WHERE id=?1",
                params![f.id, note],
            )?;
            db::log_event(
                tx,
                who.0,
                who.1,
                "cascade",
                "{}",
                Some("STALE"),
                Some(f.id),
                Some(&note),
            )?;
            stale.push(f.id);
            let next = format!(
                "depends on #{} {} which became stale ({}); needs re-verification",
                f.id,
                f.slot(),
                note
            );
            queue.push_back((f.subject, f.attribute, f.context, next));
        }
    }
    Ok(stale)
}

/// Validate and normalise a claim; resolves attribute schema and learned source trust.
pub fn normalize(conn: &Connection, claim: &Claim, agent: &str) -> Res<NormClaim> {
    if claim.subject.trim().is_empty()
        || claim.attribute.trim().is_empty()
        || claim.value.trim().is_empty()
    {
        return Err("subject, attribute and value are required".into());
    }
    if let Some(t) = claim.trust {
        if !(0.0..=1.0).contains(&t) || t.is_nan() {
            return Err(format!("trust must be between 0 and 1 (got {t})").into());
        }
    }
    if let Some(h) = claim.half_life_days {
        if h <= 0.0 || h.is_nan() {
            return Err(format!("half_life_days must be > 0 (got {h})").into());
        }
    }
    let subject = norm_key(&claim.subject);
    let attribute = norm_key(&claim.attribute);
    let context = claim
        .context
        .as_deref()
        .map(norm_key)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "global".into());
    let valid_from = norm_time(claim.valid_from.as_deref())?;
    let source = claim
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(agent)
        .to_string();
    let mut deps = vec![];
    for d in &claim.depends_on {
        match parse_slot(d, &context) {
            Some(x) if x.0 == subject && x.1 == attribute && x.2 == context => {
                return Err(format!("a fact cannot depend on its own slot ('{d}')").into())
            }
            Some(x) => deps.push(x),
            None => {
                return Err(
                    format!("bad depends_on '{d}' (use subject.attribute[@context])").into(),
                )
            }
        }
    }
    if claim.multi || claim.half_life_days.is_some() {
        db::upsert_attr(conn, &attribute, claim.multi, claim.half_life_days)?;
    }
    let multi = claim.multi
        || db::attr(conn, &attribute)?
            .map(|a| a.cardinality == "multi")
            .unwrap_or(false);
    let trust = db::source_trust(conn, &source, claim.trust)?;
    Ok(NormClaim {
        subject,
        attribute,
        value: claim.value.trim().to_string(),
        context,
        valid_from,
        source,
        trust,
        deps,
        multi,
    })
}

/// Ingest one claim: normalise → decide → apply (one transaction) → audit log.
///
/// Blocked agents are refused (and the refusal is audited).
pub fn remember(conn: &Connection, claim: &Claim, agent: &str, channel: &str) -> Res<Outcome> {
    db::guard(conn, agent, channel, "remember")?;
    apply(conn, claim, agent, channel, true)
}

/// Dry run: what *would* happen to this claim? Runs the full pipeline inside a
/// transaction and rolls it back, so nothing (not even the audit log) changes.
pub fn preview(conn: &Connection, claim: &Claim, agent: &str, channel: &str) -> Res<Outcome> {
    apply(conn, claim, agent, channel, false)
}

/// A human decision on a quarantined or stale fact, made from the console.
///
/// * `accept` re-asserts the fact as an authoritative reviewer (trust 0.99):
///   a quarantined claim is promoted through the normal decision table, and a
///   stale fact is re-verified. Learned trust and the audit log update as usual.
/// * reject marks a quarantined claim `rejected` and penalises its source.
pub fn review(conn: &Connection, id: i64, accept: bool, reviewer: &str) -> Res<Outcome> {
    let f = db::fact(conn, id)?.ok_or_else(|| format!("no fact #{id}"))?;
    if !matches!(f.status.as_str(), "quarantined" | "stale") {
        return Err(format!(
            "fact #{id} is {}, only quarantined or stale facts can be reviewed",
            f.status
        )
        .into());
    }
    if accept {
        let claim = Claim {
            subject: f.subject.clone(),
            attribute: f.attribute.clone(),
            value: f.value.clone(),
            context: Some(f.context.clone()),
            valid_from: Some(if f.status == "stale" {
                db::now()
            } else {
                f.valid_from.clone()
            }),
            source: Some(format!("review:{reviewer}")),
            trust: Some(0.99),
            depends_on: vec![],
            multi: false,
            half_life_days: None,
        };
        let o = remember(conn, &claim, reviewer, "console")?;
        // A late (past) claim is backfilled rather than promoted: close the quarantine explicitly.
        if f.status == "quarantined" && o.fact_id != id {
            conn.execute(
                "UPDATE facts SET status='merged', superseded_by=?2, note=?3 WHERE id=?1 AND status='quarantined'",
                params![id, o.fact_id, format!("accepted by reviewer '{reviewer}' into #{}", o.fact_id)],
            )?;
            db::reward_source(conn, &f.source)?;
        }
        Ok(o)
    } else {
        if f.status != "quarantined" {
            return Err(format!(
                "fact #{id} is stale; re-verify it or remember a new value instead"
            )
            .into());
        }
        let tx = db::write_tx(conn)?;
        let reason = format!(
            "rejected by reviewer '{reviewer}'; source '{}' penalised",
            f.source
        );
        tx.execute(
            "UPDATE facts SET status='rejected', note=?2 WHERE id=?1",
            params![id, reason],
        )?;
        db::penalize_source(&tx, &f.source)?;
        db::touch_agent(&tx, reviewer, "console")?;
        db::log_event(
            &tx,
            reviewer,
            "console",
            "review",
            &format!("{{\"reject\":{id}}}"),
            Some("REJECT"),
            Some(id),
            Some(&reason),
        )?;
        tx.commit()?;
        Ok(Outcome {
            verdict: Verdict::Quarantine,
            fact_id: id,
            slot: f.slot(),
            value: f.value.clone(),
            reason,
            trust: f.trust,
            cascaded_stale: vec![],
            rejected: vec![id],
            promoted: vec![],
            superseded: None,
        })
    }
}

fn apply(
    conn: &Connection,
    claim: &Claim,
    agent: &str,
    channel: &str,
    commit: bool,
) -> Res<Outcome> {
    let tx = db::write_tx(conn)?;
    db::touch_agent(&tx, agent, channel)?;
    let c = normalize(&tx, claim, agent)?;
    let slot = db::facts_where(
        &tx,
        "subject=?1 AND attribute=?2 ORDER BY valid_from, id",
        &[&c.subject, &c.attribute],
    )?;
    let dec = decide(&c, &slot);
    let who = (agent, channel);
    let by_id = |id: i64| slot.iter().find(|f| f.id == id).expect("target from slot");
    let mut out = Outcome {
        verdict: dec.verdict,
        fact_id: 0,
        slot: format!("{}.{}@{}", c.subject, c.attribute, c.context),
        value: c.value.clone(),
        reason: dec.reason.clone(),
        trust: c.trust,
        cascaded_stale: vec![],
        rejected: vec![],
        promoted: dec.promoted.clone(),
        superseded: None,
    };
    let nf = |status, confidence, valid_to| NewFact {
        status,
        verdict: dec.verdict,
        reason: &dec.reason,
        confidence,
        valid_to,
    };

    match dec.verdict {
        Verdict::New | Verdict::Coexist => {
            out.fact_id = insert_fact(&tx, &c, nf("current", c.trust, None), agent, channel)?;
        }
        Verdict::Quarantine => {
            out.fact_id = insert_fact(&tx, &c, nf("quarantined", c.trust, None), agent, channel)?;
        }
        Verdict::Backfill => {
            if let Some(h) = dec.split {
                tx.execute(
                    "UPDATE facts SET valid_to=?2, note=?3 WHERE id=?1",
                    params![
                        h,
                        c.valid_from,
                        format!(
                            "interval split by late information at {}",
                            d10(&c.valid_from)
                        )
                    ],
                )?;
            }
            out.fact_id = insert_fact(
                &tx,
                &c,
                nf("historical", c.trust, dec.valid_to.as_deref()),
                agent,
                channel,
            )?;
        }
        Verdict::Duplicate => {
            let target = by_id(dec.target.expect("duplicate has target"));
            let independent = target.source != c.source;
            let was_stale = target.status == "stale";
            let note = if was_stale {
                Some(format!(
                    "re-verified by '{}' after upstream change",
                    c.source
                ))
            } else {
                target.note.clone()
            };
            let new_status = if was_stale {
                "current"
            } else {
                target.status.as_str()
            };
            if independent {
                tx.execute(
                    "UPDATE facts SET corroborations=corroborations+1,
                         confidence=MIN(0.99, confidence + (1-confidence)*?2*0.5),
                         last_verified=MAX(last_verified, ?3), status=?4, note=?5 WHERE id=?1",
                    params![target.id, c.trust, c.valid_from, new_status, note],
                )?;
                db::reward_source(&tx, &c.source)?;
                db::reward_source(&tx, &target.source)?;
            } else {
                tx.execute(
                    "UPDATE facts SET last_verified=MAX(last_verified, ?2), status=?3, note=?4 WHERE id=?1",
                    params![target.id, c.valid_from, new_status, note],
                )?;
                out.reason = format!(
                    "re-verified by the same source '{}' (not independent corroboration)",
                    c.source
                );
            }
            out.fact_id = target.id;
            if !c.multi && matches!(target.status.as_str(), "current" | "stale") {
                out.rejected = refute_quarantined(&tx, &c, &target.value, target.id, who)?;
            }
        }
        Verdict::Modify | Verdict::Replace => {
            let tid = dec.target.expect("replace has target");
            let mut conf = c.trust;
            if !dec.promoted.is_empty() {
                let mut miss = 1.0 - c.trust;
                for q in slot.iter().filter(|q| dec.promoted.contains(&q.id)) {
                    miss *= 1.0 - q.trust;
                }
                conf = (1.0 - miss).min(0.99);
            }
            let new_id = insert_fact(&tx, &c, nf("current", conf, None), agent, channel)?;
            tx.execute(
                "UPDATE facts SET status='historical', valid_to=?2, superseded_by=?3 WHERE id=?1",
                params![tid, c.valid_from, new_id],
            )?;
            for pid in &dec.promoted {
                tx.execute(
                    "UPDATE facts SET status='merged', superseded_by=?2, note=?3 WHERE id=?1",
                    params![
                        pid,
                        new_id,
                        format!("promoted: corroborated into #{new_id}")
                    ],
                )?;
                db::reward_source(&tx, &by_id(*pid).source)?;
            }
            if !dec.promoted.is_empty() {
                db::reward_source(&tx, &c.source)?;
            }
            out.fact_id = new_id;
            out.superseded = Some(tid);
            out.rejected = refute_quarantined(&tx, &c, &c.value, new_id, who)?;
            out.cascaded_stale = cascade(&tx, &c, new_id, who)?;
        }
    }

    let input = serde_json::to_string(claim).unwrap_or_default();
    db::log_event(
        &tx,
        agent,
        channel,
        "remember",
        &input,
        Some(dec.verdict.as_str()),
        Some(out.fact_id),
        Some(&out.reason),
    )?;
    if commit {
        tx.commit()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(value: &str, ctx: &str, at: &str, trust: f64) -> NormClaim {
        NormClaim {
            subject: "s".into(),
            attribute: "a".into(),
            value: value.into(),
            context: ctx.into(),
            valid_from: format!("{at}T00:00:00Z"),
            source: "src".into(),
            trust,
            deps: vec![],
            multi: false,
        }
    }

    fn fact(
        id: i64,
        value: &str,
        ctx: &str,
        from: &str,
        to: Option<&str>,
        status: &str,
        trust: f64,
    ) -> Fact {
        Fact {
            id,
            subject: "s".into(),
            attribute: "a".into(),
            value: value.into(),
            context: ctx.into(),
            valid_from: format!("{from}T00:00:00Z"),
            valid_to: to.map(|t| format!("{t}T00:00:00Z")),
            recorded_at: String::new(),
            last_verified: String::new(),
            source: "other".into(),
            agent: "a".into(),
            channel: "test".into(),
            trust,
            confidence: trust,
            corroborations: 0,
            status: status.into(),
            superseded_by: None,
            verdict: "NEW".into(),
            reason: String::new(),
            note: None,
            pii: None,
            redacted: None,
        }
    }

    #[test]
    fn decision_table() {
        let cur = fact(1, "3.10", "prod", "2026-01-10", None, "current", 0.9);
        let slot = vec![cur.clone()];
        let v = |c: NormClaim, s: &[Fact]| decide(&c, s).verdict;
        assert_eq!(
            v(norm("3.10", "prod", "2026-02-01", 0.9), &[]),
            Verdict::New
        );
        assert_eq!(
            v(norm("3.10", "prod", "2026-02-01", 0.7), &slot),
            Verdict::Duplicate
        );
        assert_eq!(
            v(norm("3.10.2", "prod", "2026-02-01", 0.9), &slot),
            Verdict::Modify
        );
        assert_eq!(
            v(norm("3.12", "prod", "2026-03-01", 0.9), &slot),
            Verdict::Replace
        );
        assert_eq!(
            v(norm("3.11", "staging", "2026-03-01", 0.5), &slot),
            Verdict::Coexist
        );
        assert_eq!(
            v(norm("3.9", "prod", "2025-11-01", 0.7), &slot),
            Verdict::Backfill
        );
        assert_eq!(
            v(norm("2.7", "prod", "2026-03-01", 0.3), &slot),
            Verdict::Quarantine
        );
    }

    #[test]
    fn backfill_splits_covering_history() {
        let slot = vec![
            fact(
                1,
                "A",
                "g",
                "2026-01-01",
                Some("2026-03-01"),
                "historical",
                0.8,
            ),
            fact(2, "B", "g", "2026-03-01", None, "current", 0.8),
        ];
        let d = decide(&norm("X", "g", "2026-02-01", 0.8), &slot);
        assert_eq!(d.verdict, Verdict::Backfill);
        assert_eq!(d.split, Some(1));
        assert_eq!(d.valid_to.as_deref(), Some("2026-03-01T00:00:00Z"));
        // same value as the covering historical fact = corroboration of history
        assert_eq!(
            decide(&norm("A", "g", "2026-02-01", 0.8), &slot).verdict,
            Verdict::Duplicate
        );
        // low-trust rewrite of history is quarantined
        assert_eq!(
            decide(&norm("Z", "g", "2026-02-01", 0.3), &slot).verdict,
            Verdict::Quarantine
        );
        // conflicting account of the very same instant is quarantined
        assert_eq!(
            decide(&norm("Y", "g", "2026-01-01", 0.9), &slot).verdict,
            Verdict::Quarantine
        );
    }

    #[test]
    fn deterministic_decision() {
        let slot = vec![fact(1, "1", "g", "2026-01-01", None, "current", 0.8)];
        let c = norm("2", "g", "2026-02-01", 0.8);
        let (a, b) = (decide(&c, &slot), decide(&c, &slot));
        assert_eq!(a.verdict, b.verdict);
        assert_eq!(a.reason, b.reason);
    }

    #[test]
    fn helpers() {
        assert!(is_refinement("3.12", "3.12.4"));
        assert!(is_refinement("ubuntu", "ubuntu-22.04"));
        assert!(!is_refinement("3.1", "3.12"));
        assert_eq!(norm_key(" Server-A  x"), "server_a__x");
        assert_eq!(
            norm_time(Some("2026-03-04")).unwrap(),
            "2026-03-04T00:00:00Z"
        );
        assert_eq!(
            norm_time(Some("2026-03-04T10:00:00+05:30")).unwrap(),
            "2026-03-04T04:30:00Z"
        );
        assert!(norm_time(Some("yesterday")).is_err());
        assert_eq!(
            parse_slot("Server A.Python Version@Prod", "global"),
            Some(("server_a".into(), "python_version".into(), "prod".into()))
        );
        assert_eq!(parse_slot("nodot", "g"), None);
    }
}
