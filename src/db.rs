//! Storage layer: SQLite (WAL) with bitemporal facts, dependency edges,
//! an append-only event log, agent registry and learned source trust.

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::Serialize;
use std::error::Error;
use std::path::PathBuf;
use std::time::Duration;

/// Crate-wide result type.
pub type Res<T> = Result<T, Box<dyn Error>>;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS facts(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  subject TEXT NOT NULL, attribute TEXT NOT NULL, value TEXT NOT NULL, context TEXT NOT NULL,
  valid_from TEXT NOT NULL, valid_to TEXT,
  recorded_at TEXT NOT NULL, last_verified TEXT NOT NULL,
  source TEXT NOT NULL, agent TEXT NOT NULL, channel TEXT NOT NULL,
  trust REAL NOT NULL, confidence REAL NOT NULL, corroborations INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL, superseded_by INTEGER,
  verdict TEXT NOT NULL, reason TEXT NOT NULL, note TEXT,
  pii TEXT, redacted TEXT
);
CREATE INDEX IF NOT EXISTS idx_facts_slot ON facts(subject, attribute, context);
CREATE INDEX IF NOT EXISTS idx_facts_status ON facts(status);
CREATE TABLE IF NOT EXISTS deps(
  fact_id INTEGER NOT NULL, dep_subject TEXT NOT NULL, dep_attribute TEXT NOT NULL, dep_context TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_deps_slot ON deps(dep_subject, dep_attribute, dep_context);
CREATE INDEX IF NOT EXISTS idx_deps_fact ON deps(fact_id);
CREATE TABLE IF NOT EXISTS events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, ts TEXT NOT NULL, agent TEXT NOT NULL, channel TEXT NOT NULL,
  action TEXT NOT NULL, input TEXT NOT NULL, verdict TEXT, fact_id INTEGER, reason TEXT
);
CREATE TABLE IF NOT EXISTS agents(
  name TEXT NOT NULL, channel TEXT NOT NULL, first_seen TEXT NOT NULL, last_seen TEXT NOT NULL,
  ops INTEGER NOT NULL DEFAULT 0, PRIMARY KEY(name, channel)
);
CREATE TABLE IF NOT EXISTS sources(name TEXT PRIMARY KEY, alpha REAL NOT NULL, beta REAL NOT NULL);
CREATE TABLE IF NOT EXISTS attrs(
  attribute TEXT PRIMARY KEY, cardinality TEXT NOT NULL DEFAULT 'single', half_life_days REAL
);
"#;

/// Database location: `$MEMORYMESH_DB`, else `~/.memorymesh/mesh.db` (created on demand).
pub fn db_path() -> PathBuf {
    if let Ok(p) = std::env::var("MEMORYMESH_DB") {
        return PathBuf::from(p);
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".into());
    let dir = PathBuf::from(home).join(".memorymesh");
    let _ = std::fs::create_dir_all(&dir);
    dir.join("mesh.db")
}

/// Open (and migrate) the on-disk database.
pub fn open() -> Res<Connection> {
    open_at(&db_path())
}

/// Open (and migrate) a database file at an explicit path.
pub fn open_at(path: &std::path::Path) -> Res<Connection> {
    let c = Connection::open(path)?;
    init(&c)?;
    Ok(c)
}

/// Begin a write transaction that takes the write lock up front (`BEGIN IMMEDIATE`),
/// so concurrent writers (several agents, the console) wait on the busy timeout
/// instead of failing with `SQLITE_BUSY` when a read lock is upgraded.
pub fn write_tx(c: &Connection) -> Res<rusqlite::Transaction<'_>> {
    Ok(rusqlite::Transaction::new_unchecked(
        c,
        rusqlite::TransactionBehavior::Immediate,
    )?)
}

/// Open a fresh in-memory database (tests, benchmarks).
pub fn open_memory() -> Res<Connection> {
    let c = Connection::open_in_memory()?;
    init(&c)?;
    Ok(c)
}

fn init(c: &Connection) -> Res<()> {
    c.busy_timeout(Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    c.execute_batch(SCHEMA)?;
    // Migrations for databases created by earlier versions.
    let has_blocked: bool = c
        .prepare("SELECT 1 FROM pragma_table_info('agents') WHERE name='blocked'")?
        .exists([])?;
    if !has_blocked {
        c.execute_batch("ALTER TABLE agents ADD COLUMN blocked INTEGER NOT NULL DEFAULT 0;")?;
    }
    c.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_facts_pii ON facts(id) WHERE redacted IS NOT NULL;",
    )?;
    Ok(())
}

/// Current UTC time as RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`); lexicographically sortable.
pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

#[derive(Debug, Clone, Serialize)]
/// One remembered fact. Facts are never deleted: they change `status` and gain `valid_to`.
pub struct Fact {
    /// Row id (shown as `#id`).
    pub id: i64,
    /// Normalised entity name, e.g. `server_a`.
    pub subject: String,
    /// Normalised property name, e.g. `python_version`.
    pub attribute: String,
    /// The value as supplied (raw; see `redacted` for the shareable form).
    pub value: String,
    /// Scope in which the fact holds (`prod`, `weekends`, `global` …).
    pub context: String,
    /// Valid time: when the fact became true.
    pub valid_from: String,
    /// Valid time: when it stopped being true (`None` = still true).
    pub valid_to: Option<String>,
    /// Transaction time: when MemoryMesh learned it.
    pub recorded_at: String,
    /// Time of the latest evidence (observation or re-confirmation); drives confidence decay.
    pub last_verified: String,
    /// Where the information came from (e.g. `ops-team`).
    pub source: String,
    /// Agent that wrote it (e.g. `claude-code`).
    pub agent: String,
    /// Channel used: `cli`, `mcp`, `http`.
    pub channel: String,
    /// Learned trust of `source` at ingest time (0..1).
    pub trust: f64,
    /// Belief strength (0..1), raised by independent corroboration.
    pub confidence: f64,
    /// Number of independent sources that confirmed it.
    pub corroborations: i64,
    /// `current` | `historical` | `stale` | `quarantined` | `rejected` | `merged`.
    pub status: String,
    /// Fact that replaced this one, if any.
    pub superseded_by: Option<i64>,
    /// Verdict given at ingest (`NEW`, `REPLACE`, …).
    pub verdict: String,
    /// Human-readable justification of the verdict.
    pub reason: String,
    /// Later status note (cascade, refutation, re-verification).
    pub note: Option<String>,
    /// PII kinds detected by the Parda privacy shield (comma separated)
    pub pii: Option<String>,
    /// Parda-redacted value, served to cloud agents instead of the raw value
    pub redacted: Option<String>,
}

/// Column list matching [`Fact::from_row`].
pub const FACT_COLS: &str = "id,subject,attribute,value,context,valid_from,valid_to,recorded_at,last_verified,source,agent,channel,trust,confidence,corroborations,status,superseded_by,verdict,reason,note,pii,redacted";

impl Fact {
    /// Map a `SELECT FACT_COLS` row into a [`Fact`].
    pub fn from_row(r: &Row) -> rusqlite::Result<Fact> {
        Ok(Fact {
            id: r.get(0)?,
            subject: r.get(1)?,
            attribute: r.get(2)?,
            value: r.get(3)?,
            context: r.get(4)?,
            valid_from: r.get(5)?,
            valid_to: r.get(6)?,
            recorded_at: r.get(7)?,
            last_verified: r.get(8)?,
            source: r.get(9)?,
            agent: r.get(10)?,
            channel: r.get(11)?,
            trust: r.get(12)?,
            confidence: r.get(13)?,
            corroborations: r.get(14)?,
            status: r.get(15)?,
            superseded_by: r.get(16)?,
            verdict: r.get(17)?,
            reason: r.get(18)?,
            note: r.get(19)?,
            pii: r.get(20)?,
            redacted: r.get(21)?,
        })
    }

    /// `subject.attribute@context`.
    pub fn slot(&self) -> String {
        format!("{}.{}@{}", self.subject, self.attribute, self.context)
    }

    /// Value safe to hand to a cloud agent (redacted if PII was detected).
    pub fn shared_value(&self) -> &str {
        self.redacted.as_deref().unwrap_or(&self.value)
    }
}

/// Fetch facts with an SQL `WHERE` clause (parameterised).
pub fn facts_where(c: &Connection, where_sql: &str, p: &[&dyn rusqlite::ToSql]) -> Res<Vec<Fact>> {
    let sql = format!("SELECT {FACT_COLS} FROM facts WHERE {where_sql}");
    let mut st = c.prepare(&sql)?;
    let rows = st.query_map(p, Fact::from_row)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Fetch one fact by id.
pub fn fact(c: &Connection, id: i64) -> Res<Option<Fact>> {
    Ok(facts_where(c, "id=?1", &[&id])?.into_iter().next())
}

#[derive(Debug, Clone, Serialize)]
/// A dependency edge: fact `fact_id` relies on slot `subject.attribute@context`.
pub struct Dep {
    /// Dependent fact.
    pub fact_id: i64,
    /// Upstream subject.
    pub subject: String,
    /// Upstream attribute.
    pub attribute: String,
    /// Upstream context.
    pub context: String,
}

/// All dependency edges.
pub fn all_deps(c: &Connection) -> Res<Vec<Dep>> {
    let mut st = c.prepare("SELECT fact_id,dep_subject,dep_attribute,dep_context FROM deps")?;
    let rows = st.query_map([], |r| {
        Ok(Dep {
            fact_id: r.get(0)?,
            subject: r.get(1)?,
            attribute: r.get(2)?,
            context: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Dependencies of one fact.
pub fn deps_of(c: &Connection, fact_id: i64) -> Res<Vec<Dep>> {
    Ok(all_deps(c)?
        .into_iter()
        .filter(|d| d.fact_id == fact_id)
        .collect())
}

#[derive(Debug, Clone, Serialize)]
/// One entry of the append-only audit log.
pub struct Event {
    /// Event id.
    pub id: i64,
    /// UTC timestamp.
    pub ts: String,
    /// Agent that triggered it.
    pub agent: String,
    /// Channel (`cli`, `mcp`, `http`).
    pub channel: String,
    /// `remember`, `recall`, `connect`, `cascade`, `reject` …
    pub action: String,
    /// Raw input (JSON) for replay/audit.
    pub input: String,
    /// Verdict, when the event changed memory.
    pub verdict: Option<String>,
    /// Fact affected.
    pub fact_id: Option<i64>,
    /// Justification.
    pub reason: Option<String>,
}

/// Append an event to the audit log.
#[allow(clippy::too_many_arguments)]
pub fn log_event(
    c: &Connection,
    agent: &str,
    channel: &str,
    action: &str,
    input: &str,
    verdict: Option<&str>,
    fact_id: Option<i64>,
    reason: Option<&str>,
) -> Res<()> {
    c.execute(
        "INSERT INTO events(ts,agent,channel,action,input,verdict,fact_id,reason) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![now(), agent, channel, action, input, verdict, fact_id, reason],
    )?;
    Ok(())
}

/// Most recent `limit` events, newest first.
pub fn events(c: &Connection, limit: i64) -> Res<Vec<Event>> {
    let mut st = c.prepare(
        "SELECT id,ts,agent,channel,action,input,verdict,fact_id,reason FROM events ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = st.query_map([limit], |r| {
        Ok(Event {
            id: r.get(0)?,
            ts: r.get(1)?,
            agent: r.get(2)?,
            channel: r.get(3)?,
            action: r.get(4)?,
            input: r.get(5)?,
            verdict: r.get(6)?,
            fact_id: r.get(7)?,
            reason: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// All events touching one fact.
pub fn events_for_fact(c: &Connection, fact_id: i64) -> Res<Vec<Event>> {
    Ok(events(c, 100_000)?
        .into_iter()
        .filter(|e| e.fact_id == Some(fact_id))
        .collect())
}

/// True when the agent (any channel) has been blocked from the console.
pub fn is_blocked(c: &Connection, name: &str) -> Res<bool> {
    Ok(
        c.prepare("SELECT 1 FROM agents WHERE name=?1 AND blocked<>0")?
            .exists([name])?,
    )
}

/// Block or unblock an agent on every channel. Returns how many rows changed.
pub fn set_agent_blocked(c: &Connection, name: &str, blocked: bool) -> Res<usize> {
    Ok(c.execute(
        "UPDATE agents SET blocked=?2 WHERE name=?1",
        params![name, blocked as i64],
    )?)
}

/// Refuse a blocked agent: records a `denied` audit event and returns an error.
pub fn guard(c: &Connection, name: &str, channel: &str, action: &str) -> Res<()> {
    if is_blocked(c, name)? {
        log_event(
            c,
            name,
            channel,
            "denied",
            action,
            None,
            None,
            Some("agent is blocked in the MemoryMesh console"),
        )?;
        return Err(format!(
            "agent '{name}' is blocked in the MemoryMesh console; ask the user to unblock it"
        )
        .into());
    }
    Ok(())
}

/// Register an agent/channel pair or bump its activity counters.
pub fn touch_agent(c: &Connection, name: &str, channel: &str) -> Res<()> {
    let t = now();
    c.execute(
        "INSERT INTO agents(name,channel,first_seen,last_seen,ops) VALUES(?1,?2,?3,?3,1)
         ON CONFLICT(name,channel) DO UPDATE SET last_seen=excluded.last_seen, ops=ops+1",
        params![name, channel, t],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
/// An agent that has used MemoryMesh.
pub struct Agent {
    /// Agent name.
    pub name: String,
    /// Channel used.
    pub channel: String,
    /// First activity.
    pub first_seen: String,
    /// Latest activity.
    pub last_seen: String,
    /// Number of operations.
    pub ops: i64,
    /// Blocked agents are refused reads and writes.
    pub blocked: bool,
}

/// All known agents, most recently active first.
pub fn agents(c: &Connection) -> Res<Vec<Agent>> {
    let mut st = c.prepare(
        "SELECT name,channel,first_seen,last_seen,ops,blocked FROM agents ORDER BY last_seen DESC",
    )?;
    let rows = st.query_map([], |r| {
        Ok(Agent {
            name: r.get(0)?,
            channel: r.get(1)?,
            first_seen: r.get(2)?,
            last_seen: r.get(3)?,
            ops: r.get(4)?,
            blocked: r.get::<_, i64>(5)? != 0,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[derive(Debug, Clone, Serialize)]
/// A source with its learned reliability `Beta(alpha, beta)`.
pub struct Source {
    /// Source name.
    pub name: String,
    /// Evidence for (confirmations).
    pub alpha: f64,
    /// Evidence against (refutations).
    pub beta: f64,
    /// Mean trust `alpha / (alpha + beta)`.
    pub trust: f64,
}

/// Learned source reliability: Beta(alpha, beta). Seeded from the first declared trust.
pub fn source_trust(c: &Connection, name: &str, seed: Option<f64>) -> Res<f64> {
    let row: Option<(f64, f64)> = c
        .query_row(
            "SELECT alpha,beta FROM sources WHERE name=?1",
            [name],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (a, b) = match row {
        Some(x) => x,
        None => {
            let t = seed.unwrap_or(0.5).clamp(0.01, 0.99);
            let (a, b) = (t * 10.0, (1.0 - t) * 10.0);
            c.execute(
                "INSERT INTO sources(name,alpha,beta) VALUES(?1,?2,?3)",
                params![name, a, b],
            )?;
            (a, b)
        }
    };
    Ok(a / (a + b))
}

/// A source was independently confirmed: `alpha += 1`.
pub fn reward_source(c: &Connection, name: &str) -> Res<()> {
    c.execute("UPDATE sources SET alpha=alpha+1 WHERE name=?1", [name])?;
    Ok(())
}

/// A source was refuted by trusted evidence: `beta += 2`.
pub fn penalize_source(c: &Connection, name: &str) -> Res<()> {
    c.execute("UPDATE sources SET beta=beta+2 WHERE name=?1", [name])?;
    Ok(())
}

/// All sources with their learned trust.
pub fn sources(c: &Connection) -> Res<Vec<Source>> {
    let mut st = c.prepare("SELECT name,alpha,beta FROM sources ORDER BY name")?;
    let rows = st.query_map([], |r| {
        let a: f64 = r.get(1)?;
        let b: f64 = r.get(2)?;
        Ok(Source {
            name: r.get(0)?,
            alpha: a,
            beta: b,
            trust: a / (a + b),
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

#[derive(Debug, Clone, Serialize)]
/// Per-attribute schema.
pub struct Attr {
    /// Attribute name.
    pub attribute: String,
    /// `single` (one current value per context) or `multi`.
    pub cardinality: String,
    /// Optional confidence half-life (volatility).
    pub half_life_days: Option<f64>,
}

/// Schema of one attribute, if declared.
pub fn attr(c: &Connection, name: &str) -> Res<Option<Attr>> {
    Ok(c.query_row(
        "SELECT attribute,cardinality,half_life_days FROM attrs WHERE attribute=?1",
        [name],
        |r| {
            Ok(Attr {
                attribute: r.get(0)?,
                cardinality: r.get(1)?,
                half_life_days: r.get(2)?,
            })
        },
    )
    .optional()?)
}

/// Declare or update an attribute's cardinality / half-life.
pub fn upsert_attr(c: &Connection, name: &str, multi: bool, half_life: Option<f64>) -> Res<()> {
    let existing = attr(c, name)?;
    let card = if multi {
        "multi".to_string()
    } else {
        existing
            .as_ref()
            .map(|a| a.cardinality.clone())
            .unwrap_or("single".into())
    };
    let hl = half_life.or(existing.and_then(|a| a.half_life_days));
    c.execute(
        "INSERT INTO attrs(attribute,cardinality,half_life_days) VALUES(?1,?2,?3)
         ON CONFLICT(attribute) DO UPDATE SET cardinality=excluded.cardinality, half_life_days=excluded.half_life_days",
        params![name, card, hl],
    )?;
    Ok(())
}

/// All declared attributes.
pub fn attrs(c: &Connection) -> Res<Vec<Attr>> {
    let mut st =
        c.prepare("SELECT attribute,cardinality,half_life_days FROM attrs ORDER BY attribute")?;
    let rows = st.query_map([], |r| {
        Ok(Attr {
            attribute: r.get(0)?,
            cardinality: r.get(1)?,
            half_life_days: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Delete every memory, event, agent, source and attribute.
pub fn reset(c: &Connection) -> Res<()> {
    c.execute_batch(
        "DELETE FROM facts; DELETE FROM deps; DELETE FROM events; DELETE FROM agents; DELETE FROM sources; DELETE FROM attrs;
         DELETE FROM sqlite_sequence;",
    )
    .or_else(|_| c.execute_batch("DELETE FROM facts; DELETE FROM deps; DELETE FROM events; DELETE FROM agents; DELETE FROM sources; DELETE FROM attrs;"))?;
    Ok(())
}
