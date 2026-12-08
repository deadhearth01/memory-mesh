# Changelog

## 0.1.0 — 2026-12-08

First release (SpectoV National Hackathon 2026, SNH-AI-03).

- Deterministic contradiction engine: NEW, DUPLICATE, MODIFY, REPLACE, COEXIST, BACKFILL and QUARANTINE, plus PROMOTE, REJECT and transitive CASCADE.
- Bitemporal facts with out-of-order backfill that splits history intervals, and `--as-of` time travel.
- Provenance: source, agent, channel and timestamps on every fact, and an append-only audit log.
- Learned Bayesian source trust, corroboration-based confidence, and per-attribute half-life decay.
- Interfaces: CLI (`memorymesh` / `mm`), MCP server, local web console and REST API.
- `mm setup` auto-registers with Claude Code, Claude Desktop, Cursor, Windsurf, Gemini CLI and Codex CLI.
- Optional Parda privacy shield for PII.
- Installers for macOS, Linux and Windows. 31 tests, including a 30k-claim randomised invariant suite.
