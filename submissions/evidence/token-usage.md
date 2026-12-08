# Token usage: real runs

All three scenarios were run on 2026-12-08 on an Apple M4. MemoryMesh itself makes no LLM calls; the tokens below are spent by the calling agent.

## Scenario 1: Codex CLI writes PII and reads it back over MCP

- Steps: 3 × `remember` (email, phone, PAN for `customer_priya`), 1 × `recall`, 1 × `search`, all through the `memorymesh` MCP server.
- Model as logged by Codex: `gpt-6.2-astra` (provider `openai`).
- **Tokens: 12,848** (Codex's own `tokens used` summary line).
- Full log: [`evidence/agents/codex-parda-run.log`](../../evidence/agents/codex-parda-run.log).

## Scenario 2: Claude Code, headless, one recall

Command (run from an empty scratch folder):

```bash
claude -p "Call the memorymesh recall tool with subject=server_a, attribute=python_version, context=prod. Then answer in one line: the current value, its source, and how many historical values the timeline shows. Use only that tool." \
  --allowedTools "mcp__memorymesh__recall" --output-format json --max-turns 4
```

Result (`--output-format json`, trimmed):

| Field | Value |
|---|---|
| is_error | false |
| num_turns | 3 |
| duration_ms | 7,037 |
| claude-opus-5-5 | 8 input, 382 output (87 thinking), 70,761 cache-creation input, 194,957 cache-read input |
| claude-haiku-5-5 (helper step) | 1,232 input, 24 output |
| total_cost_usd (list price) | 0.6129 |

Answer returned: *"server_a.python_version@prod is currently 3.12.4, from source ops-team via ops-bot/cli (trust 0.91, confidence 0.94). The timeline shows 3 historical values: 3.9, 3.10 and 3.12. It also lists a rejected 2.7, which was quarantined and isn't counted."*

Most of the prompt tokens are Claude Code's own system prompt plus the tool schemas of every MCP server installed on the test machine, not MemoryMesh. An earlier headless Claude Code run that called `recall` and `remember` is logged in [`evidence/agents/claude-code-mcp-run.log`](../../evidence/agents/claude-code-mcp-run.log); it did not record token counts.

## Scenario 3: MemoryMesh's own share of an agent's context

Measured by speaking MCP directly to `mm mcp` on a throw-away demo database:

| What the agent loads | Size | Tokens (estimate: chars ÷ 4) |
|---|---|---|
| `tools/list`: schemas of the 5 tools (`remember`, `recall`, `search`, `why`, `conflicts`) | 2,523 chars | ~630 |
| One full `recall` answer for `server_a.python_version@prod`, with the whole timeline | 653 chars | ~163 |

The token figures in this table are estimates from character counts, not tokenizer output.
