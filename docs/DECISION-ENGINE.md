# The decision engine

`engine::decide(claim, slot) -> Decision` is a **pure function**: it does no I/O, and the same input always produces the same output. `slot` holds every stored fact of the claim's `subject.attribute`, in any status and any context.

## Inputs

A claim after normalisation:

| field | example | notes |
|---|---|---|
| `subject` | `server_a` | lower-case, spaces and dashes become `_` |
| `attribute` | `python_version` | same normalisation |
| `value` | `3.12.4` | compared case-insensitively after trimming |
| `context` | `prod` | defaults to `global` |
| `valid_from` | `2026-03-20T00:00:00Z` | when the fact became true |
| `source` / `trust` | `ops-team` / `0.91` | trust is **learned** for each source |
| `multi` | `false` | from the claim or the stored attribute schema |

Below, **cur** is the current (or stale) fact in the same context, and `M = TRUST_MARGIN = 0.2`.

## The table, evaluated top to bottom

| # | condition | verdict | effect |
|---|---|---|---|
| 1 | nothing current in this context, but other contexts exist | **COEXIST** | new `current` fact |
| 2 | nothing current at all | **NEW** | new `current` fact |
| 3 | multi-valued and the value is already present | **DUPLICATE** | corroborate it |
| 4 | multi-valued and the value is new | **COEXIST** | new `current` fact |
| 5 | same value as cur, and `valid_from ≥ cur.valid_from` | **DUPLICATE** | corroborate cur (re-validates it if stale); refute disagreeing quarantined claims |
| 6 | `valid_from < cur.valid_from`, so the claim is about the past: | | find the historical fact *h* whose interval covers `valid_from` |
| 6a | *h* has the same value | **DUPLICATE** | corroborate *h* |
| 6b | *h* starts at exactly the same instant | **QUARANTINE** | conflicting account of the same moment |
| 6c | `trust + M < h.trust` | **QUARANTINE** | low-trust rewrite of history |
| 6d | otherwise | **BACKFILL** | *h* is cut at `valid_from`; the new historical fact runs to *h*'s old end |
| 6e | no *h*, because the claim precedes everything known | **BACKFILL** | historical fact ending where the next known fact starts |
| 7 | value refines cur (`3.12` → `3.12.4`, `ubuntu` → `ubuntu-22.04`) | **MODIFY** | cur becomes `historical`, `valid_to = valid_from` |
| 8 | a quarantined claim in this context has the same value from a **different** source | **REPLACE** (promote) | combined confidence `1 − Π(1 − tᵢ)`; the quarantined claim becomes `merged`; every source involved is rewarded |
| 9 | `trust + M < cur.trust` | **QUARANTINE** | held, not believed |
| 10 | otherwise | **REPLACE** | cur becomes `historical`, `valid_to = valid_from`, `superseded_by = new` |

After a **MODIFY** or **REPLACE**:

- **REJECT:** quarantined claims in the slot that disagree with the new value become `rejected`. Each one's source gets `beta += 2`.
- **CASCADE:** a breadth-first walk over `deps` marks every `current` fact that depends on the changed slot as `stale`, directly or transitively, with a note that explains the chain.

## Confidence and trust

- A new source's trust is seeded from the declared `trust`: `alpha = 10t`, `beta = 10(1 − t)`.
- Independent corroboration (a different source): `alpha += 1` for both sources, and confidence rises by `(1 − c) · trust · 0.5`, capped at `0.99`.
- Repetition by the same source refreshes `last_verified` only. It is not evidence.
- A refuted quarantined claim costs its source `beta += 2`.
- Volatility: if an attribute has a half-life *h*, recall reports `confidence · 0.5^(days since latest evidence / h)`. Below `0.4` the fact is flagged `needs_reverification`.

## Guarantees, tested in `tests/invariants.rs` on 30,000 randomised claims

1. For single-valued attributes, each `subject.attribute@context` has **at most one** current fact.
2. The valid-time intervals of believed facts **never overlap**.
3. Every historical fact has a closed interval, and `valid_to ≥ valid_from`.
4. `superseded_by` always points to a fact in the same slot and context.
5. A time-travel recall returns at most one belief, and that belief's interval contains the instant.
6. Quarantined and rejected claims are never returned as answers.
7. Every stale fact has a dependency.
8. Replaying the same claim stream gives the **same verdicts and the same final memory**.

## Known limits

- Values are compared literally after normalisation. The calling agent should extract canonical values: `3.12`, not `python three twelve`.
- Refinement detection is prefix-based (`3.12` → `3.12.4`).
- Cascade marks dependents stale; it does not re-derive them.
