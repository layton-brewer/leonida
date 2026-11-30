# UP-1: AVX2 skip-check bypass from upstream, startup checks already present

Partial progress on UP-1, porting low-risk startup/robustness commits from upstream
[Marvisak/VIctory](https://github.com/Marvisak/VIctory). Three were considered.

## What the three commits do

- **534e1dd** adds an AVX2 pre-flight check before title code runs: Xbox Series binaries are built
  for Zen 2 and use AVX2 throughout, so without it the title dies on its first such instruction with
  nothing saying why. The commit also adds an environment-variable bypass for CPU emulators (such as
  Intel SDE) that execute AVX2 without reporting the feature bit.
- **e9cb14a** stops with a clear message when the title's own DLLs are missing from the game folder,
  instead of trapping deep inside the first call into an unbound import.
- **a3acc87** checks that the required startup archive is present before executing the known build.

## What was already in this fork

The AVX2 clear-message check and the missing-title-DLLs message already exist on `main`. They were
written natively for this fork as item **U-5** in commit `e7329fb`
("feat(cli): U-5 clear messages for no AVX2, missing title DLLs and error 1455"), which also covers
the Windows error 1455 (paging-file) message. The fork's missing-DLL logic (`absent_title_dlls`) is
in fact more complete than upstream e9cb14a: it follows static imports transitively (breadth-first)
rather than only the main image's direct edges. Re-porting either commit would have duplicated
existing functions, so the checks themselves were not ported again.

## What was ported

Only the one piece that was genuinely absent: **534e1dd**'s skip-check bypass. `check_avx2` in
`apps/leonida/src/run.rs` now takes the value of `LEONIDA_SKIP_CPU_CHECK` and runs even when AVX2 is
not detected if it is set to `1`. Off by default; it only matters when the AVX2 gate would otherwise
fire, so it changes nothing for ordinary hardware. The failure message now names the switch. The
upstream env name `VICTORY_SKIP_CPU_CHECK` was mapped by hand to `LEONIDA_SKIP_CPU_CHECK`
(the rename-from-upstream mapping). Unit tests cover the bypass and that other values still fail.

## Deferred

**a3acc87** is not ported. It touches `crates/leonida-game/src/lib.rs` (outside this change's scope)
and adds a startup-archive filename whose asset-policy status needs the maintainer's review before
it enters the tree. Left for a later pull request.

## Also considered: 42961e8 (GPU TDR warning) — already present, GPU-scoped

**42961e8** ("GPU: log the TDR settings, and warn when a GPU hang would freeze the PC") reads
Windows' timeout-detection-and-recovery values (`TdrLevel`, `TdrDelay`, `TdrDdiDelay`) from the
registry when the host device is made, logs them, and warns when `TdrLevel` is 0 (a GPU hang
freezes the whole PC instead of ending the run with a device removal) or 1 (a blue screen). It is
not a CLI startup check: it lives entirely in `crates/leonida-gpu` (a new `tdr.rs`, wired into
D3D12 device creation in `host.rs`).

It was not ported, for two independent reasons. First, it is already in this tree:
`crates/leonida-gpu/src/tdr.rs` carries the same `Tdr`/`warning()`/`log()` with the identical
level-0 "freezes the whole PC" and level-1 "blue screen" warnings. It arrived through the
VIctory-NVIDIA crate import (`274c188`, `42db14c`), not through U-5. Second, even if it were
absent, its logic belongs in `leonida-gpu` (GPU init), outside this CLI-startup change's scope, so
it would be deferred rather than forced into the CLI.

## Measurement

These are startup-robustness changes (a pre-flight gate and its bypass), not a rendering or
frame-time change, so there is nothing to measure as frame time: no before/after frame figures were
taken, and none apply. The bypass was exercised only by the unit tests.
