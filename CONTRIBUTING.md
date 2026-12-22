# Contributing to `backsplice`

Thank you for contributing to `backsplice`.

## Prerequisites
- Rust `1.88+` (edition `2024`) with `rustfmt`, `clippy`, and `cargo-deny`
- Python `3.12+` with `uv` (and `pyarrow`, `pytest`, `maturin` for native bindings)
- Node.js `22+` and `pnpm` for `web/`

## Local Verification Gate
Every pull request must pass the repository verification gate with zero warnings:

```bash
git config core.hooksPath .githooks
./scripts/verify_gate.sh
```

## Coding Standards
- License header / package license: `Apache-2.0`.
- Enforce ASCII-only source files in `.rs`, `.lean`, `.ml`, and `.mli` (checked by `.githooks/pre-commit`).
- Never bypass git hooks (`--no-verify`) and never commit editor/agent configuration directories.
- Keep `CONTRACT.md` invariants (`INV-01` through `INV-05`) mapped to failing-if-violated tests in `docs/INVARIANTS.md`.
- Maintain strict honesty in documentation and benchmarks: never present projections or synthetic fixtures as live GPU or Linux `rr` hardware measurements.

## Pull Request Process
1. Fork and branch from `main` using a descriptive branch name.
2. Add focused tests for every behavior change or bug fix.
3. Run `./scripts/verify_gate.sh` locally.
4. Use conventional commit messages (`feat:`, `fix:`, `docs:`, `test:`, `chore:`).
