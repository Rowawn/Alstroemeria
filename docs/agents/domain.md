# Domain Docs

How the engineering skills should consume this repo's domain documentation when exploring the codebase.

## Before exploring, read these

- **`GLOSSARY.md`** at the repo root.
- **`docs/adr/`**: read ADRs that touch the area you're about to work in.

If any of these files don't exist, **proceed silently**. Don't flag their absence; don't suggest creating them upfront. The `/domain-modeling` skill (reached via `/grill-with-docs` and `/improve-codebase-architecture`) creates them lazily when terms or decisions actually get resolved.

## Spec and roadmap

- **`docs/SPEC.md`** is the source of truth for architecture and decisions. Read only the numbered sections the task needs.
- **`docs/ROADMAP.md`** is the source of truth for milestones and current scope.
- ADRs record the reasoning behind a decision; they don't replace the spec. A decision that changes the spec still updates `docs/SPEC.md` in the same commit.

## File structure

This is a single-context repo:

```
/
├── GLOSSARY.md
├── docs/
│   ├── SPEC.md
│   ├── ROADMAP.md
│   └── adr/
├── crates/
├── src-tauri/
└── ui/
```

## Use the glossary's vocabulary

When your output names a domain concept (in an issue title, a refactor proposal, a hypothesis, a test name), use the term as defined in `GLOSSARY.md`. Don't drift to synonyms the glossary explicitly avoids.

If the concept you need isn't in the glossary yet, that's a signal: either you're inventing language the project doesn't use (reconsider) or there's a real gap (note it for `/domain-modeling`).

## Flag ADR conflicts

If your output contradicts an existing ADR, surface it explicitly rather than silently overriding:

> _Contradicts ADR-0007 (event-sourced orders), but worth reopening because…_
