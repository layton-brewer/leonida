# C-9: leonida-gpu write-watch tests flake under parallel load

## What flakes

Under a full-workspace `cargo test` (many test threads), one or two tests in
`leonida-gpu` fail, a different one most runs, and pass on re-run or with
`--test-threads=1`. Seen repeatedly on 2026-11-30 across several unrelated
branches, so it is pre-existing, not a regression. The tests seen failing are in
`watch::tests` (e.g. `faults_that_take_no_lock_tell_the_same`,
`a_write_told_at_one_view_is_reported_at_the_others`,
`what_is_put_in_beside_the_guards_is_told_at_every_view`,
`tracked_placeholder_replaced_by_private_memory_is_no_known_hole`,
`what_the_kernel_writes_through_is_not_guarded_for_another_view`), and at least one
each in `descriptor::host::tests` and `texture::ahead::tests`.

## Why (root cause, read from `watch.rs`)

These tests exercise the real write-watch machinery: they allocate memory, protect
pages with `VirtualProtect`, and let a process-global vectored exception handler
catch the faults. The handler and the bookkeeping it touches are process-wide, not
per-test:

- global fault counters `FAULTS[6]` (and `WAITS`, `SLOW`, `EARLY`, `ASKED`), which a
  faulting page-guard anywhere in the process increments, and which some tests
  assert on;
- block-indexed registries `PUBLISHED`, `PROTECTED`, `BESIDE`, `OPENING`, `TOLD`,
  `ALIASED`, and `OPENED` / `IN_BOOKS`, keyed by address block.

When two of these tests run at once, a fault raised by one is handled against the
shared counters and registries while the other is mid-assertion, so a count or a
guarded-bit check sees the other test's effect. It is parallel-load only; alone
each test sets up and tears down its own state correctly.

## Recommended fix (not done here)

A crate-level test serialization guard — `static TEST_SERIAL: std::sync::Mutex<()>`
in a `#[cfg(test)]` helper — acquired at the top of **every** test that installs a
page guard, raises a fault, or asserts on the shared counters/registries, across
`watch::`, `descriptor::host::` and `texture::ahead::`. Partial coverage does not
work: a guarded test still races any un-guarded test that touches the same global
state, so the guard has to cover all of them.

Why it was logged rather than written straight away:

- it spans three modules and many tests in a hot file that drives real OS page
  guards and a vectored exception handler, where a missed test or a lock held
  across a wait could deadlock or mask a real bug;
- the flake is intermittent, so a fix has to be verified by many repeated
  full-parallel runs, not one green run;
- PR #161 (c5-lints) already touches `watch.rs`; this should land on top of it to
  avoid a conflict in the same file.

Until then, `leonida-gpu` tests pass reliably with `--test-threads=1`, and the
flakes pass on a re-run.
