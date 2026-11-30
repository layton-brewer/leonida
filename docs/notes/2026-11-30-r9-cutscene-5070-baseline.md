# R-9 / P-9: opening-cutscene baseline on an RTX 5070

RTX 5070 12 GB, Ryzen 7 7800X3D, driver 621.40, Windows 11. Diagnostics build,
`scripts/measure-run.ps1`, series-x, opening cutscene (no `-SkipScenes`), default
window. Figures are the median of the steady window, over several unattended runs
on current `main`; shots and logs kept local (figures only here).

## Where the frame goes

| category | ms/frame |
|---|---|
| whole frame | ~210 (base switches off) to ~217 (base on) |
| card (GPU) time | ~149 |
| preparing (CPU) | ~52 |
| copying back | ~100 |
| draws | ~4,800 |

The category times overlap inside the ~210 ms wall-clock frame (copying back runs
alongside card work), so they do not sum. The two big costs are the card's own
time (~149 ms) and the copy-back / page work (~100 ms) — consistent with P-4's
finding that the title's page-mapping copies cost ~32 ms of every cutscene frame.
The diagnostics build runs near 4.7 fps here; this is the diag build, not a release
figure, and is useful for the breakdown and for comparisons on the same build, not
as an absolute frame rate.

Stability: across the opening-cutscene runs on this card (base on and off, and the
R-10 switch runs), no device loss and no crash report.

## Glitch seen: edge pixel corruption (new row R-12)

In the opening cutscene on this card, a band of blocky pixel corruption appears
along the bottom edge of the frame, with smaller colored pixel blocks along the
left edge — distinct magenta and blue pixel blocks at the frame edges, unlike the
rest of the frame which renders correctly. It shows in the raw full-resolution
frame shot, so it is not a JPEG/downscale artifact of the small view copy.

Capture-path or player-visible — read from the code (`crates/leonida-gpu/src/capture.rs`
and the present path in `host.rs`): the capture path is faithful, so the corruption
is in the real frame, not a capture artifact.
- The readback copies the whole presented texture with `GetCopyableFootprints` +
  `CopyTextureRegion` (proper 256-aligned row pitch, full subresource), and the
  half-size save clamps every row and column to the texture's bounds — no edge
  over-read in the capture itself.
- The readback is taken *before* the frame-rate box, F3 panel and F1 menu overlays
  are drawn (the present path reads back, then draws overlays onto the backbuffer).
  So the shot is the title's own frame / composed backbuffer, and the edge garbage
  is in that, not in a capture stride bug.
- Therefore it is almost certainly player-visible. One caveat: because the shot is
  the pre-overlay frame, an overlay that happens to sit over the corrupted band on
  the live screen could hide part of it from a player; the overlays here are small
  corner boxes, so a full bottom-edge band is unlikely to be masked. A live look or
  a capture of the final present would remove the caveat.

Which scene: dumping whole presented frames across the opening on the RTX 5070
shows the corruption is specific to the cutscene's window/yard shot (the character
looking through the frosted window). The cell-block cutscene instants, the first
gameplay room, and the loading/intro art are all clean. So it is not a general
edge bug; it is tied to that scene's content (a heavily refracted/blurred window).

Pinpointing the pass is blocked for now:
- RenderDoc's rich analysis is unavailable: its Python bindings are not in the
  distributed build and must be built from source (`rdc doctor` confirms).
- The built-in `LEONIDA_DUMP_TARGETS` dumps each render target of a frame, but only
  for absolute frame numbers in `LEONIDA_CAPTURE_FRAMES`. The opening's frame
  numbering shifts by hundreds of frames run to run (the first world frame landed
  at 1637 in one run and past 1800 in another), so an absolute number cannot
  reliably land on the intermittent window shot. Three dump runs caught loading,
  cell-block and gameplay frames (all clean) but not the corrupted window shot.

Correction: no diagnostics change is needed — `LEONIDA_DUMP_TARGETS` already fires
on the world-relative frames. `note_target` keys on `listed`, and `listed` is true
for `world+{2,6,30,80}` and every `LEONIDA_CAPTURE_WORLD_ALSO` offset. So a run
with `LEONIDA_CAPTURE_WORLD=1`, `LEONIDA_CAPTURE_WORLD_EVERY=1000000` (to drop the
every-8th-frame flood) and `LEONIDA_CAPTURE_WORLD_ALSO=600` dumps the targets of
`world+600` — the window shot.

The remaining difficulty is intermittency at the run level: the window shot with
the corruption has to actually be reached and be the corrupted instant. One such
run here never reached the world (the key presses did not get past the menus that
time; only pre-world frames were captured), no device loss. So the method to name
the pass is in hand; it needs a run that reaches `world+600` on a corrupted
instant, then the first dumped target that shows the edge garbage names the pass.
No device loss or crash in any of the dump runs.

It is intermittent in the shots: the capture frame is taken a fixed number of
frames after the world's first frame, and at ~2-5 fps each run lands on a slightly
different cutscene instant, so some shots show it and some do not. It appears with
the base switches on and off and is **not** caused by `LEONIDA_WAVE64_GROUP_WIDE`
(an earlier R-10 reading that looked switch-caused was confounded by this
intermittency; see that note). Cause unknown — recorded as R-12 for its own
investigation (first step: a RenderDoc capture to decide capture-path vs
player-visible).

## Not covered here

No white veil was seen in these runs (contrast the R-10 premise). R-2 (first room
not drawn after the cutscene) and R-3 (washed-out frames) were not reproduced in
this set. P-9's 30 fps target is a release-build question; the breakdown above is
the diag-build cutscene frame.
