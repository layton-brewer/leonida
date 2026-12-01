# View-heap compaction: the LRU remap allocator (foundation)

The opt-in view-heap compaction (`LEONIDA_VIEW_HEAP_COMPACT=1`, off by default)
maps the title's sparse view-heap slot indices onto the dense physical range the
host can address, instead of clamping indices past the host cap to the null slot
(which drops a live descriptor at a high title index — see the measurement in
`2026-12-01-view-heap-past-cap.md`: the title reaches the top of a ~1.25 M heap
while only ~40 K slots are live at once).

## This note / commit

The pure LRU allocator (`descriptor::remap::Remap`) and the off-by-default
switch. With the switch off, nothing uses either, so behaviour is unchanged.

`Remap` maps a title slot to a physical slot in `0..capacity`: a touched slot
(written by the title, or read by a draw) is given a physical slot and moved to
the most-recently-used end; when the cache is full the least-recently-used title
slot is evicted, its physical slot reused and its remap entry pointed at the null
slot. The capacity (the host's title-slot region, ~737 K) is far above the live
working set (~40 K), so a live slot is never evicted; only slots nothing has
touched for a long time are, and those read null, as the title's own heap would
show for them once out of use. It is an intrusive array-based LRU: O(1) touch and
evict. `touch` returns the [`Change`] (the title/physical pair and any evicted
title) for the GPU side to write into the remap-table buffer the shaders read.

Tested: a touched slot is remembered and keeps its physical slot; distinct slots
take distinct slots until full; a full cache evicts the least-recently-used in
strict order; a re-touched (hot) slot is never evicted; capacity 0 remaps nothing.

## Integration progress

Built on this branch (all behind the switch; off is byte-identical):

1. **Remap table per view heap** (`RemapTable` on `HostHeap`): a `SLOT_REMAP`
   (251) root-SRV upload buffer, one dword per title slot giving its physical
   slot, with the LRU allocator that fills it. Bound in the draw's root-SRV loop
   like `SLOT_STRIDES`.
2. **Write redirect (done):** `HostHeap::mirror` remaps the title slot to a
   physical slot (`remap_touch`) and works on that physical slot — the descriptor
   is written at the physical slot (`cpu`/`copy_to`), its stride at the physical
   slot (`write_stride`), and the remap-table dword is updated (evicted slots
   nulled).
3. **Shader read redirect (done, this commit):** every view-heap index a shader
   reads is turned into its physical slot through `SLOT_REMAP` before indexing —
   the direct descriptor read and the raw twin (both in `raw_twin`, remapped once
   up front so the twin at `raw + physical` matches the mirror), and the
   `SLOT_STRIDES` element-stride read of a `ResourceHeap` buffer (`slot_word`).
   Samplers and `Table` strides are not remapped (separate heaps). Part of the
   shader-cache key and translation fingerprint.

## Remaining (the hard layer — the buffer/texture re-visit passes)

The one open ON-path gap, and why it is device-loss-sensitive. `note_buffer`
and `queue_texture` record which slots to re-visit in `buffers` / `changed` /
the texture queue, keyed by the **physical** index they receive from `mirror`.
But the consumers walk those sets as **title** slots: `heap_buffer_pass`'s
`look(index)` calls `heap.handle(index)` (the title heap's descriptor) and
`mirror(index)` (which remaps again), and the texture pass does the same. Under
compaction the two index spaces no longer coincide, so a physical slot in the
set is mis-read as a title slot — wrong refresh, double remap.

The fix keys the re-visit sets (`buffers`, `changed`, `queue_texture`) by
**title** slot while the per-slot descriptor-heap arrays (`made`, `quick`,
`written`, `twins`, `image_classes`) stay **physical**. `mirror` already has both
indices; the open work is the other descriptor entry points that today take a
single `index` and use it for both spaces:

- `note_buffer` / `queue_texture` — physical for `write_stride`, title for the
  sets (called from `mirror` and the texture show-after path below).
- `texture_slot_show_after` → `show_later` → `flip`, and `mirror_after` — these
  take a title index from the draw/texture side but index `made`/`quick`
  (physical-keyed) directly; each needs `remap_touch` up front (physical for the
  arrays) while still recording the title slot in the sets.

So the layer threads a title/physical split through every such entry, not just
`buffer_changes`. It touches the hot descriptor path on every slot, so it is the
layer that must be validated against a device loss, and it is why the ON path is
held until a heavy-scene run — the current branch's ON path is incomplete here
(the sets and the texture show-after arrays still cross index spaces). The
read-path redirects above are correct and off-identical; this host-side split is
the remaining work.

Validation note: the missing-surfaces drop this fixes only shows on the heavy
scenes that reach the top of the title's ~1.25 M heap, which the unattended
opening run does not reach (see `2026-12-01-view-heap-past-cap.md`). So an ON
run can confirm *no regression / no device loss* on reachable scenes, but the
missing-surfaces fix itself needs a heavy-scene run to confirm. Kept draft,
off by default, until that run.
