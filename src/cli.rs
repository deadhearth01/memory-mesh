//! Command-line interface shared by the `memorymesh` and `mm` binaries.
//!
//! Parses arguments with `clap` and dispatches to the engine, query layer,
//! MCP server, web console and agent setup.

use crate::engine::{self, Claim};
use crate::{db, demo, mcp, privacy, query, setup, tui, web};
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "memorymesh",
    version,
    about = "Conflict-aware long-term memory for AI agents (CLI + MCP + web graph)",
    after_help = "`mm` is a short alias for `memorymesh`.  Docs: https://github.com/deadhearth01/memory-mesh"
)]
struct Cli {
    /// SQLite database path (default ~/.memorymesh/mesh.db, or $MEMORYMESH_DB)
    #[arg(long, global = true)]
    db: Option<String>,
    /// Agent name recorded for provenance (or $MEMORYMESH_AGENT)
    #[arg(long, global = true)]
    agent: Option<String>,
    /// Command to run. With none, `mm` opens the terminal console (or prints help when not on a terminal)
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Store a fact; the engine decides replace / modify / coexist / reject …
    Remember {
        subject: String,
        attribute: String,
        value: String,
        /// Scope where the fact holds (prod, staging, weekends …)
        #[arg(short, long)]
        context: Option<String>,
        /// When it became true (YYYY-MM-DD / RFC3339). Default: now
        #[arg(long)]
        at: Option<String>,
        /// Information source (default: the agent name)
        #[arg(short, long)]
        source: Option<String>,
        /// Initial trust for a new source (0..1); learned afterwards
        #[arg(short, long)]
        trust: Option<f64>,
        /// Dependency: subject.attribute[@context] (repeatable)
        #[arg(short, long = "depends-on")]
        depends_on: Vec<String>,
        /// Attribute may hold several values at once
        #[arg(long)]
        multi: bool,
        /// Volatility: confidence half-life in days for this attribute
        #[arg(long)]
        half_life: Option<f64>,
        #[arg(long)]
        json: bool,
    },
    /// What do we believe about subject.attribute (now or as of a date)?
    Recall {
        subject: String,
        attribute: String,
        #[arg(short, long)]
        context: Option<String>,
        #[arg(long)]
        as_of: Option<String>,
        /// Show Parda-redacted values (what a cloud agent would see)
        #[arg(long)]
        redact: bool,
        #[arg(long)]
        json: bool,
    },
    /// Explain a fact: provenance, reasoning, lineage, dependencies, audit events
    Why {
        id: i64,
        #[arg(long)]
        json: bool,
    },
    /// Search current memories
    Search { query: String },
    /// List facts (current by default)
    Facts {
        #[arg(long)]
        all: bool,
    },
    /// Open problems: quarantined claims & stale facts
    Conflicts,
    /// Connected agents and learned source trust
    Agents,
    /// Audit log of every memory operation
    Log {
        #[arg(short, long, default_value_t = 30)]
        limit: i64,
    },
    /// Summary statistics
    Stats,
    /// Start the local web console (graph, timeline, agents)
    Serve {
        #[arg(short, long, default_value_t = 7777)]
        port: u16,
        #[arg(long)]
        open: bool,
    },
    /// Run as an MCP server on stdio (for Claude Code, Claude Desktop, Cursor, Codex …)
    Mcp,
    /// Connect every coding agent on this machine and make MemoryMesh its default memory
    Setup {
        /// Show what would change without writing anything
        #[arg(long)]
        dry_run: bool,
        /// Register the MCP server only; leave the agents' instruction files untouched
        #[arg(long)]
        no_memory_rules: bool,
    },
    /// Check every agent integration with a live MCP handshake
    Doctor,
    /// Open the terminal console (same controls as the web console); also what bare `mm` does
    Tui,
    /// Print how to connect an agent (claude-code | claude-desktop | cursor | codex | http | cli)
    Connect {
        #[arg(default_value = "all")]
        target: String,
    },
    /// Load the scripted conflict scenario (DevOps + personal assistant)
    Demo {
        /// Wipe the database first
        #[arg(long)]
        fresh: bool,
    },
    /// Accuracy vs naive memories + throughput/latency
    Bench {
        #[arg(long, default_value_t = 20000)]
        scale: usize,
    },
    /// Delete all memories
    Reset {
        #[arg(long)]
        yes: bool,
    },
}

fn agent_name(cli: &Cli) -> String {
    cli.agent
        .clone()
        .or_else(|| std::env::var("MEMORYMESH_AGENT").ok())
        .unwrap_or_else(|| "cli-user".into())
}

fn tui_agent(cli: &Cli) -> String {
    cli.agent
        .clone()
        .or_else(|| std::env::var("MEMORYMESH_AGENT").ok())
        .unwrap_or_else(|| "tui".into())
}

fn connect_help(target: &str) {
    let bin = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or("memorymesh".into());
    let all = target == "all";
    println!(
        "\x1b[1mConnect an agent to MemoryMesh\x1b[0m  (db: {})\n",
        db::db_path().display()
    );
    if all || target == "claude-code" {
        println!("Claude Code:\n  claude mcp add memorymesh -- {bin} mcp --agent claude-code\n");
    }
    if all || target == "claude-desktop" || target == "cursor" {
        println!(
            "Claude Desktop (claude_desktop_config.json) / Cursor (~/.cursor/mcp.json):\n  {{\n    \"mcpServers\": {{\n      \"memorymesh\": {{ \"command\": \"{bin}\", \"args\": [\"mcp\", \"--agent\", \"{}\"] }}\n    }}\n  }}\n",
            if target == "cursor" { "cursor" } else { "claude-desktop" }
        );
    }
    if all || target == "codex" {
        println!("Codex CLI (~/.codex/config.toml):\n  [mcp_servers.memorymesh]\n  command = \"{bin}\"\n  args = [\"mcp\", \"--agent\", \"codex\"]\n");
    }
    if all || target == "cli" {
        println!("Any shell-capable agent (CLI):\n  memorymesh --agent my-agent remember server_a python_version 3.12 -c prod -s ops-team --json\n  memorymesh --agent my-agent recall server_a python_version -c prod --json\n");
    }
    if all || target == "http" {
        println!("HTTP (run `memorymesh serve` first):\n  curl -s -X POST localhost:7777/api/remember -H 'X-Agent: my-agent' \\\n    -d '{{\"subject\":\"server_a\",\"attribute\":\"python_version\",\"value\":\"3.12\",\"context\":\"prod\"}}'\n  curl -s 'localhost:7777/api/recall?subject=server_a&attribute=python_version&context=prod' -H 'X-Agent: my-agent'\n");
    }
}

fn run() -> db::Res<()> {
    let cli = Cli::parse();
    if let Some(p) = &cli.db {
        std::env::set_var("MEMORYMESH_DB", p);
    }
    let agent = agent_name(&cli);
    let Some(cmd) = &cli.cmd else {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
            return tui::run(&tui_agent(&cli));
        }
        <Cli as clap::CommandFactory>::command().print_help()?;
        return Ok(());
    };
    match cmd {
        Cmd::Remember {
            subject,
            attribute,
            value,
            context,
            at,
            source,
            trust,
            depends_on,
            multi,
            half_life,
            json,
        } => {
            let conn = db::open()?;
            let claim = Claim {
                subject: subject.clone(),
                attribute: attribute.clone(),
                value: value.clone(),
                context: context.clone(),
                valid_from: at.clone(),
                source: source.clone(),
                trust: *trust,
                depends_on: depends_on.clone(),
                multi: *multi,
                half_life_days: *half_life,
            };
            let o = engine::remember(&conn, &claim, &agent, "cli")?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&o)?);
            } else {
                demo::print_outcome(&o);
            }
        }
        Cmd::Recall {
            subject,
            attribute,
            context,
            as_of,
            redact,
            json,
        } => {
            let conn = db::open()?;
            let r = query::recall(
                &conn,
                subject,
                attribute,
                context.as_deref(),
                as_of.as_deref(),
            )?;
            db::touch_agent(&conn, &agent, "cli")?;
            db::log_event(
                &conn,
                &agent,
                "cli",
                "recall",
                &format!("{subject}.{attribute}"),
                None,
                r.answers.first().map(|a| a.fact.id),
                None,
            )?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&r)?);
            } else {
                print!("{}", query::render_recall(&r, *redact));
            }
        }
        Cmd::Why { id, json } => {
            let conn = db::open()?;
            let v = query::why(&conn, *id)?;
            if *json {
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else {
                print!("{}", query::render_why(&v));
            }
        }
        Cmd::Search { query: q } => {
            let conn = db::open()?;
            for f in query::search(&conn, q)? {
                println!(
                    "#{:<4} {:<44} '{}' [{}] conf {:.2}",
                    f.id,
                    f.slot(),
                    f.value,
                    f.status,
                    f.confidence
                );
            }
        }
        Cmd::Facts { all } => {
            let conn = db::open()?;
            let w = if *all {
                "1=1 ORDER BY subject, attribute, context, valid_from"
            } else {
                "status IN ('current','stale') ORDER BY subject, attribute, context"
            };
            println!("id    status      slot                                         value                  conf   source         valid");
            for f in db::facts_where(&conn, w, &[])? {
                println!(
                    "{:<5} {}{:<11}\x1b[0m {:<44} {:<22} {:<6.2} {:<14} {} -> {}",
                    f.id,
                    match f.status.as_str() {
                        "current" => "\x1b[32m",
                        "stale" => "\x1b[31m",
                        "quarantined" => "\x1b[33m",
                        "rejected" => "\x1b[91m",
                        _ => "\x1b[90m",
                    },
                    f.status,
                    f.slot(),
                    f.value,
                    f.confidence,
                    f.source,
                    &f.valid_from[..10],
                    f.valid_to.as_deref().map(|t| &t[..10]).unwrap_or("now")
                );
            }
        }
        Cmd::Conflicts => {
            let conn = db::open()?;
            let fs = db::facts_where(&conn, "status IN ('quarantined','stale') ORDER BY id", &[])?;
            if fs.is_empty() {
                println!("no open conflicts");
            }
            for f in fs {
                println!(
                    "#{:<4} [{}] {} = '{}' (source {}) — {}",
                    f.id,
                    f.status,
                    f.slot(),
                    f.value,
                    f.source,
                    f.note.clone().unwrap_or(f.reason.clone())
                );
            }
        }
        Cmd::Agents => {
            let conn = db::open()?;
            println!("\x1b[1mConnected agents\x1b[0m");
            for a in db::agents(&conn)? {
                println!(
                    "  {:<16} via {:<5} ops {:<5} first {}  last {}",
                    a.name, a.channel, a.ops, a.first_seen, a.last_seen
                );
            }
            println!("\n\x1b[1mLearned source trust\x1b[0m (Beta(α,β), updated by corroboration/refutation)");
            for s in db::sources(&conn)? {
                let bar = "█".repeat((s.trust * 20.0).round() as usize);
                println!(
                    "  {:<16} {:.2} {:<20} α={:.1} β={:.1}",
                    s.name, s.trust, bar, s.alpha, s.beta
                );
            }
        }
        Cmd::Log { limit } => {
            let conn = db::open()?;
            let mut ev = db::events(&conn, *limit)?;
            ev.reverse();
            for e in ev {
                println!(
                    "{} {:<14} {:<5} {:<9} {}{:<10}\x1b[0m {} {}",
                    e.ts,
                    e.agent,
                    e.channel,
                    e.action,
                    demo::color(e.verdict.as_deref().unwrap_or("")),
                    e.verdict.clone().unwrap_or_default(),
                    e.fact_id.map(|i| format!("#{i}")).unwrap_or_default(),
                    e.reason.unwrap_or_default()
                );
            }
        }
        Cmd::Stats => {
            let conn = db::open()?;
            println!("{}", serde_json::to_string_pretty(&query::stats(&conn)?)?);
        }
        Cmd::Serve { port, open } => web::serve(*port, *open)?,
        Cmd::Mcp => mcp::serve(
            cli.agent
                .clone()
                .or_else(|| std::env::var("MEMORYMESH_AGENT").ok()),
        )?,
        Cmd::Connect { target } => connect_help(target),
        Cmd::Setup {
            dry_run,
            no_memory_rules,
        } => setup::run(*dry_run, !*no_memory_rules)?,
        Cmd::Doctor => setup::doctor_cli()?,
        Cmd::Tui => tui::run(&tui_agent(&cli))?,
        Cmd::Demo { fresh } => {
            let conn = db::open()?;
            if *fresh {
                db::reset(&conn)?;
            }
            println!("\x1b[1mMemoryMesh demo\x1b[0m — intentionally conflicting information · privacy {}\n", privacy::status());
            demo::run_demo(&conn, false)?;
            println!("\nNext:  memorymesh recall server_a python_version -c prod   |   memorymesh agents   |   memorymesh serve --open");
        }
        Cmd::Bench { scale } => demo::bench(*scale)?,
        Cmd::Reset { yes } => {
            if !yes {
                return Err("refusing to wipe memory without --yes".into());
            }
            db::reset(&db::open()?)?;
            println!("memory wiped: {}", db::db_path().display());
        }
    }
    Ok(())
}

/// Parse `std::env::args` and run the requested command; exits non-zero on error.
pub fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
