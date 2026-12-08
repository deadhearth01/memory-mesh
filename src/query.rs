//! Retrieval: context-aware, temporal ("as of"), confidence-decayed, explainable.

use crate::db::{self, Fact, Res};
use crate::engine::{norm_key, norm_time};
use rusqlite::Connection;
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Serialize)]
/// One believed value returned by [`recall`].
pub struct Answer {
    /// The fact.
    pub fact: Fact,
    /// confidence after volatility decay (half-life of the attribute)
    pub effective_confidence: f64,
    /// Stale, or confidence decayed below 0.4.
    pub needs_reverification: bool,
}

#[derive(Debug, Clone, Serialize)]
/// Result of [`recall`].
pub struct Recall {
    /// Queried slot (`*` = all contexts).
    pub slot: String,
    /// Time-travel instant, if any.
    pub as_of: Option<String>,
    /// Believed values, most confident first.
    pub answers: Vec<Answer>,
    /// Every fact in the slot (lineage).
    pub history: Vec<Fact>,
    /// Stale / decayed / quarantined warnings.
    pub warnings: Vec<String>,
}

fn days_between(a: &str, b: &str) -> f64 {
    let p = |s: &str| {
        chrono::DateTime::parse_from_rfc3339(s)
            .map(|d| d.timestamp())
            .unwrap_or(0)
    };
    ((p(b) - p(a)) as f64 / 86400.0).max(0.0)
}

/// Confidence after half-life decay since the latest evidence, and whether re-verification is needed.
pub fn decay(c: &Connection, f: &Fact) -> Res<(f64, bool)> {
    let hl = db::attr(c, &f.attribute)?.and_then(|a| a.half_life_days);
    let base_t = if f.last_verified > f.valid_from {
        &f.last_verified
    } else {
        &f.valid_from
    };
    let eff = match hl {
        Some(h) if h > 0.0 => f.confidence * 0.5f64.powf(days_between(base_t, &db::now()) / h),
        _ => f.confidence,
    };
    Ok((eff, f.status == "stale" || eff < 0.4))
}

/// What is believed about `subject.attribute`, optionally within a context and as of a past instant.
pub fn recall(
    c: &Connection,
    subject: &str,
    attribute: &str,
    context: Option<&str>,
    as_of: Option<&str>,
) -> Res<Recall> {
    let s = norm_key(subject);
    let a = norm_key(attribute);
    let ctx = context.map(norm_key);
    let as_of_n = match as_of {
        Some(t) if !t.trim().is_empty() && t != "now" => Some(norm_time(Some(t))?),
        _ => None,
    };
    let mut all = db::facts_where(
        c,
        "subject=?1 AND attribute=?2 ORDER BY valid_from",
        &[&s, &a],
    )?;
    if let Some(cx) = &ctx {
        all.retain(|f| &f.context == cx);
    }
    let mut answers = vec![];
    let mut warnings = vec![];
    for f in &all {
        let pick = match &as_of_n {
            None => f.status == "current" || f.status == "stale",
            Some(t) => {
                matches!(f.status.as_str(), "current" | "stale" | "historical")
                    && f.valid_from.as_str() <= t.as_str()
                    && f.valid_to
                        .as_deref()
                        .map(|e| e > t.as_str())
                        .unwrap_or(true)
            }
        };
        if pick {
            let (eff, rv) = decay(c, f)?;
            if as_of_n.is_none() && f.status == "stale" {
                warnings.push(format!(
                    "#{} '{}' is STALE: {}",
                    f.id,
                    f.shared_value(),
                    f.note.clone().unwrap_or_default()
                ));
            } else if as_of_n.is_none() && rv {
                warnings.push(format!(
                    "#{} '{}' confidence decayed to {:.2}; re-verify",
                    f.id,
                    f.shared_value(),
                    eff
                ));
            }
            answers.push(Answer {
                fact: f.clone(),
                effective_confidence: eff,
                needs_reverification: rv && as_of_n.is_none(),
            });
        }
        if f.status == "quarantined" {
            warnings.push(format!(
                "unverified claim '{}' from '{}' (trust {:.2}) is quarantined, not believed",
                f.shared_value(),
                f.source,
                f.trust
            ));
        }
    }
    answers.sort_by(|x, y| {
        y.effective_confidence
            .partial_cmp(&x.effective_confidence)
            .unwrap()
    });
    Ok(Recall {
        slot: format!("{s}.{a}@{}", ctx.unwrap_or_else(|| "*".into())),
        as_of: as_of_n,
        answers,
        history: all,
        warnings,
    })
}

/// Render a [`Recall`] as text; `redact` serves Parda-redacted values (what cloud agents see).
pub fn render_recall(r: &Recall, redact: bool) -> String {
    let v = |f: &Fact| {
        if redact {
            f.shared_value().to_string()
        } else {
            f.value.clone()
        }
    };
    let mut s = format!(
        "{}  ({})\n",
        r.slot,
        r.as_of
            .as_deref()
            .map(|t| format!("as of {}", &t[..10]))
            .unwrap_or("now".into())
    );
    if r.answers.is_empty() {
        s.push_str("  (no belief for this slot/time)\n");
    }
    for a in &r.answers {
        let f = &a.fact;
        s.push_str(&format!(
            "  => {}  [{}] @{}  confidence {:.2}{}  | source '{}' (trust {:.2}) via {}/{} | valid {} -> {}{}\n",
            v(f),
            f.status,
            f.context,
            a.effective_confidence,
            if f.corroborations > 0 { format!(" ({} corroborations)", f.corroborations) } else { String::new() },
            f.source,
            f.trust,
            f.agent,
            f.channel,
            &f.valid_from[..10],
            f.valid_to.as_deref().map(|t| &t[..10]).unwrap_or("now"),
            f.pii.as_deref().map(|k| format!("  [PII shielded: {k}]")).unwrap_or_default()
        ));
    }
    if !r.history.is_empty() {
        s.push_str("  timeline:\n");
        for f in &r.history {
            s.push_str(&format!(
                "    #{:<4} {:<11} {:<24} @{:<10} {} -> {:<10}  {}\n",
                f.id,
                f.status,
                v(f),
                f.context,
                &f.valid_from[..10],
                f.valid_to.as_deref().map(|t| &t[..10]).unwrap_or("now"),
                f.verdict
            ));
        }
    }
    for w in &r.warnings {
        s.push_str(&format!("  ! {w}\n"));
    }
    s
}

/// Current facts whose subject/attribute/value/context contains `q`.
pub fn search(c: &Connection, q: &str) -> Res<Vec<Fact>> {
    let like = format!("%{}%", q.trim().to_lowercase());
    db::facts_where(
        c,
        "status IN ('current','stale') AND (lower(subject) LIKE ?1 OR lower(attribute) LIKE ?1 OR lower(value) LIKE ?1 OR lower(context) LIKE ?1) ORDER BY subject, attribute, context",
        &[&like],
    )
}

/// Explain a fact: provenance, lineage, dependencies, dependents and audit events (JSON).
pub fn why(c: &Connection, id: i64) -> Res<Value> {
    let f = db::fact(c, id)?.ok_or_else(|| format!("fact #{id} not found"))?;
    // whole lineage in this slot+context, ordered in valid time
    let lineage = db::facts_where(
        c,
        "subject=?1 AND attribute=?2 AND context=?3 ORDER BY valid_from, id",
        &[&f.subject, &f.attribute, &f.context],
    )?;
    let deps = db::deps_of(c, id)?;
    let mut dep_facts = vec![];
    for d in &deps {
        let cur = db::facts_where(
            c,
            "subject=?1 AND attribute=?2 AND context=?3 AND status IN ('current','stale')",
            &[&d.subject, &d.attribute, &d.context],
        )?;
        dep_facts.push(
            json!({"slot": format!("{}.{}@{}", d.subject, d.attribute, d.context), "current": cur}),
        );
    }
    let mut st = c.prepare("SELECT DISTINCT fact_id FROM deps WHERE dep_subject=?1 AND dep_attribute=?2 AND dep_context=?3")?;
    let dependent_ids: Vec<i64> = st
        .query_map([&f.subject, &f.attribute, &f.context], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    let mut dependents = vec![];
    for d in dependent_ids {
        if let Some(x) = db::fact(c, d)? {
            dependents.push(x);
        }
    }
    let src = db::sources(c)?.into_iter().find(|s| s.name == f.source);
    let (eff, rv) = decay(c, &f)?;
    Ok(json!({
        "fact": f,
        "effective_confidence": eff,
        "needs_reverification": rv,
        "source": src,
        "lineage": lineage,
        "depends_on": dep_facts,
        "dependents": dependents,
        "events": db::events_for_fact(c, id)?,
    }))
}

/// Render a [`why`] explanation as text.
pub fn render_why(v: &Value) -> String {
    let f = &v["fact"];
    let mut s = format!(
        "#{} {}.{}@{} = '{}'\n  status      {}\n  verdict     {} — {}\n",
        f["id"],
        f["subject"].as_str().unwrap_or(""),
        f["attribute"].as_str().unwrap_or(""),
        f["context"].as_str().unwrap_or(""),
        f["value"].as_str().unwrap_or(""),
        f["status"].as_str().unwrap_or(""),
        f["verdict"].as_str().unwrap_or(""),
        f["reason"].as_str().unwrap_or("")
    );
    if let Some(n) = f["note"].as_str() {
        s.push_str(&format!("  note        {n}\n"));
    }
    s.push_str(&format!(
        "  provenance  source '{}' (learned trust {:.2}) · written by agent '{}' via {} · recorded {}\n",
        f["source"].as_str().unwrap_or(""),
        v["source"]["trust"].as_f64().unwrap_or(0.0),
        f["agent"].as_str().unwrap_or(""),
        f["channel"].as_str().unwrap_or(""),
        f["recorded_at"].as_str().unwrap_or("")
    ));
    s.push_str(&format!(
        "  validity    {} -> {}\n  confidence  {:.2} (effective {:.2}), corroborations {}\n",
        f["valid_from"].as_str().unwrap_or(""),
        f["valid_to"].as_str().unwrap_or("now"),
        f["confidence"].as_f64().unwrap_or(0.0),
        v["effective_confidence"].as_f64().unwrap_or(0.0),
        f["corroborations"]
    ));
    if let Some(p) = f["pii"].as_str() {
        s.push_str(&format!(
            "  privacy     PII detected by parda: {p}; cloud agents see '{}'\n",
            f["redacted"].as_str().unwrap_or("")
        ));
    }
    s.push_str("  lineage (valid time):\n");
    for l in v["lineage"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "    {} #{:<4} {:<11} '{}'  {} -> {}  [{} by {}]\n",
            if l["id"] == f["id"] { "*" } else { " " },
            l["id"],
            l["status"].as_str().unwrap_or(""),
            l["value"].as_str().unwrap_or(""),
            &l["valid_from"].as_str().unwrap_or("          ")[..10],
            l["valid_to"].as_str().map(|t| &t[..10]).unwrap_or("now"),
            l["verdict"].as_str().unwrap_or(""),
            l["source"].as_str().unwrap_or("")
        ));
    }
    for d in v["depends_on"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  depends on  {}\n",
            d["slot"].as_str().unwrap_or("")
        ));
    }
    for d in v["dependents"].as_array().into_iter().flatten() {
        s.push_str(&format!(
            "  required by #{} {}.{} [{}]\n",
            d["id"],
            d["subject"].as_str().unwrap_or(""),
            d["attribute"].as_str().unwrap_or(""),
            d["status"].as_str().unwrap_or("")
        ));
    }
    s
}

/// Counts by status and verdict, plus configuration.
pub fn stats(c: &Connection) -> Res<Value> {
    let count = |sql: &str| -> Res<i64> { Ok(c.query_row(sql, [], |r| r.get(0))?) };
    let mut by_verdict = serde_json::Map::new();
    let mut st = c.prepare(
        "SELECT verdict, COUNT(*) FROM events WHERE verdict IS NOT NULL GROUP BY verdict",
    )?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (k, n) = row?;
        by_verdict.insert(k, json!(n));
    }
    let mut by_status = serde_json::Map::new();
    let mut st = c.prepare("SELECT status, COUNT(*) FROM facts GROUP BY status")?;
    for row in st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (k, n) = row?;
        by_status.insert(k, json!(n));
    }
    Ok(json!({
        "facts": count("SELECT COUNT(*) FROM facts")?,
        "entities": count("SELECT COUNT(DISTINCT subject) FROM facts")?,
        "events": count("SELECT COUNT(*) FROM events")?,
        "agents": count("SELECT COUNT(DISTINCT name) FROM agents")?,
        "pii_shielded": count("SELECT COUNT(*) FROM facts WHERE pii IS NOT NULL")?,
        "by_status": by_status,
        "by_verdict": by_verdict,
        "privacy": crate::privacy::status(),
        "db": db::db_path().display().to_string(),
    }))
}

/// Everything the web UI needs in one call.
pub fn state(c: &Connection) -> Res<Value> {
    let facts = db::facts_where(c, "1=1 ORDER BY id", &[])?;
    let mut fx = vec![];
    for f in facts {
        let (eff, rv) = decay(c, &f)?;
        let mut v = serde_json::to_value(&f)?;
        v["effective_confidence"] = json!(eff);
        v["needs_reverification"] = json!(rv);
        fx.push(v);
    }
    Ok(json!({
        "facts": fx,
        "deps": db::all_deps(c)?,
        "events": db::events(c, 500)?,
        "agents": db::agents(c)?,
        "sources": db::sources(c)?,
        "attrs": db::attrs(c)?,
        "stats": stats(c)?,
    }))
}
