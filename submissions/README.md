# MemoryMesh · SNH'26 submission package

Everything needed for the SpectoV National Hackathon SNH'26 submission (AI track, problem statement SNH-AI-03 · MemoryMesh).

## What is in this folder

| File | What it is |
|---|---|
| `MemoryMesh-SNH26-deck.pptx` | The presentation, 18 slides in the SNH'26 PPT format (01 Basic information → 05 Impact & demo, with the AI track checklist inside section 04). Speaker notes are embedded. |
| `MemoryMesh-SNH26-deck.pdf` | The same deck as a PDF, for the Drive link. |
| `MemoryMesh-demo.mp4` | The demo video (2 min 51 s, 1080p): real recordings of the web console, `mm setup`, `mm doctor` and the terminal UI, with voiceover and captions. |
| `SUBMISSION-FORM.md` | Ready-to-paste answers for every field of the submission form. |
| `NOTES.md` | 60-second pitch, talking points per slide, and a timed script for the ≤ 5-minute demo video. |
| `evidence/mm-doctor.txt` | `mm doctor` output: all six agents pass a live MCP handshake. |
| `evidence/mm-bench.txt` | `mm bench` output: accuracy (10/10 vs 4/10 vs 0/10), throughput and recall latency. |
| `evidence/token-usage.md` | Token usage from real agent runs (Codex CLI, Claude Code) and MemoryMesh's own context footprint. |
| `assets/` | Images used in the deck (Codex-generated illustrations and real console screenshots from a demo database), plus three spare screenshots (`console-agents`, `console-facts`, `console-timeline`) for the video or README. |
| `source/build-deck.js`, `source/pptx-to-pdf.sh` | The generator for the deck (pptxgenjs) and the PDF export (ONLYOFFICE `x2t`). Only needed to rebuild the deck from scratch. |

Further evidence is in [`../evidence/agents/`](../evidence/agents/): the full Codex CLI run through MemoryMesh with Parda (`codex-parda-run.log`) and a headless Claude Code run (`claude-code-mcp-run.log`).

## What you still have to fill in

1. **Form:** your mobile number, and the Project ID if the portal gave you one (otherwise `SNH-AI-03`). Everything else is in `SUBMISSION-FORM.md`.
2. **Links:** the Google Drive link to the PDF and the demo video link.

## Upload checklist

- [x] Name and registration ID on slide 1; PDF re-exported.
- [ ] Upload `MemoryMesh-SNH26-deck.pdf` to Google Drive and set sharing to **Anyone with the link → Viewer**.
- [ ] Upload `MemoryMesh-demo.mp4` (YouTube unlisted or Drive, viewable by link).
- [ ] Open the GitHub repo in a private window to confirm it is public and up to date: https://github.com/deadhearth01/memory-mesh
- [ ] Paste the answers from `SUBMISSION-FORM.md` into the form, add both links, and submit.

## Where the numbers come from

| Claim in the deck | Source |
|---|---|
| 10/10 vs 4/10 vs 0/10; 24,649 claims/s; 0.023 ms/query | `evidence/mm-bench.txt` (this run) |
| 27,317 claims/s; 0.019 ms/query | earlier `mm bench` run recorded in the repo README; the deck quotes the range of both runs |
| 6/6 agents, 5 tools, 5–9 ms (5–21 ms across runs) | `evidence/mm-doctor.txt` |
| 12,848 tokens (Codex) | `../evidence/agents/codex-parda-run.log` |
| Claude Code token counts, 7.0 s | `evidence/token-usage.md` |
| ~630 / ~163 tokens of MemoryMesh context | `evidence/token-usage.md` (character counts ÷ 4, an estimate) |
| 50 automated tests | count of `#[test]` functions (49) plus 1 doctest in the repo at the time of writing |
| 4.9 MB binary, Apple M4, 16 GB RAM | `ls -l ~/.cargo/bin/mm`, `sysctl` on the test machine |

## Disclosures

- **Parda** is the author's own open-source PII filter (github.com/deadhearth01/parda), used optionally through its CLI.
- **vis-network** 9.1.9 draws the memory graph (vendored in the repo).
- The illustrations in `assets/` (`memorymesh-cover`, `how-it-works`, `time-travel`, `privacy-shield`, `agents`) were generated with **Codex CLI image generation**. The `console-*` images are real screenshots of the MemoryMesh console running on a throw-away demo database.
- MemoryMesh makes no LLM calls. All token figures are spent by the calling agents.
