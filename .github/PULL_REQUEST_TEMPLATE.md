## Summary
<!-- Briefly describe the change and which invariant or spec requirement it touches. -->

## Invariant Impact
- [ ] `INV-01` Instruction-exact replay provenance
- [ ] `INV-02` Cross-runtime managed/native stitching
- [ ] `INV-03` DR0-DR3 watchpoint multiplexing & `T05replaylog:begin;`
- [ ] `INV-04` Twin-trace divergence bisection
- [ ] `INV-05` Cross-platform deterministic CI
- [ ] Docs/no invariant impact

## Verification
- [ ] `./scripts/verify_gate.sh` passes locally
- [ ] New or updated tests fail if the invariant is violated
- [ ] No forbidden agent/IDE config files or non-ASCII bytes in `.rs` sources
