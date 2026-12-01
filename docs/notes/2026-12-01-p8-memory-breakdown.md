# P-8: where the ~24 GB goes during play (measured)

P-8 is the memory the game uses during play. On a 32 GB PC this is also what
makes an unattended run get reaped for low memory, so it blocks every other
game-gated measurement. This note breaks the footprint down from the
diagnostics build's existing memory logging (`copystat::log_memory_map` and
`log_memory`, on by default in the diagnostics build; no new code), so the
reductions can target the biggest resident categories.

No new run: the figures are read from a normal opening+streaming diagnostics run
(RTX 5070, Ryzen 7 7800X3D, Windows 11, `base, nvidia-swap`, first world minute).
Figures only; the log stays local.

## The whole footprint

The process summary at a steady point in the first world minute:

> 26,798 MB private committed, **20,219 MB of it resident**; the PC had
> **2,776 MB free** and 2,185 MB left to commit.

So at play the game holds about 20 GB resident and leaves under 3 GB free on a
32 GB machine — the margin the low-memory reap lands in. Committed is higher
than resident because large regions are reserved, not backed (the page pool and
most of the write-combined range).

## By address-space kind (committed / resident)

From `memory map` (294 k regions):

| Kind | Committed MB | Resident MB |
|---|---:|---:|
| Files and other mappings at host addresses (driver shader cache, pipeline library) | 7,395 | **6,053** |
| Other private allocations of 1 MB and more | 6,040 | **5,876** |
| Windows of title memory and other 4 MiB allocations | 3,081 | 2,406 |
| The title's heaps (private, console addresses) | 4,742 | 2,122 |
| Views of the title's pages (mapped, console addresses) | 4,828 | 1,897 |
| Write-combined (buffers shared with the card) | 11,285 | 1,461 |
| Process heap segments | 1,276 | 1,265 |
| Programs and libraries | 510 | 232 |
| The title's page pool (mapped, 1 GB and more) | 6,236 | 0 |
| Other private under 1 MB | 2 | 1 |
| **Total** | ~45,395 | ~21,313 |

What this crate knows it holds (alive, same run):

- **Host texture copies: 5,701 MB** (23,046 alive; 101,406 placed in title memory).
- **Host copies of title memory: 4,054 MB** (4,370 alive), of which **2,988 MB**
  are the 4 MiB page windows (719 outside buffers) — the same windows that
  carry P-4's page-mapping cost.
- Title's own heaps: 2,122 MB resident.
- Snapshot buffers: 18 MB (15 kept) — not a factor.
- Our own small-block allocations: ~1,574 MB in 1.36 M blocks.

The "other private of 1 MB and more" bucket (5,876 MB resident) is, by
allocation size: **4 blocks of ~1,024 MB = 2,829 MB**, then 21x31.7 MB,
19x32 MB, 1x401 MB, 41x8 MB, and a long tail. The four ~1 GB blocks are the
single largest unattributed group; this address-space diagnostic cannot name
their owner (they are not the heap snapshot buffers, which total 18 MB) — the
next step attributes them from the allocation sites.

## Reduction candidates, biggest resident first

Each is a hypothesis to be measured before/after on this card, and anything
that could drop a texture or lose the device goes behind a `LEONIDA_*` switch.

1. **Host texture copies (5.7 GB alive).** The host keeps a copy of placed
   textures. How many are kept past their last use, and whether the pool can be
   trimmed harder when memory is tight, is the biggest single lever. Needs the
   texture-pool lifetime measured (`LEONIDA_TEXTURE_POOL`, texture catch-up).
2. **Driver file mappings (6.0 GB resident).** The driver's shader cache and the
   pipeline library are memory-mapped; their resident share is OS page cache.
   Trimming the working set of the mapped pipeline-library file is already
   partial (178 MB let go so far); how far it can go without a stutter is a
   measured question.
3. **The four ~1 GB private blocks (2.8 GB).** Unattributed here; attribute them
   from the allocation sites, then decide if they are reducible (pool high-water
   marks, a staging reserve).
4. **Page windows (3.0 GB in windows over 2.8 GB of title memory).** The extra
   0.2 GB is memory covered by more than one window; P-4's window work and
   window reuse bear on this.

None of these is shipped here; this note is the measurement that picks the
target. The first dedicated P-8 PR takes candidate 1 or 3, with a before/after
on the RTX 5070 and the switch off by default.

## Validation

Documentation only: no code change. The figures come from the diagnostics
build's existing memory logging. AI-assisted. No game data: category figures
only; the run log stays local and outside the repository.
