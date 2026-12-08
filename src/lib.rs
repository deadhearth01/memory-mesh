//! # MemoryMesh
//!
//! Conflict-aware, bitemporal long-term memory for AI agents.
//!
//! An agent's LLM *extracts* structured claims (`subject`, `attribute`, `value`,
//! `context`, `valid_from`, `source`); MemoryMesh *reasons* about them with a
//! deterministic, explainable decision engine and keeps the full history.
//!
//! ```no_run
//! use memorymesh::{db, engine::{self, Claim}, query};
//!
//! let conn = db::open_memory().unwrap();
//! let claim = Claim {
//!     subject: "server_a".into(),
//!     attribute: "python_version".into(),
//!     value: "3.12".into(),
//!     context: Some("prod".into()),
//!     ..Default::default()
//! };
//! let outcome = engine::remember(&conn, &claim, "my-agent", "lib").unwrap();
//! println!("{} — {}", outcome.verdict.as_str(), outcome.reason);
//! let belief = query::recall(&conn, "server_a", "python_version", Some("prod"), None).unwrap();
//! assert_eq!(belief.answers[0].fact.value, "3.12");
//! ```
//!
//! ## Modules
//!
//! | module | responsibility |
//! |---|---|
//! | [`cli`] | command-line interface (`memorymesh` / `mm`) |
//! | [`engine`] | claim normalisation, the decision table, transactional apply, cascade & trust updates |
//! | [`query`] | recall (context / as-of / decay), `why` explanations, stats |
//! | [`db`] | SQLite schema, row types, audit log, agent registry, learned source trust |
//! | [`mcp`] | Model Context Protocol server (JSON-RPC 2.0 over stdio) |
//! | [`web`] | local web console and REST API |
//! | [`setup`] | registers MemoryMesh in installed coding agents |
//! | [`privacy`] | optional PII shield powered by Parda |
//! | [`demo`] | scripted conflict scenario and benchmark |

#![warn(missing_docs)]

pub mod cli;
pub mod db;
pub mod demo;
pub mod engine;
pub mod mcp;
pub mod privacy;
pub mod query;
pub mod setup;
pub mod tui;
pub mod web;
