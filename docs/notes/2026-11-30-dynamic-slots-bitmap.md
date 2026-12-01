# UP-5: a two-level bitmap allocator for view-heap dynamic slots (opt-in)

A view heap carries dynamic slots past the title's own, for the tables a draw
needs made afresh (constant buffers copied per draw): up to tens of thousands a
frame. The allocator that hands them out was a linear next-fit scan over one
flag per slot. When free slots are plentiful but scattered, a table that does
not fit walks the whole ring before it is refused, under the lock every other
recording thread needs: about 0.33 ms each with 131,072 slots, and in one frame
that refused 3,143 tables, about 1.0 s of the recording threads went to the
scan.

This ports `DynamicSlots` from VIctory-NVIDIA / foxhound: a two-level 64-bit
bitmap (level 0, one bit per slot; level 1, one bit per full 64-slot word, so a
scan skips 4,096 taken slots at a time). It keeps the plain scan too, and the
plain scan is the default. `LEONIDA_SLOTS_BITMAP=1` selects the bitmap.

## Off by default

Off by default, for the same reason upstream keeps it off: with the bitmap on,
the different allocation order exposed a release-timing problem in which a draw
could pick up a slot a previous draw still used (blocky, see-through patches on
a moving character). That is a slot reused before its draw finished, not an
allocator error — the two allocators are proved to hand out and give back the
exact same slots below. Whether this fork's dynamic-slot release timing avoids
it is for a measured game run to say; until then the switch stays off and the
plain scan, unchanged, is the default.

## Behaviour-preserving default

With the switch off the allocator is the plain next-fit scan, bit-for-bit the
same slots as before (the host dynamic-slot tests pass unchanged). The field
that held the cursor, the free count and the refusal watermark as a mutex plus
two atomics is now one `Mutex<DynamicSlots>`; every allocation and release was
already under that one lock, so folding them in changes no locking.

## Verified

- `descriptor::slots::tests::oracle_parity_randomized_all_capacities_and_edge_cases`:
  the bitmap and a line-for-line `Vec<bool>` reference oracle hand out and give
  back identical slots across randomized allocations, releases, batch releases
  and every capacity and word-boundary edge case.
- `find_zero_run_in_word_matches_naive_exhaustive_patterns`,
  `wrap_across_cursor_and_no_physical_wrap_parity`, and the host heap's own
  dynamic-slot tests pass.
- `cargo clippy -p leonida-gpu --all-targets -D warnings`: clean.
- `cargo xtask policy`: ok (the switch has a reader).

## Measured so far (limited)

RTX 5070, Ryzen 7 7800X3D, driver 621.40, diagnostics build, first gameplay
room with the `nvidia-swap` profile and `LEONIDA_SLOTS_BITMAP=1`: the run
reached the world, held its frame rate, lost no device and wrote no crash
report. In both captured frames the character rendered cleanly, with none of the
on-character see-through or blocky patches the switch is held off for; the only
blocky patches were at the bottom and left edges, which is the pre-existing
intermittent edge glitch (R-12), switch-independent. So in these scenes the
artifact did not reproduce on this fork.

Not resolved: the point of the bitmap is the heavy frames where the plain scan
walks the ring (tens of thousands of tables a frame, open world), and those are
not reached by the unattended opening run. The preparing-thread time read a
little lower with the bitmap (20.8 ms against about 26 ms), but the captured
scene was lighter (3,977 draws against about 5,350), so that is suggestive, not
a clean same-scene result. The heavy-frame benefit and the artifact's absence in
heavy, fast-moving scenes are still unvalidated. The switch stays off by default;
no opt-in profile or default is proposed until a heavy-scene run confirms both.
