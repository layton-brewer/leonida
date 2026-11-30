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

## Not validated here

The addresses let the programs translate; whether the picture they then draw is
correct needs an in-game check on the console path, so the switch stays off by
default until then. This is a translation-coverage change, not a frame
measurement. Measured with `translate` (counts only), never `translate --list`.
