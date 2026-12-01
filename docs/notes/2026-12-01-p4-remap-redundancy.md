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

## Validation

- `cargo clippy -p leonida-hle --all-targets` and `--all-features` clean;
  `cargo test -p leonida-hle` and `cargo xtask policy` (439 files) pass.
- The counter is behind the streaming-log gate and changes no behaviour with it
  off; the `M` cost line is untouched, the `MR` line is new.

Investigation, implementation and measurement are AI-assisted. Only figures and
authored prose are published; game data (shots, logs, the streaming log itself)
stays private and outside the repository.
