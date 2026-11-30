# R-7: view addresses by heap slot (`LEONIDA_VIEW_ADDRS`)

The trace-shadow / shadow-ray compute family picks a buffer descriptor from the
view heap by an index it computes and reads it only as an address (to walk a
ray-tracing structure in title memory). The lowering had a title address only
for a view reached through a descriptor table (`USER_VIEW_ADDRESS`), not for one
picked from the heap, so these programs failed to translate with "a descriptor
read only as data".

Behind `LEONIDA_VIEW_ADDRS=1` (off by default):

- the host packs each view-heap slot's view title address (two dwords) into the
  existing `SLOT_STRIDES` upload buffer, right after the strides
  (`SLOT_VIEW_ADDRESSES`); no separate buffer. The buffer grows from 1x to 3x
  `SLOT_STRIDES_COUNT` dwords only when the switch is on;
- the shader reads it by heap slot (`Lower::slot_view_address`) at the point it
  would otherwise fail, the same way it already reads a table view's address;
- the shader-cache key includes the switch.

## Coverage (full `translate` pass, current tree; counts only)

| compute programs | emitted / total | the shadow-ray class |
|---|---|---|
| switch off | 2729 / 2734 | 5 fail "a descriptor read only as data" |
| switch on  | 2733 / 2734 | that class gone; 4 of the 5 now translate |

The one compute program still failing with the switch on fails for an unrelated
reason — "a lane mask holding lanes elsewhere read as data", a wave/lane-mask
lowering limit, not a descriptor-address one — so it is out of this item's
scope. Geometry (195, never translated) and SM5-or-older (29) are unchanged and
out of scope. Switch off reproduces the baseline exactly: the change is inert
when off.

## Picture validation (RTX 5070, 2026-11-30)

Watched runs on an RTX 5070 (Ryzen 7 7800X3D, driver 621.40), diagnostics build,
the switch off (default) versus on, same scene, reached past the opening cutscene
with `-SkipScenes`. Both runs stable: no device loss, no crash report. Frame times
comparable (off 200.3 vs on 210.5 ms/frame, within the run-to-run variation; not a
frame-measurement item).

From the captured frames, off versus on are indistinguishable: the same scene, the
same lighting, no change in shadows or surfaces and no new defect from turning the
switch on. So on this card the switch is stable and makes no visible difference to
the picture here.

Why no visible shadow-ray lighting: R-1 records that the ray-traced bounce light
and shadows are not wired to anything yet — the trace programs translate but
nothing is lit by them. This change only lets four more of them translate; it does
not wire their output. So there is nothing for the eye to validate in this scene
yet, which is the expected result, not a failure.

What this does and does not show: it shows the switch is safe (stable, no visible
regression) and that the four programs now translate (the coverage table above).
It does not show their output is numerically correct — that needs the R-1 lighting
path wired, or a RenderDoc check of those four programs' output in a scene that
uses ray-traced shadows. The captured scene (the opening cutscene's view through a
window) does not obviously exercise them. The switch stays off by default until a
scene shows its lighting is correct.

This is a translation-coverage change plus a stability/no-regression check, not a
frame measurement. Measured with `translate` (counts only), never
`translate --list`; shots looked at locally and kept there.
