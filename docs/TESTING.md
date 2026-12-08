# Testing

```bash
cargo test            # 31 tests: unit, integration, randomised, protocol, end-to-end
cargo test -- --nocapture --test invariants   # shows throughput and the verdict mix
mm bench              # accuracy vs naive memories + throughput / latency
```

| suite | what it proves |
|---|---|
| `src/engine.rs` (unit) | every row of the decision table, interval splitting, determinism, parsing helpers |
| `tests/challenge.rs` | one test per SNH-AI-03 requirement: the Python 3.10 → 3.12 example, replace/modify/coexist/reject, duplicates corroborate, temporal reasoning with late and out-of-order data, provenance, learned trust, quarantine needing *independent* corroboration, volatility decay, context-aware retrieval, multi-valued attributes, transitive dependency cascade and recovery, identifier normalisation, invalid input rolled back, the demo covering every verdict |
| `tests/invariants.rs` | **30,000 randomised, conflicting, out-of-order claims** from 8 sources of very different reliability: the 8 guarantees in [DECISION-ENGINE.md](DECISION-ENGINE.md), 3,000 time-travel queries, and deterministic replay |
| `tests/mcp.rs` | a full MCP session: initialize, tools/list, every tool, in-band errors, provenance |
| `tests/cli.rs` | the real `memorymesh` and `mm` binaries: demo, recall/why/conflicts/agents/log/stats/search, JSON output, error exit codes, `setup` (dry-run, merge, backup, idempotent), MCP over real stdio |
| `tests/web.rs` | the console and REST API over real HTTP: every endpoint and the error codes |
| `tests/privacy.rs` | Parda shield: PII is redacted for cloud agents, raw values are kept for reasoning (skipped if Parda is absent) |

Example run on an Apple M4 (release build):

```
ingested 30000 claims in 2.66s (11267/s)
verdict mix: {"BACKFILL": 14103, "QUARANTINE": 7968, "DUPLICATE": 3855, "REPLACE": 2199,
              "COEXIST": 1459, "NEW": 360, "MODIFY": 56}
3000 time-travel recalls in 682.77ms
```
