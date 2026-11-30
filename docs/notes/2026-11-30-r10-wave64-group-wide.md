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

## Measurement

None yet: this is the code-only re-home. The before/after cutscene comparison on
the measurer's card — counts of 64-lane holdouts via `LEONIDA_WAVE_WHY=1`, frame
figures, and whether the white veil changes — is R-10 step 2, a watched game run,
done next. Figures and counts only; no game data.
