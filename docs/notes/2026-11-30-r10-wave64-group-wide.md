# R-10: re-home `LEONIDA_WAVE64_GROUP_WIDE`

On a 32-lane host (NVIDIA), a console wave64 compute program whose thread group
is several console waves and which reads and writes LDS inside a per-lane branch
can only be lowered by taking that branch wave-wide, each console wave's two host
waves meeting on their own (the pair-meetings path in `emit::widen` / `lower`).
Kept as a 64-lane wave the card refuses it and drops the dispatch — a suspected
cause of the white veil over the opening cutscene.

The explicit opt-in for this path (`LEONIDA_WAVE64_GROUP_WIDE`) was lost when the
shader crate was restructured (UP-5, post-#128): the group-wide path is now
auto-selected only for specific known programs (by container digest and thread
count), with no way to force it on for a measured comparison.

This change re-homes the switch, off by default:

- `emit::shader::group_wide_on()` reads `LEONIDA_WAVE64_GROUP_WIDE=1`;
- `emit::widen` is entered, and its `groups` argument set, when the switch is on,
  in addition to the existing auto-selection (`wide_on`) — a pure opt-in, OR-ed
  in, touching nothing else;
- the switch is in the shader-cache key (collected by `build.rs`).

With the switch off there is no behaviour change: the auto-selection is
unchanged, so the same programs translate the same way. `LEONIDA_WAVE_WHY`
(unchanged, already present) still counts what keeps 64-lane waves.

## Measurement (step 2, RTX 5070, opening cutscene)

Watched game runs on an RTX 5070 (base profile, native resolution, series-x,
diagnostics build, `LEONIDA_WAVE_WHY=1` on every run). Four runs: two with the
switch off (baseline), two with `LEONIDA_WAVE64_GROUP_WIDE=1`. All four stable —
no device loss, no crash report.

Counts of 64-lane holdouts over the programs this cutscene exercised (the
`LEONIDA_WAVE_WHY` holdout line, one per program that keeps a 64-lane wave):

| | holdouts | retries | ended still 64-lane |
|---|---|---|---|
| off | 33 | 30 | 18 |
| on  | 33 | 32 | 18 |

The switch attempts two more lowerings via the group-wide path but leaves the
same number of programs stuck at 64 lanes: it does not reduce the holdouts for
this scene. (The earlier all-program coverage figure — do-not-translate 225 → 205
with the switch on — is over the whole shader set, not this cutscene's subset.)

Frame figures (median ms/frame, steady window, RTX 5070, this cutscene):

| run | off | on |
|---|---|---|
| a | 519 (first-run translation outlier) | 201 |
| b | 210 | 201 |

No frame gain from the switch (off 210 vs on ~201 is within the run-to-run noise;
the 519 figure is a cold first run and is discounted).

Picture, from the captured frames (looked at locally; shots are game data and stay
on the measurer's machine):

- No white veil in any run, with the switch off or on. The veil this item set out
  to fix is not reproduced in this cutscene on this card; off renders the scene
  correctly.
- A strip of blocky pixel corruption appears along the bottom edge of the frame in
  several captures. It first looked switch-caused (present in both on runs, absent
  in both off runs here), but a later baseline on the same card — the P-1 runs,
  without the wave diagnostic, base on and base off — shows the same corruption
  with the switch off. So it is **not** attributable to this switch: it is a
  pre-existing, intermittent cutscene glitch. The capture frame is taken a fixed
  number of frames after the world's first frame, and at ~2-5 fps each run lands on
  a slightly different cutscene instant, so whether a given shot shows the corruption
  varies run to run. Logged as a separate glitch under R-9; whether the group-wide
  path makes it any worse is unproven with this sample.

**Verdict:** on this card and scene, `LEONIDA_WAVE64_GROUP_WIDE=1` gives no frame
gain, does not reduce the 64-lane holdouts, and fixes no veil (none present) — no
benefit. The switch stays off by default. This PR keeps only the re-home (the
switch and its diagnostic), not any default change.

### Notes

The bottom-edge cutscene corruption is a pre-existing glitch on this card,
independent of this switch (see above); it belongs to R-9, not here. One scene on
one card: the veil may still appear elsewhere (a separate note records a wave64-on
regression on another NVIDIA card), so absence here does not rule it out generally —
but the switch does not help this scene.
