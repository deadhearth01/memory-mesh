# Connecting agents

MemoryMesh speaks three protocols, and every write records **which agent** made it and **through which channel**.

## 1. Automatic: `mm setup`

```bash
mm setup --dry-run   # show what would change
mm setup             # register MemoryMesh in every agent found
```

| agent | config written | how it's detected |
|---|---|---|
| Claude Code | `claude mcp add --scope user memorymesh -- <bin> mcp --agent claude-code` | `claude` on PATH |
| Claude Desktop | `claude_desktop_config.json` (macOS `~/Library/Application Support/Claude`, Windows `%APPDATA%\Claude`, Linux `~/.config/Claude`) | config folder exists |
| Cursor | `~/.cursor/mcp.json` | folder exists |
| Windsurf | `~/.codeium/windsurf/mcp_config.json` | folder exists |
| Gemini CLI | `~/.gemini/settings.json` | folder exists |
| Codex CLI | `~/.codex/config.toml` (`[mcp_servers.memorymesh]`) | folder exists or `codex` on PATH |

Setup only **merges**: other MCP servers and settings are preserved, and the original file is copied to `*.memorymesh.bak`. Running setup again is safe; it reports `already configured`. Restart the agent afterwards.

## 2. MCP (manual)

```json
{ "mcpServers": { "memorymesh": { "command": "mm", "args": ["mcp", "--agent", "my-agent"] } } }
```

Tools exposed:

| tool | arguments | returns |
|---|---|---|
| `remember` | `subject`, `attribute`, `value`, optional `context`, `valid_from`, `source`, `trust`, `depends_on[]`, `multi`, `half_life_days` | verdict, reason, side effects (superseded, cascade, rejected, PII shield) |
| `recall` | `subject`, `attribute`, optional `context`, `as_of` | belief(s) with confidence and provenance, the timeline, and warnings |
| `search` | `query` | matching current facts |
| `why` | `fact_id` | provenance, verdict reasoning, lineage, dependencies, audit trail |
| `conflicts` | none | quarantined claims and stale facts |

If `--agent` is not given, the agent name comes from the client's `initialize.clientInfo.name`. The server's `instructions` field tells the model how to use the memory.

## 3. CLI (any shell-capable agent)

```bash
mm --agent my-agent remember server_a python_version 3.12 -c prod -s ops-team --at 2026-03-04 --json
mm --agent my-agent recall server_a python_version -c prod --json
mm recall server_a python_version -c prod --as-of 2026-02-01
mm why 8
```

## 4. HTTP (`mm serve`)

| method | path | notes |
|---|---|---|
| `GET` | `/` | web console |
| `GET` | `/api/state` | everything: facts, deps, events, agents, sources, stats |
| `GET` | `/api/recall?subject=&attribute=&context=&as_of=` | `{data, text}` |
| `GET` | `/api/why?id=` | `{data, text}` |
| `POST` | `/api/remember` | JSON claim body; `X-Agent` header for provenance |

The console binds to `127.0.0.1` only.

## Install prompt for an agent

> Install MemoryMesh for me: run `cargo install --git https://github.com/deadhearth01/memory-mesh` (install Rust from https://rustup.rs first if `cargo` is missing), then run `mm setup`. Tell me which agents were connected, and remind me to restart them.
