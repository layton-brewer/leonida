# Copy membership by address set, and where the submit thread's frame goes

RTX 5070, 2560×1440, series-x, nvidia-swap, `TEXTURE_BUDGET_MB=2500`, world scene,
steady 150–240 s. Diagnostics build.

## The change

`Host::card_before` tested each copy for membership by scanning: the copies
"looked at" against the "declared" list, each copy made whole against those
already dirty, and each buffer against those already transitioned. Per
submission that is thousands against thousands, tens of submissions a frame
(O(n·m)). Replaced each with one look in an `AddressSet` (a `HashSet` over
addresses, same hash as `ByCopy`): the same copies, in the same order, so the
same lists are recorded. Behaviour-identical, no switch. (After foxhound
`4b1b8da5`, itself after SandBar's O(N²) grouping in the same functions; our own
code.) `not_among` has a unit test (same result as the scan, in order, on
repeats/overlaps/empty).

**Measured: no frame-rate change on this card** — 26.2 fps median 37 ms both
before and after, submit-thread "copies in the card's memory" ~5.0 ms either way.
On this scene the copy counts per submission are not large enough for the
O(n·m) to show; the cost in that 5 ms is the hash and compare passes, not the
membership scans. Kept as a complexity/cleanup improvement that scales on
submissions with many copies, matching upstream — not a measured win here.

## Where the submit thread's frame actually goes (the real levers)

The submitting thread spends ~34 ms a frame preparing submissions (the card
itself is ~96 % idle behind us: GPU ~1–4 ms). The breakdown this run:

| part | ms/frame |
|------|----------|
| the lists' steps (**refreshes 6.5**, copies/fills 1.2) | **10.8** |
| planning steps done on the card (ahead of the lock) | 5.8 |
| copies in the card's memory (hash + compare passes) | 5.0 |
| asking the write watch | 3.6 |
| putting the title's bytes under flights' writes | 3.5 |
| waiting for flights | 2.4 |
| the heaps' records / sweep | 1.6 + 0.9 |
| sending the lists, flight note/reset | 0.9 + 1.0 |

The single biggest piece is the **lists' step refreshes (6.5 ms)**: 31 flushes of
**7,833** refreshes, of which **6,776 are known to copy nothing**. Most of the
refresh work a frame is over slots that end up copying nothing — the clearest
submit-thread lever on this card. The heap-views pass (5.2 ms looking at slots,
beside the recording) and list translation (208 lists, 31,512 calls, 134 ms
across all recording threads) are the other large costs.

**Takeaway for "surpass foxhound" on this card:** the RTX 5070 is submit/CPU
bound, not memory bound (GPU ~1–4 ms, 26 fps gated by the ~34 ms submit thread).
Foxhound's texture/memory smoothness defaults (`KEEP_SHOWN=2`,
`TEXTURE_STAGE_MS=24`, measured there on a 12 GB RTX card) **regress** this card:
26.2 → 22.4/22.9 fps over two runs, GPU time 3.6 → 12–13 ms (they keep more real
textures instead of the cheap neutral stand-in — fewer washed surfaces, more
shading). The win here is cutting the submit thread's no-op refreshes and
card-step planning, not the memory budget.
