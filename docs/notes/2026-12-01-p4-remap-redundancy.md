# P-4: are the title's page-alias remaps redundant? (measured: no)

P-4's cost is the title's page-mapping copies (`CopyPageMappingsBatchX` to
`xmem::map_alias` to `alias_as`): under `nvidia-swap` the card time collapses
and this prep work is the frame's wall (about 18 ms of a 26 ms prep in the
earlier breakdown). `alias_as` unmaps the target `to` then recreates a view of
the source `from` page by page. A natural hypothesis was that the title often
re-aliases pages `to` already shows, so the recreated views do nothing — a
*redundant remap* a switch could skip. This note measures that share before
writing any skip, because a wrong skip leaves stale pages (garbage) and is
device-loss-sensitive.

## The counter

While the streaming log is on (`LEONIDA_DSTORAGE_LOG`), each `alias_as` call,
before it unmaps `to`, compares what `to` currently shows against `from` page
by page and tallies:

- **remaps** and **pages** — every alias call and the pages it maps;
- **redundant remaps / pages** — those where `to` already showed exactly the
  same section page as `from` for the whole range (an identical view would be
  recreated);
- **live-target remaps** — those whose `to` already showed *some* page. Only a
  live-target remap can possibly be redundant; a remap into an empty slot never
  is.

The tally is emitted once a second as a new `MR` streaming-log line next to the
existing `M` cost line, which is unchanged. With the log off the counter costs
nothing (the same gate as the sibling mapping counters), and it never changes
behaviour.

## Result: no redundancy, and no live target at all

Hardware: RTX 5070, Ryzen 7 7800X3D, driver 621.40, Windows 11. Diagnostics
build, `base, nvidia-swap` profile (the card's shipped default), Series X,
opening into the first world minute, two unattended runs of about 330 s. Both
reached the world (64–65 s), stayed stable (no crash report, no device loss),
about 20.8 fps rendered with about 22 ms of CPU prep a frame.

| Run | Remaps | Redundant | Live-target |
|---|---:|---:|---:|
| 01 | 382,261 | 0 (0.000%) | not yet counted |
| 02 | 394,540 | 0 (0.000%) | 0 (0.00%) |

Two findings, consistent across both runs:

1. **No remap is redundant.** Across ~390 k alias calls, `to` never already
   showed the page `from` maps there. The redundant-remap skip has nothing to
   skip here; the alias-mapping cost is genuine view work, not repetition.
2. **Every remap targets an empty slot.** Run 02 counted zero live-target
   remaps: `to` showed nothing at the moment of the alias. So the title (or the
   path feeding it) has already cleared the target before each map; the `unmap`
   inside `alias_as` has nothing to remove, and the cost is purely creating the
   source view.

Each run also mapped exactly one page per call (remaps equal pages), so
`alias_as`'s run-coalescing (one view per consecutive run) never engages: the
title issues single-page aliases. The frame's page-mapping cost is a large
volume of single-page view creations into empty slots.

## What this rules in and out

- **Out:** a switch-gated redundant-remap skip. There is no measured redundancy
  to recover on this scene and card, so it would never fire and only adds
  stale-page risk. Not built.
- **In (future P-4):** the lever is the per-page view-creation volume itself,
  not repetition. The title's page maps arrive one page at a time; coalescing
  contiguous single-page maps from one `CopyPageMappingsBatchX` batch into fewer
  host views (where the pages are a consecutive section run) would cut view
  creations without changing what is shown. That is a batch-level change in the
  GPU page-mapping queue, device-loss-sensitive, and a separate measured PR.

One card, one scene. The redundant share could differ on another title moment
or GPU; the counter stays as a gated diagnostic to re-measure cheaply.

## The batch path bypasses run-coalescing (the real P-4 lever)

Reading the mapping path end to end sharpens where the view work actually is.
`CopyPageMappingsBatchX` (`queue.rs`) gathers every range of a batch and hands
them to `xmem::map_aliases` at once. With `LEONIDA_MAP_THREADS` > 1 (8 by
default) `map_aliases` flattens the batch to single pages and maps them through
`change`, which **creates one host view per page** and never folds consecutive
pages into one view. The run-coalescing in `alias_as` (one view per consecutive
section run, `LEONIDA_MAP_RUNS`) only runs on the single-threaded path
(`side_by_side() <= 1`), so with the default thread count it is bypassed — and
in any case the title issues single-page aliases, so that path has no run to
fold either.

So the per-page view count the frame pays is the batch's page count, whether or
not the pages it maps are a consecutive section run that one view could cover.
Whether folding them would help depends on how many of the batch's pages *are*
such a run — which the existing counters do not measure:

- The sibling `M`-line fields count runs *within one `alias_as` call*
  (`slices.len() - runs.len()`). The title's single-page aliases make that
  field 0 by construction; it says nothing about runs *across* the batch's
  pages in `change`.

A first streaming-log run (RTX 5070, `base,nvidia-swap`, first world minute)
was cut short by the host's low-memory reaper (the title's ~24 GB working set
on a 32 GB PC — the P-8 constraint), but ran long enough to confirm the volume:
about 188,000 pages mapped with 0 within-call run continuation, i.e. single-page
aliases as above. It did **not** measure the batch-path (cross-page) run share;
reading `M`-field 0 as that share would be wrong.

## The `MB` batch-coalescing counter (added here)

To measure the batch-path share directly, `change` now tallies, while the
streaming log is on, how many of the pages it maps **continue a consecutive
section run** — the op maps the address one page past the previous op's, from
the next page of the same section (`xmem::run_continuations`, pure and
unit-tested). The tally is emitted once a second as a new `MB` streaming-log
line (`mapped pages`, `run-continuation pages`) next to `M` and `MR`; with the
log off it costs nothing (the same gate), and it changes no behaviour.

`run-continuation / mapped` is the share of per-page view creations a batch-path
coalescer could remove. It is the measurement that must come before building the
coalescing itself (device-loss-sensitive: a wrong fold maps stale pages), the
same discipline the redundant-remap counter above followed. Not yet read on a
run: a surviving streaming-log run is blocked by the memory reaper until P-8
frees enough of the working set. If the share is small, batch coalescing is not
worth its risk; if large, it is the P-4 lever to build next (fold each run into
one view in `change`, reusing the multi-page view the single-threaded path
already makes).

One card, one scene, and the batch-path share is still unmeasured on a run.

## Measured on the game: page-mapping is not the prep bottleneck under nvidia-swap

Two runs now completed (RTX 5070, `base,nvidia-swap`, `LEONIDA_TEXTURE_BUDGET_MB=2500`
+ `LEONIDA_ALLOCATOR_TRIM=1` to fit the working set in 32 GB so the host low-memory
reaper does not kill them; first world minute, ~270 s), and they overturn the premise
that P-4 is the ~18 ms prep wall:

- **The batch path is not used here.** `side_by_side()` returns 1 whenever `SOFT_VIEWS`
  is set, and `nvidia-swap` sets it. So page maps take the single-threaded soft/lazy
  view path, not `change`; the `MB` counter stayed 0 even with `LEONIDA_MAP_THREADS=8`.
  Batch coalescing is moot for this profile.
- **The page-mapping syscalls are cheap.** Over 270 s: ~366 k pages, unmap 3.5 s,
  map 1.3 s, split 0.5 s, total map-copy time ~8.7 s — about **1.5 ms per frame
  equivalent**, and it runs on the title's below-normal **streaming thread**
  (`lift_thread`), off the frame's prep path. `SOFT_VIEWS` defers real view creation,
  so the per-page view cost the earlier breakdown feared is not paid on the frame.
- **Prep is copies, not page mapping.** The diag frame line on world frames:
  prep 13–25 ms = **copies 5–11 ms** (title-memory copies, P-3) + textures 0.2–1 ms +
  heap-buffer pass ~1 ms + ~8 ms unitemised; page mapping is not in it. The GPU is
  ~27 ms when the frame is GPU-bound. So the smoothness levers are copies (P-3) and the
  GPU, not P-4 page-mapping.

**P-4 verdict:** on this card and profile, page-mapping view work is neither the prep
cost nor on the critical path, and the title's single-page, no-run aliases leave
nothing to coalesce on any path. A page-mapping coalescer would not measurably help
smoothness. The `MB` counter stays as a gated diagnostic for a `SOFT_VIEWS`-off build,
where the batch `change` path is used; the redundant-remap counter likewise. The
earlier "~18 ms of prep is page-mapping" figure was a misattribution of the unitemised
prep share. (The `TEXTURE_BUDGET_MB` cap needed to survive the run also inflates GPU
and copies by re-streaming textures, so these are an upper bound; the memory
constraint, P-8, is the real limiter.)

## Validation

- `cargo clippy -p leonida-hle --all-targets` and `--all-features` clean;
  `cargo test -p leonida-hle` and `cargo xtask policy` (439 files) pass.
- The counter is behind the streaming-log gate and changes no behaviour with it
  off; the `M` cost line is untouched, the `MR` line is new.

Investigation, implementation and measurement are AI-assisted. Only figures and
authored prose are published; game data (shots, logs, the streaming log itself)
stays private and outside the repository.
