# R-1 / view heap: the title writes past the host cap (missing surfaces are real)

The host's shader-visible view heap is capped at 1,000,000 descriptors on this
NVIDIA card. The title's own heap is larger (~1.25 M). `changed_slots` clamps
the slots it mirrors to the host's `fitted` limit (`null - extra` = 1,000,000 -
262,144 = 737,856); slots the title writes above that are dropped and read a
null descriptor. This measures whether the title actually reaches up there.

## Diagnostic

`changed_slots` (diagnostics builds only) warns, on each new maximum, when the
title writes a view-heap slot past the host cap, before the clamp.

## What a world run shows (RTX 5070, first gameplay room, figures only)

- The title writes descriptors up to slot **1,245,184 — the very top of its
  ~1.25 M heap**. 175 distinct "past the cap" maxima were logged; slots
  737,856 .. 1,245,184 (~507,000 of them) are clamped and dropped.
- Zero dynamic-slot refusals: the 262,144 dynamic slots have headroom in this
  scene (nothing starved).
- The concurrent live set is ~40,000 (the texture queue), far under the cap:
  the title re-uses a small working set across its whole index range (streaming).

## What this means

- Missing surfaces from the cap are **real**: ~507 K title slots are dropped. In
  the reachable opening scenes nothing visibly broke (the dropped slots are not
  referenced for visible surfaces there), but the title does use the full index
  range, so heavier scenes can reference a dropped slot.
- A **rebalance cannot fix it**: the title spans 0 .. 1.25 M, which is larger
  than the 1 M the host can address at all, whatever the split between title and
  dynamic slots.
- A **dense compaction is feasible** (live set ~40 K ≪ 1 M) but not trivial:
  every shader indexes the view heap by the title's own slot number, so the fix
  is
  1. a CPU dense allocator: title slot (0 .. 1.25 M, sparse) → physical slot
     (0 .. <1 M), assigned on write, reclaimed as the working set turns over;
  2. a remap-table buffer (title index → physical slot) the CPU fills;
  3. a change to the translator's view-heap index lowering: read
     `remap_table[index]` instead of clamping `index` to the null slot — one
     extra buffer load per descriptor access, bound to every shader.

That is a focused, days-scale renderer change, not multi-week, but it is high
risk (a wrong remap is a wrong descriptor everywhere — garbage or device loss)
and it changes every descriptor access, so it must land behind a `LEONIDA_*`
switch, off by default, and be validated on the heavy scenes where the drop
shows before it could be considered on.

## Not done here

The compaction itself is not implemented: it needs heavy-scene validation that an
unattended opening run cannot give, and it is a dedicated, switch-gated effort.
This note ships the measurement that proves it is needed and bounds it. The
earlier "multi-week" estimate was wrong; the design above is the concrete, bounded
plan.
