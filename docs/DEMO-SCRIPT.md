# Demo script (3–4 minutes)

1. **Problem (20 s).** "Agent memory today just appends. Ask *which Python does Server A run* and you get 3.10 and 3.12, and the LLM guesses."
2. **Load the conflict story:** `mm demo --fresh`. Walk through the colored verdicts:
   - NEW
   - DUPLICATE (corroboration)
   - REPLACE (3.10 becomes history)
   - **CASCADE**: lib_x becomes stale
   - COEXIST (staging)
   - MODIFY (3.12.4)
   - BACKFILL (late news about 2025)
   - QUARANTINE (Slack says 2.7), then **REJECT** when the wiki confirms 3.12.4
   - PROMOTE (rumor confirmed by an independent email)
   - Personal-assistant context (weekdays vs weekends), and the PII shield on the email.
3. **Ask:**
   - `mm recall server_a python_version -c prod`: the timeline and the quarantined warning.
   - `mm recall server_a python_version -c prod --as-of 2026-02-01` gives **3.10**.
   - `mm why 3`: the stale dependency, with its provenance.
4. **Console:** `mm serve --open`
   - Drag the **time-travel** slider.
   - Click the orange (stale) node: the inspector shows why.
   - Open the **Agents** tab: connected agents and learned trust (Slack's trust has dropped).
5. **Real agent:** run `mm setup`. In Claude Code, say "remember that server_a now runs Python 3.13 in prod". The console updates live with agent `claude-code` via `mcp`.
6. **Proof:**
   - `mm bench`: MemoryMesh 10/10 vs latest-wins 4/10 vs append-only 0/10, about 27k claims/s.
   - `cargo test`: 31 tests, including 30,000 randomised conflicting claims.
