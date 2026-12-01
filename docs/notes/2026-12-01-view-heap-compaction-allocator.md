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

## Remaining (the integration, for a run to validate)

1. Per view heap, when the switch is on: a `Remap` over the title-slot region and
   a remap-table buffer (`title index -> physical slot`), bound to shaders as a
   root SRV (like the title-memory directory).
2. The descriptor write redirect: the mirror writes a slot's descriptor to
   `remap.physical(index)` and applies the `Change` to the buffer (and nulls an
   evicted physical slot); `HostHeap::cpu`/`at` map a title index through the
   remap, dynamic slots unchanged.
3. Touch on a draw's read of a slot, so a slot read but not re-written stays live.
4. The translator change: `marked_heap_handle` reads `remap_table[index]` instead
   of clamping the index to the null slot (part of the shader-cache key).

That integration reworks every descriptor access, so it is device-loss-sensitive
and must be validated on the heavy scenes where the drop shows before the switch
could be considered on. It is not done here; this foundation lands the validated
allocator and the switch so the integration can build on a tested core.
