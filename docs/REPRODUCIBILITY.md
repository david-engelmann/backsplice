# Reproducibility Guide

## Pinned Versions (v0.1.0)

- Rust: `edition = "2024"`, MSRV `1.88`, verified locally on `rustc 1.100.0` / `cargo 1.100.0`
- Key Rust dependencies: `gimli = "0.34"` (`0.34.1`), `object = "0.37"` (`0.37.3`), `arrow = "60.2"` (`60.2.0`), `pyo3 = "0.30.1"`, `pyo3-arrow = "0.21.0"`
- Python: `>= 3.12` (verified on CPython `3.12.13`; headers verified against CPython `3.14.3` and `3.14.3+freethreaded`)
- Web UI: React `19`, TypeScript `5.8`, Vite `6`, Vitest `3`, `pnpm`

## Fresh-Clone Verification

```bash
git clone https://github.com/david-engelmann/backsplice.git
cd backsplice
git config core.hooksPath .githooks

# Build CLI + Python extension and install web deps
cargo build --bin backsplice
uv sync --frozen || uv sync
pnpm --dir web install --frozen-lockfile

# Run all 6 verification gates
./scripts/verify_gate.sh
```

On macOS hosts where Homebrew installs an alternate `rustc` ahead of rustup, prepend rustup to `PATH`:

```bash
export PATH="$HOME/.cargo/bin:$PATH"
```

## Regenerating Fixtures and Web Data

All five `fixtures/native-bug-suite/` transcripts and the React 19 UI bundle are deterministically generated:

```bash
python3 scripts/generate_fixtures.py
cargo build --bin backsplice
python3 scripts/export_web_fixtures.py
```

## Running the Local Benchmark

```bash
cargo run --release --bin backsplice -- bench --dir fixtures/native-bug-suite --iterations 500
```

Benchmarks measure local CPU slicing, twin-trace bisection, and Arrow IPC stream encoding latency over the recorded transcripts. Hardware specifications for published numbers are recorded alongside the table in `README.md`.

## Platform Support Matrix

| Capability | Linux x86_64 (PMU) | Linux (CI / Container) | macOS Apple Silicon |
| :--- | :--- | :--- | :--- |
| `TranscriptReplayBackend` slicing & `diff-runs` | Supported | Supported | Supported |
| DWARF v5 unwinding & `DW_OP_*` eval (`gimli 0.34`) | Supported | Supported | Supported |
| Out-of-process CPython `3.12..3.14t` decoding | Supported | Supported | Supported |
| `PyO3 0.30.1` + `pyo3-arrow 0.21.0` `PyCapsule` | Supported | Supported | Supported |
| MCP stdio server & `pytest --backsplice-on-fail` | Supported | Supported | Supported |
| Live `rr` RSP backend (`LiveRrBackend`) | Compiled & supported (untested on this Mac) | Compiled (requires PMU/ptrace for live capture) | Explicitly returns `PlatformUnsupported` |
| GPU/Triton/H100 validation | Pending Databricks validation | Pending Databricks validation | Not applicable (no NVIDIA GPU) |
