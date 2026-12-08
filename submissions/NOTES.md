# Speaker notes: MemoryMesh · SNH'26 deck

The same notes are embedded in the deck (PowerPoint: View → Notes). About 18 slides, so aim for 20–30 seconds each in a five-minute slot, or skip the evidence slides (13–14) when time is short.

## 60-second pitch

> AI agents forget nothing and reconcile nothing. Tell one that a server runs Python 3.10, later that it moved to 3.12, and let a flaky bot say 2.7: retrieval hands back all three and the model guesses.
>
> MemoryMesh is a shared long-term memory for every agent on your machine. The agent's own model extracts a structured claim and stores it over MCP. A deterministic engine in Rust decides what the fact means (a replacement, a refinement, a different context, late news about the past, or a low-trust contradiction to hold back) and records why. Nothing is deleted, so you can ask what was true on any date. It learns which sources to trust, marks dependent facts stale, and with Parda keeps raw personal data on the machine.
>
> One command connects Claude Code, Codex, Cursor, Gemini CLI, Windsurf and Claude Desktop, and `mm doctor` proves all six work. On our benchmark it gets ten of ten conflict questions right where latest-wins memory gets four, at about 25,000 claims a second, with zero LLM calls.

## Slide by slide

1. **Cover · 01 Basic information.** Name, track (AI), project ID, title, problem statement SNH-AI-03. Fill the placeholders before submitting.
2. **02 Problem & context.** Memory appends and never reconciles; the three-facts example; who feels it (multi-agent developers, ops and personal assistants, teams needing audit); why it matters (wrong memory → wrong action, no provenance, PII leaks); mapped to SNH-AI-03.
3. **03 Architecture.** Agents → MCP / CLI / HTTP → one binary (privacy shield, decision engine, trust & time) → SQLite WAL → web console and TUI. Agents never sync with each other; they share one engine.
4. **03 Workflow.** Extract → normalise → decide → apply in one transaction. Walk through the ten verdicts on the right; stress that history is never deleted and every verdict has a reason.
5. **03 Key technologies.** Rust single binary, SQLite WAL with immediate write locks for concurrent agents, MCP over stdio, local console, vis-network offline, Parda, ratatui TUI, clap/serde/chrono.
6. **03 Built during the hackathon.** Read the checklist quickly; land on the three numbers: 10/10, ~25k claims/s, 0 LLM calls.
7. **03 Console.** Overview (verdict mix, latest decisions, source trust), the memory graph, and the Conflicts view where a person accepts or rejects a held claim.
8. **03 Temporal reasoning.** Two clocks per fact; backfill of late news; `recall --as-of 2026-02-01` returns 3.10.
9. **04 AI approach.** Agentic tool use over MCP. The agent's LLM extracts claims and answers; MemoryMesh decides deterministically. Structured retrieval, not vector RAG; zero LLM calls inside.
10. **04 AI-powered components.** The five MCP tools; learning without a neural model: Beta source trust, half-life decay, quarantine and promotion, cascade staleness.
11. **AI checklist 1/2.** Be direct: no model, dataset, fine-tuning, training or GPU inside MemoryMesh; CPU only on an Apple M4; no vector DB by design, and why.
12. **AI checklist 2/2.** Token usage from real runs (Codex 12,848; Claude Code 8 in / 382 out plus cached prompt; MemoryMesh's own footprint ~630 + ~163 tokens). Latency: 24.6k–27.3k claims/s, 0.019–0.023 ms per recall, 5–21 ms MCP handshake, 7 s end to end for an LLM agent.
13. **Evidence: Parda.** Real Codex run: email and phone redacted, PAN passed through. Root cause: Parda needs a label. Fix: scan with the attribute as context. Re-test shows `[PAN_2]`. The Codex log predates the fix; say so.
14. **Evidence: integrations.** `mm setup` writes each agent's config; `mm doctor` launches the exact command and handshakes. 6/6 pass, 5 tools each, single-digit ms in this run (5–21 ms across runs).
15. **05 Impact.** 0/10 vs 4/10 vs 10/10 chart; five differentiators. Expected impact: fewer wrong actions, an audit trail for every belief, one memory across all agents.
16. **05 Demo flow.** Six steps: connect, load conflicts, catch a rumour, time travel, privacy, many agents.
17. **Demo: Teach.** Dry-run verdict: 2.7 from rumor-bot would be QUARANTINE because it contradicts fact #8 backed by ops-team.
18. **Closing.** Install commands, GitHub link, disclosures (Parda is the author's own project; vis-network; Codex-generated illustrations; real screenshots; measured numbers).

## Demo video script (≤ 5 min)

| Time | Show | Say |
|---|---|---|
| 0:00–0:25 | Cover, then the problem slide | The three-facts problem in one sentence. |
| 0:25–0:55 | Terminal: `mm setup`, `mm doctor` | One command connects six agents; doctor proves each one. |
| 0:55–1:20 | `mm demo --fresh`, console Overview | Scripted DevOps + assistant conflicts; the verdict mix. |
| 1:20–2:10 | Teach: 2.7 from rumor-bot → QUARANTINE preview; Conflicts: reject it | Low-trust contradictions are held, not believed; the source loses trust. |
| 2:10–2:45 | Ask: server_a.python_version as of 2026-02-01 → 3.10; Graph time slider | Bitemporal memory: ask about any date. |
| 2:45–3:30 | Codex or Claude Code calling `remember` / `recall`; Privacy page | Raw PII stays local; agents get `[EMAIL_n]`, `[PHONE_n]`, `[PAN_n]`. |
| 3:30–4:00 | Agents page: block an agent, show its call refused; bare `mm` TUI | Who wrote what, through which channel; manage agents from the console or terminal. |
| 4:00–4:40 | Impact slide | 10/10 vs 4/10 vs 0/10; ~25k claims/s; 0 LLM calls. |
| 4:40–5:00 | Closing slide | Install line and GitHub link. |
