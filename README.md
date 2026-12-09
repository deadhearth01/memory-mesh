# MemoryMesh

[![CI](https://github.com/deadhearth01/memory-mesh/actions/workflows/ci.yml/badge.svg)](https://github.com/deadhearth01/memory-mesh/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/rust-1.75%2B-orange)
![License: MIT](https://img.shields.io/badge/license-MIT-blue)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-lightgrey)

**Conflict-aware, bitemporal long-term memory for AI agents.**
One Rust binary (`memorymesh`, short alias **`mm`**): **CLI** · **MCP server** for Claude Code, Claude Desktop, Cursor, Windsurf, Gemini CLI and Codex · **local web console** with a live memory graph.

> SpectoV National Hackathon 2026 · Track: AI · Challenge **SNH-AI-03 MemoryMesh**

![MemoryMesh: conflict-aware memory for AI agents](docs/images/memorymesh-cover.png)

## Demo video

[![Watch the MemoryMesh demo (2:51)](docs/images/demo-thumbnail.jpg)](submissions/MemoryMesh-demo.mp4)

**[▶ Watch the demo (2:51, 1080p)](submissions/MemoryMesh-demo.mp4)** · **[Deck (PDF)](submissions/MemoryMesh-SNH26-deck.pdf)** · **[Evidence](evidence/)**

![Preview: the web console zooms in on a conflict and a live verdict](docs/images/demo-preview.gif)

**In one minute:** coding agents forget everything between sessions, and a naive memory fills up with contradictions (an old Python version, a rumour from a chat bot, a fact true only on weekends). MemoryMesh sits between every agent and one shared local memory. Each new claim goes through a deterministic decision engine that decides whether it is new, a duplicate, a refinement, a replacement, a scoped coexistence, a backfill of history, or a contradiction to hold in quarantine. History is never lost, every belief explains itself, PII never leaves the machine, and `mm setup` makes it the default memory of Claude Code, Codex, Gemini CLI, Cursor, Windsurf and Claude Desktop.

| | |
|---|---|
| **10 / 10** on the conflict benchmark (latest-wins 4 / 10, append-only 0 / 10) | **20,000+** claims per second, **0.019 ms** per recall |
| **6 / 6** agents verified by a live MCP handshake (`mm doctor`) | **65** automated tests · **0** LLM calls in the engine |

---

## The problem

Agent memory today is `store → retrieve → generate`. New information is appended, never reconciled:

```
Day 1   "Server A uses Python 3.10"
Day 30  "Server A migrated to Python 3.12"
Q: "Which Python is on Server A?"  →  retrieval returns BOTH → the LLM guesses.
```

Real information goes **outdated, contradictory, duplicated, context-dependent, partially reliable and temporally invalid**. A memory has to decide, for every new fact, whether it **replaces, modifies, coexists with, or is rejected against** what is already known. It must also keep the history and be able to explain each decision.

**Who it's for:** AI coding agents, DevOps and SRE assistants, personal assistants, and any multi-agent system that shares long-term memory.

## The idea

**The agent's LLM extracts claims; MemoryMesh reasons about them.**
Each claim is a structured `(subject, attribute, value, context, valid_from, source)`. A **deterministic, explainable decision engine** in Rust decides what happens to it. Given the same input it always reaches the same verdict, and every verdict records why. MemoryMesh never calls an LLM, so it is fast, cheap and reproducible.

![How MemoryMesh decides: agent extracts a claim, normalise, decide, apply in one transaction](docs/images/how-it-works.png)

### The decision table (contradiction engine)

| Situation | Verdict | Effect |
|---|---|---|
| First fact for a slot | **NEW** | stored as `current` |
| Same value again | **DUPLICATE** | corroboration: confidence ↑, source trust ↑, stale fact re-validated |
| More specific value (3.12 → 3.12.4) | **MODIFY** | old fact → `historical` |
| Newer value from a trusted source | **REPLACE** | old fact → `historical` (with `valid_to`), never deleted |
| Different context (prod vs staging, weekdays vs weekends) or multi-valued attribute | **COEXIST** | both stay valid |
| Info about the past arrives late | **BACKFILL** | spliced into history (the covering interval is split); current belief untouched |
| Low-trust source contradicts trusted fact | **QUARANTINE** | held, not believed |
| ↳ independent second source agrees | **PROMOTE** | quarantined claim promoted with combined evidence |
| ↳ trusted evidence disagrees | **REJECT** | claim refuted; its source **loses trust** |
| Upstream fact changes | **CASCADE** | dependent facts, **transitively**, → `stale` ("needs re-verification") |

### How it covers the challenge

| Expected output | MemoryMesh |
|---|---|
| Memory graph | Entities → facts, with `superseded by`, `depends on` and agent edges. Interactive graph in the web console. |
| Contradiction engine | The decision table above (`src/engine.rs`, unit-tested), with the full rules in [docs/DECISION-ENGINE.md](docs/DECISION-ENGINE.md) |
| Temporal reasoning | **Bitemporal** facts (`valid_from/valid_to` plus `recorded_at`), `recall --as-of`, time-travel slider, out-of-order backfill |
| Provenance tracker | Every fact records source, agent, channel (cli/mcp/http) and timestamps. Full audit log of every operation. `why <id>` shows the lineage. |
| Confidence | Learned **Bayesian source trust** (Beta α/β), corroboration boosts, and **volatility decay** (per-attribute half-life gives "needs re-verification") |
| Contradictions | Quarantine, corroboration-promotion and refutation, with trust updates |
| Context-aware retrieval | Context-scoped slots (prod/staging, weekdays/weekends); recall filters by context and time |
| Dependency relationships | `depends_on` edges, with cascade staleness when upstream changes |
| Demo with conflicting info | `mm demo --fresh`: 23 scripted events across DevOps and personal-assistant domains |

### Extra: Privacy Shield (powered by Parda)

Memories about people contain PII. If [**Parda**](https://github.com/deadhearth01/parda) is installed, MemoryMesh scans every value at ingest. Parda is the author's own local, on-device PII filter.

- Reasoning runs on the **raw value, locally**, so conflict detection stays exact.
- Anything served to a **cloud agent** (MCP / HTTP recall) gets the **Parda-redacted** form, e.g. `ravi.kumar@gmail.com → [EMAIL_3]`.
- It is optional: without Parda, or with `MEMORYMESH_PRIVACY=off`, it does nothing.

---

## Install (macOS · Linux · Windows)

**macOS / Linux**
```bash
curl -fsSL https://raw.githubusercontent.com/deadhearth01/memory-mesh/main/install.sh | sh
```

**Windows (PowerShell)**
```powershell
irm https://raw.githubusercontent.com/deadhearth01/memory-mesh/main/install.ps1 | iex
```

**Any OS with Rust**
```bash
cargo install --git https://github.com/deadhearth01/memory-mesh && mm setup
```

**From a local clone:** run `./install.sh` (or `.\install.ps1`).

The installer installs Rust if it is missing and builds the single binary. Both `memorymesh` and the short alias `mm` are installed. The installer then runs **`mm setup`**, which registers the MemoryMesh MCP server in **every coding agent it finds**: Claude Code, Claude Desktop, Cursor, Windsurf, Gemini CLI and Codex CLI. Existing configs are merged, never overwritten, and a backup is written to `*.memorymesh.bak`. Use `mm setup --dry-run` to preview the changes. Details are in [docs/AGENTS.md](docs/AGENTS.md).

**MemoryMesh becomes every agent's default memory.** `mm setup` also writes a short, managed rules block (recall first, remember durable facts, surface conflicts, never store secrets) into `~/.claude/CLAUDE.md`, `~/.codex/AGENTS.md`, `~/.gemini/GEMINI.md` and Windsurf's global rules. It is idempotent and keeps your own text; skip it with `--no-memory-rules`. Cursor and Claude Desktop get the same guidance through the MCP `instructions` field.

### Check every agent: `mm doctor`

```
$ mm doctor
  ✔ Claude Code     working · 5 tools · 9 ms · default memory ✔ · ~/.claude.json
  ✔ Claude Desktop  working · 5 tools · 6 ms · default memory ✔ · ~/Library/Application Support/Claude/claude_desktop_config.json
  ✔ Cursor          working · 5 tools · 6 ms · default memory ✔ · ~/.cursor/mcp.json
  ✔ Windsurf        working · 5 tools · 5 ms · default memory ✔ · ~/.codeium/windsurf/mcp_config.json
  ✔ Gemini CLI      working · 5 tools · 6 ms · default memory ✔ · ~/.gemini/settings.json
  ✔ Codex CLI       working · 5 tools · 7 ms · default memory ✔ · ~/.codex/config.toml
```

`mm doctor` launches the exact command each agent has configured, against a throw-away database, and runs a real MCP handshake (`initialize` → `tools/list` → `tools/call recall`). The web console's **Run health check** button does the same.

### Or just ask your agent

Paste this into Claude Code, Codex, Cursor or Gemini CLI:

> Install MemoryMesh for me: run `cargo install --git https://github.com/deadhearth01/memory-mesh` (install Rust from rustup.rs first if `cargo` is missing), then run `mm setup`. Tell me which agents were connected, and remind me to restart them.

---

## Use it

```bash
mm                              # terminal console (TUI), same controls as the web console
mm demo --fresh                 # load the conflict scenario
mm serve --open                 # web console → http://127.0.0.1:7777
mm doctor                       # live MCP handshake with every configured agent

mm remember server_a python_version 3.12 -c prod -s ops-team --at 2026-03-04
mm recall   server_a python_version -c prod
mm recall   server_a python_version -c prod --as-of 2026-02-01   # time travel
mm why 3                        # provenance + reasoning + lineage + audit
mm conflicts                    # quarantined & stale facts
mm agents                       # connected agents + learned source trust
mm log                          # audit trail
mm bench                        # accuracy vs naive memory + throughput
mm connect                      # config snippets for any agent
```

`mm` and `memorymesh` are the same program.
Options: `--agent <name>` (provenance), `--db <path>` (default `~/.memorymesh/mesh.db`), `--json` on most commands.
Dependencies: `remember lib_x compatible true -d server_a.python_version@prod`. Multi-valued: `--multi`. Volatility: `--half-life 1`.

### MCP tools exposed to agents

`remember` · `recall` · `search` · `why` · `conflicts`. Each agent that connects is recorded by name, along with every operation it makes, so the console shows **which agent wrote what, when, and through which channel**.

### HTTP API (local)

`GET /api/state` · `GET /api/recall?subject=&attribute=&context=&as_of=` · `GET /api/why?id=` · `POST /api/remember` (JSON claim; `X-Agent` header for provenance)

---

## Web console

`mm serve --open` starts a local console on `127.0.0.1` (Host-checked, same-origin JSON only, per-run token, strict CSP).

![Web console overview](docs/images/screen-overview.png)

- **Overview:** believed facts, open conflicts, history kept, the mix of verdicts and learned source trust.
- **Graph:** entities and facts colored by status (current, historical, quarantined, rejected, stale, merged), with `superseded by`, `depends on` and optional agent edges.
- **Facts + time travel:** every fact with provenance and valid time; drag the slider and the whole memory rewinds.
- **Conflicts:** accept or reject held claims; rejecting lowers the source's trust.
- **Teach:** a live verdict preview before anything is written (REPLACE, cascade to stale dependents, …).
- **Ask:** recall now or at any past moment, with full history and the exact MCP text an agent receives.
- **Privacy:** what Parda found, what is kept locally and what agents receive; test the shield on any text.
- **Agents:** block or allow an agent (its reads and writes are refused everywhere), health check, connect manually.

| Facts and time travel | Live verdict preview |
|---|---|
| ![Facts](docs/images/console-facts.jpg) | ![Teach](docs/images/console-teach.jpg) |
| **Conflict review** | **Privacy shield** |
| ![Conflicts](docs/images/console-conflicts.jpg) | ![Privacy](docs/images/console-privacy.jpg) |

## Terminal console (TUI)

Type `mm` in a terminal (or `mm tui`). It has every control of the web console: `1`–`9` switch views (Overview, Facts, Graph, Timeline, Privacy, Conflicts, Agents, Ask, Teach), `/` searches, `[` `]` `t` `n` time-travel, `Enter` opens the inspector, `a` / `x` accept or reject a held claim, `Space` blocks an agent, `h` runs the health check, `?` shows every key. It refreshes live while agents write.

| Facts | Conflict inspector |
|---|---|
| ![TUI facts](docs/images/tui/tui-facts.jpg) | ![TUI inspector](docs/images/tui/tui-inspector.jpg) |

---

## Results (measured: `mm bench`)

Same 23 claims fed to three memories, 10 questions over update, context, time, late backfill, unreliable source and corroboration:

| Memory | Accuracy |
|---|---|
| Append-only (retrieve everything; ambiguous = wrong) | 0 / 10 |
| Latest-wins (overwrite) | 4 / 10 |
| **MemoryMesh** | **10 / 10** |

Throughput on an Apple M4 laptop (release build, in-memory DB):
- **27,317 claims/s** for decide + apply + audit log, each claim in its own transaction
- **0.019 ms per context-aware recall**
- **0 LLM calls**

## Tests

```bash
cargo test     # 65 tests
./scripts/evidence.sh   # regenerates evidence/ from a throw-away database (~70 s)
```

- **Coverage:** one test per challenge requirement, plus the CLI, MCP, HTTP and privacy layers, all end to end against the real binaries.
- **Randomised invariant suite:** **30,000 conflicting, out-of-order claims** from 8 sources of different reliability. It checks that each slot has at most one current fact, that believed intervals never overlap, that supersession is consistent, and that 3,000 time-travel queries each return at most one belief. Replay is deterministic.
- **Speed:** the 30,000 claims run in 2.7 s on an Apple M4.

See [docs/TESTING.md](docs/TESTING.md).

## Evidence

[`evidence/`](evidence/) holds tested inputs and their real outputs, generated by `scripts/evidence.sh`: the test run, benchmark, scripted demo, a CLI session, a raw MCP JSON-RPC transcript, the privacy table (input → what agents see), the web security checks, `mm doctor` / `mm setup` output, TUI renders, and logs of real Codex CLI and Claude Code runs through MemoryMesh.

## Architecture

```
 agents ──► MCP (stdio) ─┐
 shell  ──► CLI ─────────┼──► engine::remember ──► normalize ──► decide (pure, deterministic)
 tools  ──► HTTP API ────┘            │                               │
                                      ▼                               ▼
                         Parda privacy shield (optional)    apply in one SQLite transaction:
                                                            facts (bitemporal) · deps · cascade
                                                            · source trust (Beta) · audit events
                                                                      │
              recall (context, as-of, decay) · why (lineage) ◄────────┘──► web console (graph)
```

- **Slot-keyed:** a claim is compared only against its own `(subject, attribute)` slot, through an index. Cost does not grow with total memory size.
- **Partitionable:** different slots never conflict, so ingestion can be sharded by slot.
- **Durable:** SQLite in WAL mode, every write transactional, and an append-only event log for audit and replay.

| File | Role |
|---|---|
| `src/lib.rs` | crate root & docs |
| `src/cli.rs` · `src/main.rs` · `src/bin/mm.rs` | CLI (`memorymesh` and `mm`) |
| `src/engine.rs` | decision table, apply, cascade, trust updates, tests |
| `src/query.rs` | recall / as-of / decay / why / stats |
| `src/db.rs` | schema & storage |
| `src/mcp.rs` | MCP server |
| `src/web.rs` + `web/index.html` | local console & REST API |
| `src/setup.rs` | auto-connect coding agents, default-memory rules, `mm doctor` |
| `src/tui.rs` | terminal console (ratatui) |
| `src/privacy.rs` | Parda integration |
| `src/demo.rs` | scenario & benchmark |
| `tests/` | challenge, invariant, MCP, CLI, web and privacy suites |
| `docs/` | [architecture](docs/ARCHITECTURE.md) · [decision engine](docs/DECISION-ENGINE.md) · [agents & API](docs/AGENTS.md) · [testing](docs/TESTING.md) · [demo script](docs/DEMO-SCRIPT.md) |

## Tech stack & disclosures

Rust 2021 · `rusqlite` (bundled SQLite) · `tiny_http` · `ratatui` · `clap` · `serde/serde_json` · `chrono` · **vis-network** 9.1.9 (CDN, SRI-pinned) for the graph.
**Parda** is the author's own earlier open-source project ([deadhearth01/parda](https://github.com/deadhearth01/parda)), used optionally via its CLI.
MemoryMesh makes **no LLM API calls**: claim extraction is done by the calling agent's own model through the MCP tool schema. The demo data is synthetic. Illustrations were generated with Codex CLI image generation; the demo video's voiceover is Microsoft Edge neural text-to-speech.

**Limits:** values are compared literally, after normalization. Synonyms such as "py3.12" vs "3.12" rely on the agent extracting canonical values. Detecting refinements is prefix-based.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CHANGELOG.md](CHANGELOG.md).

## License

MIT © 2026 Jagadeesh Potupureddy
