# Architecture

MemoryMesh is one Rust crate that builds a library (`memorymesh`) and two identical binaries (`memorymesh` and its short alias `mm`).

```
                 ┌────────────── interfaces ──────────────┐
 Claude Code ──► │ MCP server  (src/mcp.rs, JSON-RPC/stdio)│
 Cursor, Codex ─►│                                         │
 shell agents ──►│ CLI         (src/cli.rs, clap)          │──► engine::remember ──► normalize ──► decide ──► apply
 HTTP clients ──►│ REST API    (src/web.rs, tiny_http)     │         (src/engine.rs)                (pure)    (1 SQLite tx)
 browser ──────► │ Console     (web/index.html, vis-network)│
                 └─────────────────────────────────────────┘              │
                                                                          ▼
                     query::recall / why / stats  ◄──── SQLite (WAL): facts · deps · events · agents · sources · attrs
                        (src/query.rs)                     (src/db.rs)
                                                                          ▲
                                     optional: privacy::scan (Parda) ─────┘ (src/privacy.rs)
```

## Write path: `engine::remember`

1. **Register the caller.** `touch_agent(agent, channel)` records who is writing and how: `cli`, `mcp` or `http`.
2. **Normalise.** Identifiers become `snake_case`, times become canonical UTC, `context` defaults to `global`, and `source` defaults to the agent name. The function validates `trust` and `half_life_days` and parses `depends_on` slots. It also resolves:
   - the attribute schema (single- or multi-valued, half-life)
   - the **learned** trust of the source
3. **Load the slot.** Fetch every fact of `subject.attribute`, any status and any context, through the `idx_facts_slot` index. Work is proportional to that slot, not to the total size of memory.
4. **Decide.** `engine::decide(claim, slot)` is a pure function that implements the decision table. See [DECISION-ENGINE.md](DECISION-ENGINE.md).
5. **Apply in one transaction.** Insert or update facts, close intervals, split history, promote or reject quarantined claims, update source trust (`alpha`/`beta`), cascade staleness through the dependency graph, and append audit events. On any error the transaction rolls back and nothing is written: no fact, no event, no agent row.

## Read path: `query::*`

- `recall(subject, attribute, context?, as_of?)`
  - Without `as_of`: returns `current` and `stale` facts.
  - With `as_of`: returns believed facts whose valid interval contains that instant.
  - Each answer carries its **effective confidence**: `confidence × 0.5^(days since latest evidence / half-life)`. It also carries a `needs_reverification` flag, plus warnings about stale, decayed or quarantined information.
- `why(id)`: the fact, the learned trust of its source, its full lineage in valid time, its dependencies, the facts that depend on it, and every audit event that touched it.
- `stats`, `state`: aggregates and the complete snapshot used by the console.

## Data model (`src/db.rs`)

| table | purpose |
|---|---|
| `facts` | bitemporal facts. Valid time is `valid_from`/`valid_to`; transaction time is `recorded_at`; `last_verified` is the time of the latest evidence. Also stores `status`, `superseded_by`, `verdict`, `reason`, `note`, and the PII fields `pii`/`redacted`. |
| `deps` | dependency edges `fact_id → (subject, attribute, context)` |
| `events` | append-only audit log, which keeps the raw input JSON for replay |
| `agents` | every agent and channel that used the memory, with first/last seen and an operation count |
| `sources` | learned reliability `Beta(alpha, beta)` per information source |
| `attrs` | per-attribute schema: `single`/`multi` and an optional half-life |

Fact `status` lifecycle:

```
             ┌──────── REPLACE / MODIFY ─────────┐
  NEW/COEXIST▼                                   ▼
  ───────► current ──── upstream change ───► stale ──── re-verified (DUPLICATE) ──► current
             │                                                │
             └──────────────► historical ◄────────────────────┘ (when superseded)
  BACKFILL ──────────────────► historical
  QUARANTINE ──► quarantined ──► merged    (independent corroboration → promoted)
                             └─► rejected  (refuted by trusted evidence; source penalised)
```

## Why it scales

- **Slot-local work.** Every write reads only one `(subject, attribute)` slot through an index. Reads are indexed point lookups. The test suite ingests 30,000 adversarial claims in under 3 s on a laptop. `mm bench` measures about 27k claims/s and about 0.02 ms per recall on an Apple M4.
- **Shardable.** Slots never interact, except through dependency edges, so ingestion can be partitioned by slot. Cascade runs as a breadth-first walk with a visited set.
- **Zero LLM calls in the engine.** Extraction is done by the calling agent's model. The memory itself is deterministic, cheap and reproducible: replaying the same event stream rebuilds the same memory, and a test checks this.
- **Durable.** SQLite in WAL mode with a busy timeout. Every write is one transaction, so the CLI, the MCP servers and the console can share one database file concurrently.

## Design choices

| choice | why |
|---|---|
| Rules instead of an LLM judge | Same input gives the same verdict; it can be unit-tested; every decision has a readable reason; it is fast and free. |
| Never delete | History stays queryable (`--as-of`), audits are complete, and mistakes can be traced. |
| Learned source trust | "Partially reliable" information is judged by each source's track record, not by a fixed constant. |
| Quarantine before reject | A lone low-trust claim might be right. It stays out of answers until independent corroboration promotes it or trusted evidence refutes it. |
| PII shield at the boundary | Reasoning uses raw values, so equality stays exact; only what leaves for cloud agents is redacted. |
