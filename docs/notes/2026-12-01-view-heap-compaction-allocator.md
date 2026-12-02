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

## A reachable test for compaction: `LEONIDA_VIEW_HEAP_CAP`

The real NVIDIA cap (~1,000,000) is only overflowed by a draw reading a slot in
a heavy scene, which key-only unattended runs do not reach. `LEONIDA_VIEW_HEAP_CAP=<n>`
(diagnostics build, off by default) forces a smaller view heap so the overflow is
reachable in the opening. Keep `n` above the dynamic slots (`DYNAMIC`, 2^18) and
the live read set (~40 K) so compaction can still fit them; a few hundred thousand
works. It drops raw twins to keep the addressing simple and is part of the
shader-cache key (it changes the clamp constant), so warm the cache with it set.

Measured, RTX 5070, opening cutscene, `cap = 400000` (so the fitted title region
is 400 K − `DYNAMIC` ≈ 138 K):

- **Compaction off:** stable, world reached, the picture renders. 259 title
  writes land past the fitted region (`index` up to 341,598), but all are
  `for_draw = false` — the title *streams ahead* to high slots it does not yet
  *draw*. No draw read a dropped slot, so no surface is visibly missing. (This
  is why a visible missing-surface still needs a genuinely heavy scene: the
  opening's draws are low-index.)
- **Compaction on:** no device loss and no crash, and the past-cap drops fall
  259 → 0 (the overflowing writes are remapped, not dropped) — but the picture
  is **entirely black**. So the write-remap path runs without crashing, but the
  host-side addressing is wrong, which the cap makes reproducible in the opening.

So the cap turns the ON-path addressing into a reachable, unattended test (black
vs renders), without needing a heavy scene. The missing-surfaces *benefit* still
needs a heavy scene (draws reading sparse high indices), but the device-loss /
corruption risk — the hard part — is now testable here.

**Primary cause of the black** (to fix first): `heap_buffer_pass` walks
`buffer_changes()` / `buffer_slots()`, which `note_buffer` fills with the
**physical** index `mirror` passed it, and calls `look(index)` → `mirror(index)`
→ `remap_touch(index)`, which treats that physical number as a *title* slot. So
the buffer pass re-remaps physical slots as if they were title slots, writing
bogus `remap_table` entries and churning the LRU — corrupting the whole table.
The metadata arrays (`made`, `quick`, `tabled`, `buffers`, `changed`, `spanned`)
are all sized to `count` = the *fitted* (physical) slot count, so the sets
rightly hold **physical** slots; the bug is only in the consumers that re-read
the title heap from a physical slot. `mirror(index)` with a physical `index`
re-remaps it as a title, so the first idea was: reverse-map physical → title
(the LRU's `nodes[physical].title` already holds it) and call
`mirror(title_of(index))` in the buffer pass (`look`).

**That made it worse — a device loss (TDR).** The reason is deeper and is the
real design constraint: the buffer and texture *maintenance* passes run every
frame, on several threads, over thousands of slots, and `mirror` **touches the
remap LRU** (moves the slot to most-recently-used, assigns/evicts). Re-mirroring
from a maintenance pass churns the LRU and evicts slots that are *live* (being
drawn) but were not touched by a draw this pass — so a shader reads an evicted
(null) descriptor of a live resource and the device is lost. Only *draws* may
touch the LRU (they are what keeps a drawn slot alive); maintenance passes must
read the slot **without** touching it.

Two things are wrong when a maintenance pass calls `mirror(index)` with a
physical `index`:

1. `remap_touch(index)` treats the physical *number* as a new *title*, so the
   LRU fills with ~`fitted` fake titles and evicts the real live ones — the
   device loss.
2. Even `mirror(title_of(index))` (the real title) re-runs the whole of
   `mirror` — descriptor writes, `note_buffer`, stale handling — for thousands
   of slots a frame on several threads, racing the draws. (This was tried; it
   also lost the device.)

So the fix is a **non-touching read** for maintenance: read the view the slot
already holds (`made[physical]` → `view_at`, `HostHeap::view_at_slot`) and do
not re-mirror or touch the LRU. Only draws touch it (they are what keeps a drawn
slot alive).

Done on this branch: the buffer pass (`heap_buffer_pass`'s `look`) uses
`view_at_slot` when `HostHeap::remapping()` (compaction on); off, it re-mirrors
exactly as before (byte-identical). Measured under the cap: this alone does
**not** fix the device loss, because the texture upload pass
(`draw.rs`, the `due`-slots loop) still calls `mirror(index)` / `heap.handle(index)`
with a physical index — it injects the same fake titles while textures stream.
Remaining: give that loop (its `held` read, its view fetch, its `heap.handle`
calls, and the show-after flip) the same non-touching treatment — reads via
`view_at_slot`, `heap.handle` via the slot's title, and a flip that updates the
one descriptor without a full re-mirror. The `descriptor.rs` `mirror` calls are
all title-space (their handle is the title heap base + `index`·step, or from a
title handle), so they are already correct.

The cap harness makes each attempt testable (black / device-loss / renders) in
the opening; two device-loss attempts are recorded, so iteration stopped here
(no tight loop) with the buffer-pass piece landed and the rest mapped.

## The texture-pass and draw-path index split landed (this commit)

The maintenance passes and the draw-side entries that cross the title/physical
index boundary are now split, all behind `remapping()` (off compaction they are
the identity and byte-identical; `cargo test -p leonida-gpu` 538 pass,
clippy clean):

- `HostHeap::mirror_at(index, handle, for_draw)` — `mirror`'s body at a physical
  slot already in hand, **without** `remap_touch` (no LRU churn). `mirror` is now
  `remap_touch` + the cap check + `mirror_at`.
- `Remap::title_at` / `HostHeap::title_at_slot(physical)` — the reverse map, for a
  maintenance pass that holds a physical slot and needs the title to read the
  title heap's descriptor.
- `HostHeap::remap_draw(title)` — `remap_touch` + the cap check, for a draw-side
  read that may touch the LRU (returns the physical slot, or `None` past the cap).
- `heap_textures` due loop: a `BySlot` wrapper maps `heap.handle` through the
  slot's title under compaction, and the three `mirror` calls became `mirror_at`.
- Draw side: `mirror_after` and `table_entry` map their title slot through
  `remap_draw` and use `mirror_at` + the physical slot for `tabled`; the
  pending-list flip (`flush_for_bake`) and the bake sources (`bring_bake_sources`)
  were given the same split. `publish_uploaded_slot` and `texture_slots_flip`
  already index by the physical slot, so they stay.

## But the ON-path device loss is earlier, not the texture pass

Measured under the cap (RTX 5070, nvidia-swap + `TEXTURE_BUDGET_MB=2500` to fit
32 GB): with the full split above the ON path **still loses the device before the
world** (`relay: fence did not reach 7; device removed`, world never reached).
Decisive: an earlier run that **skipped `heap_textures` entirely** under
`remapping()` (`LEONIDA_COMPACT_SKIP_TEXTURES=1`) lost the device with the **same**
pre-world fence error. So the first device loss is **not** in the texture pass (it
fires with the pass skipped); it is earlier — the read-path binding (the
`SLOT_REMAP` root SRV / the shader's `remap_index` read) or the write-redirect
that runs from frame 1 under the cap. The texture-pass split is correct and
necessary but cannot be validated until that earlier loss is fixed.

Ruled out by inspection: the remap buffer is `SLOT_STRIDES_COUNT` (2^21) dwords,
null-filled at creation, matching the shader's clamp — so an unmapped or past-cap
title slot reads the null slot (black), not out of bounds (garbage), and
`write_remap` only skips writes past `title_count`, leaving those at null. The
read path therefore yields black, not a device loss; the pre-world loss is not
the remap-table sizing. And since a build with `mirror_after`/`table_entry`
unfixed (the skip run) and this build with them fixed lose the device
*identically*, the loss is in neither the texture pass nor those draw entries —
it is the write-redirect or the relay/submission interaction under cap +
compaction.

## Breakthrough: the ON path has two separate bugs, now both scoped

Running compaction ON at the **real** ~1M cap (no `LEONIDA_VIEW_HEAP_CAP`, so the
title's ~488 K slots fit and nothing is evicted; RTX 5070, nvidia-swap +
`TEXTURE_BUDGET_MB=2500`) separated the two:

1. **Device loss = eviction.** Real-cap ON is **stable** (world at 65 s, no device
   loss, no crash, no "past the host heap", raw-view clamp 0, 0 buffer views
   refused). The pre-world device loss only happens under the **artificial cap**,
   which forces overflow and **eviction**. Evicting a title slot reuses its
   physical descriptor-heap slot; a D3D12 descriptor heap is read by the GPU
   during execution, so overwriting a slot an in-flight draw still reads is
   undefined — the "invalid command" device loss. The LRU never fences a physical
   slot before reuse. **Fix (heavy-scene):** don't reuse an evicted physical slot
   until the submissions that could read it have retired (a per-slot or
   cooling-queue fence), or key eviction off the frame fence.

2. **Black = a descriptor collision in the shared heap (mechanism not yet
   pinned, candidates below).** Real-cap ON renders **black** with no eviction,
   while **buffers render** (the buffer pass reads `view_at_slot` off the `made`
   record, not the heap). So the host copies (`made`) are right, but what the
   shaders read from the heap is not. The likely root is that the **one** host
   descriptor heap is used for both the title's own direct descriptor writes
   (host heap slot `T` = title slot `T`, for `T < count`, which holds at the real
   cap since the title's top slot was 487,731 < 1 M) **and** the compacted copies
   `mirror` writes at physical slots `P`. Those overlap: writing title `T`'s
   descriptor at `P` overwrites host heap slot `P`, which is title slot `P`'s own
   descriptor. So a read of a title slot whose physical copy landed on it (a
   table reads `table + k*32` = host heap base + title slot directly; a bindless
   read goes through `remap[T]`) can get the wrong title's descriptor, or a
   clobbered one — black.

   **Confirmed** by the allocator: `Remap::new` fills its free list so `touch`
   hands out physical slots **0, 1, 2 … (low first)**, and the title writes its
   own descriptors into those same low slots of the one shared heap (its top slot
   at the real cap was 487,731). So the physical (compacted) region and the
   title's own slot region are the **same low-index range in one heap**, and a
   compacted copy written at physical `P` overwrites the title's own descriptor at
   slot `P`. The read paths then disagree: a table reads the title slot directly
   (now clobbered), a bindless read goes through `remap`. Black follows.

   The fix is architectural, not a one-liner: the physical (compacted) region
   must be **disjoint** from the slots the title and its tables address — in
   practice a **separate** compact descriptor heap that the shaders read through
   `remap` *exclusively* (bindless and tables both), while the title keeps writing
   its own heap. Allocating physical slots from a range above the title's top
   does not generalise (the title may use its whole range). **Eviction fencing**
   (bug 1) is separate and heavy-scene only.

So the index split in this branch is correct and necessary (the `made` host
copies and the buffer path are right), and the remaining ON-path work is: pin
and fix the heap-sharing/black (iterable against the real-cap run — black, no
device loss, so not bound by the no-tight-loop rule), then eviction fencing for
the heavy scene. `LEONIDA_COMPACT_SKIP_TEXTURES` and the real-cap run are the
harnesses.

Kept draft, off by default, until the ON path renders under the cap and a
heavy-scene run confirms the surfaces.
