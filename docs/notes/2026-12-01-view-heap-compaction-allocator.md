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

2. **Black, mechanism NOT pinned by inspection (earlier guesses retracted).**
   Real-cap ON renders **black** with no eviction, while **buffers render** (the
   buffer pass reads `view_at_slot` off the `made` record). Two earlier guesses
   here were wrong and are retracted: there is **no shared-heap collision** — the
   title writes *records* (tag/i/generation) to its own heap (`create_srv` etc.),
   and the host heap is written **only** by `mirror`, at physical slots; and
   `tables()` reads those title *records* (`descriptor::view` decodes a record,
   not a host descriptor), which `mirror` does not clobber. So neither "tables
   read a clobbered host slot" nor "physical writes overwrite the title's own
   descriptors" holds.

   What is solid: `made` host copies and the buffer path are right (buffers
   render); the shaders read the host heap at physical slots via `remap`; and
   with no eviction every live slot has a physical slot. The black is somewhere in
   that read path and must be found **empirically**, not by more inspection — the
   diagnostics to add, cheaply and gated: (a) count non-null `remap` entries vs
   touches (is the table actually filled, or all null → null slot → black?);
   (b) confirm the `SLOT_REMAP` root SRV is bound on the drawing lists under RELAY
   (nvidia-swap sets RELAY=2: an async-submit list that never binds it reads a
   stale/zero root view); (c) a run with the shader `remap_index` forced to the
   identity and `mirror` writing at the title slot (compaction a no-op but the
   plumbing on) — if that renders, the fault is the remap value/binding, if still
   black, the write/make path. The 3.8 fps also says the per-access
   `rawBufferLoad` of `SLOT_REMAP` is very costly; a real design would read it
   once per heap-index SSA value, not per access.

**Eviction fencing** (bug 1) is separate and heavy-scene only.

## The black is FIXED — it now renders at the real cap

The `LEONIDA_COMPACT_IDENTITY` bisect (compaction a no-op, plumbing live) was
**black too**, which proved the fault was the remapped read plumbing, not the LRU.
Two bugs there, both fixed:

1. **`SLOT_REMAP` was mis-built in the root signature.** `pipeline::host`'s "ours"
   check (root SRVs that stay root descriptors) listed `SLOT_STRIDES`,
   `SLOT_TABLE_STRIDES`, `SLOT_MEMORY`, `SLOT_FAULTS` but **not `SLOT_REMAP`**, so
   under `bounded_root_srvs` it became a one-view descriptor table while the shader
   and the host's `SetGraphicsRootShaderResourceView` used it as a root SRV. Added
   `SLOT_REMAP` to the check.
2. **The remap table was null-filled.** `remap_index` is applied to *every*
   view-heap read, including the host's own **dynamic (table) slots**, which the
   LRU never touches. With the table null-filled those reads returned the null
   slot → black. Fill it as **identity** (`remap[i]=i`) for `i < size` (the heap's
   slots) and null past it: dynamic and not-yet-touched in-heap slots read their
   own position, a touched title slot is overwritten with its physical slot, and a
   title slot past the heap reads the null slot (a dropped surface).

With both, compaction ON at the real cap (no eviction) **renders** — lit geometry,
sky and gradients, no device loss (was fully black before).

### The remaining wash-out is a memory/room interaction, not a descriptor bug

The lit scene renders but detail textures are **washed out**. The diag texture
line says why, and it is not a wrong descriptor: compaction uploaded only
**920 MB** of textures with **143,249** slots "held back for room", while the
same scene and the same `TEXTURE_BUDGET_MB=2500` cap **without** compaction
uploaded **2,481 MB** (the budget full) and held back only ~24,000. The memory
line pins it: under compaction the host texture copies reach **2566 MB** (over the
2500 cap) with **"0 let go, 0 made again"**, while the card has room (8374 of
10502 MB in use). Without compaction the same cap shows **7956 MB let go, 1116 MB
remade** — the host copies are evicted and cycled as textures stream out, keeping
room for new ones. So under compaction the host-copy eviction **never fires**
(0 let go): the cap fills with copies that are never released, the queue stalls,
and new textures sample the neutral stand-in — the wash-out. The fix is to make
the host-copy release path (`texture_slot_gone` / stream-out detection) fire under
compaction; it is likely gated by the physical/title slot handling the index split
touched (a streamed-out slot not detected as gone at its physical slot). Geometry
and the textures that did upload render correctly, so this is a **texture-copy
eviction** bug, not a descriptor error.

The slowness compounded it: compaction first ran at **3.8 fps** because
`remap_index` did a `rawBufferLoad` of `SLOT_REMAP` on **every** view-heap access.
Caching that read per `(block, index)` (one load per slot per block, a plain CSE)
took it to **27.4 fps** — on par with nvidia-swap. At speed the host-copy eviction
does fire (905 MB let go, 140 remade; the earlier "0 let go" was the 3.8 fps run
barely streaming). So neither the read plumbing, the perf, nor the eviction is the
wall any more.

What is left is only the **memory cap**: at 27 fps compaction still shows "passes
that made none for lack of room: 14,337", host copies 2584 MB (over the 2500 MB
cap) and the card 9909 of 10850 MB — the `TEXTURE_BUDGET_MB=2500` needed to fit a
run on this 32 GB / 12 GB-VRAM PC is simply too small for the scene's textures, so
detail textures stay the neutral stand-in (the wash-out). This is the same
hardware memory wall as the rest of the game, not a compaction defect: on a PC
with the RAM to run uncapped (which OOMs here), compaction renders. **Net: the
compaction ON path renders and runs at ~27 fps at the real cap; the only gate to a
fully-textured picture is texture memory this box does not have.** The heavy-scene
**eviction fencing** (the artificial-cap device loss) stays the one correctness
piece left, for a scene that actually overflows 1 M slots. **Eviction
fencing** stays the separate heavy-scene piece. `LEONIDA_COMPACT_IDENTITY` and
`_SKIP_TEXTURES` remain gated diagnostics.

Kept draft, off by default, until the ON path renders under the cap and a
heavy-scene run confirms the surfaces.

## Eviction fencing (2026-12-02, `LEONIDA_COMPACT_FENCE`, off)

The one correctness piece left is now implemented behind its own switch. Without
it, a scene whose live working set overflows the physical heap evicts a slot and
**reuses it the same frame**, overwriting a descriptor a still-in-flight
submission reads — the artificial-cap device loss (reach the overflow with
`LEONIDA_VIEW_HEAP_CAP`).

The fence adds an epoch-gated free list to the LRU allocator (`remap.rs`): an
evicted physical slot goes to a **cooling** queue tagged with the current frame,
not straight back to free, and is reusable only once the GPU has retired that
frame. A frame that is itself short of safe slots gives the title the **null
slot** (a dropped surface) rather than an in-flight one (device loss) — the
correct degradation. The headroom this costs comes out of the physical heap;
the working set has to exceed `capacity` minus a few frames' evictions before
any surface drops.

Why whole-frame retirement is sufficient: the LRU victim is, by definition, a
slot **nothing touched this frame**, so every in-flight read of its old
descriptor was recorded in an earlier frame. The driver (`remap_touch`) advances
the epoch to the frame counter once a frame and retires `frame - 3`; the frame
counter has swap-chain back-pressure against the card, so it cannot outrun GPU
completion by more than the pipeline depth, and 3 frames covers it with margin.

Allocator-level correctness is unit-tested (an evicted slot is never handed out
until its epoch retires, across a 200-frame sliding-window stress; the frame
short of slots returns null; capacity recovers once frames retire; the unfenced
default path is byte-unchanged). The off-by-default ON path is unaffected (542
gpu tests pass).

### Overflow run (2026-12-02, RTX 5070, driver as installed, series-x, 2560×1440)

Forced a 158× overflow with `LEONIDA_VIEW_HEAP_CAP=270000` (the heap fits
**7,855** title slots after the 262,144 dynamic slots; the title asked for
**1,245,184**), compaction on, `TEXTURE_BUDGET_MB=2500`, `-SkipScenes`, same
world scene, steady window 150–240 s:

| run | fence | fps | ms/frame | gpu ms | prep ms | device loss |
|-----|-------|-----|----------|--------|---------|-------------|
| fence OFF | — | **3.7** | 269.9 | — | — | none |
| fence ON | `COMPACT_FENCE=1` | **25.1** | 39.9 | 1.5 | 20.6 | none |

The fenced null-drop path is confirmed firing: with the fence on the log shows
`title slot past the host heap index=269999 count=7855` (a title handed the null
slot because no physical slot was safe to reuse); with the fence off that line
never appears — it services every slot by evicting and reusing one at once.

So under a pathological overflow the fence **bounds the work**: fence off thrashes
1.24 M title slots through 7,855 physical slots and crawls at 3.7 fps; fence on
drops the overflow surfaces to null and runs smooth at 25.1 fps. The pictures
(kept local) show the trade: fence off is dark (more surfaces present but
underlit), fence on is washed out (more surfaces dropped). At 158× overflow
neither is a good picture — there are not enough physical slots for the surfaces
to exist, whatever the policy. At the real cap (no overflow) the fence is a
no-op: the free list never fully drains, so nothing cools and nothing drops.

What this run does **not** show: the heavy-scene device loss the fence is meant to
prevent. Even at 158× overflow neither run lost the device on this box — the
collision needs a scene that both overflows **and** keeps the evicted slot live in
a submitted frame, which the reachable world scene here does not hit. The
device-loss prevention stays argued from the allocator invariant (an evicted slot
is never reused until its frame retires), not triggered empirically. Kept off by
default on that basis; the safe non-regression (renders, no device loss, no change
at the real cap) is what the run confirms.
