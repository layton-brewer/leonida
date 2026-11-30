# C-7 part 1: the title's program names and hashes out of comments, docs and test comments

The first hard rule in `CLAUDE.md` forbids the title's shader program names and hashes/digests
anywhere in the tree. Part 1 takes out every such occurrence that sits only in a comment, a doc or
a test comment, where it can simply go and the sentence around it be reworded to read sensibly
without it. This is text only: no code path, table or constant changed, so no run differs and
nothing was measured. The occurrences come from the inventory in
[2026-11-28-title-names-in-comments.md](2026-11-28-title-names-in-comments.md).

Part 2 (the code that compares against the title's program hashes or names, so that moving it
changes what a run draws or prints) is deferred and run-gated: it needs a watched before/after run.
That is `BAKE_PIXEL_SHADERS`/`BAKE_GEOMETRY_SHADERS` and the `CULL` table and
`native_frontend_viewport` in `leonida-gpu/src/draw.rs`, `WATER_LIGHT` and `scene_input` in
`leonida-gpu/src/pipeline/make.rs`, `INTERFACE_COMPOSITE` in `leonida-gpu/src/streamline.rs`, and
the `scene_kernel` digests in `leonida-shader/src/emit/mod.rs`. Each should read its hashes or names
at run time from a `LEONIDA_*` switch, as UP-5's `LEONIDA_AMBIENT_PROGRAMS` does (made-up values in
its tests), measured with a watched run before and after. None of that is touched here.

## Removed (file, count, category)

Counts are occurrences of a name-shaped word (`CS_`/`PS_`/`VS_`/`GS_`/`MS_` followed by mixed
case) or a 16+-digit program hash/digest. The surrounding prose was reworded to name the program
by what it does instead.

Code comments:

- `crates/leonida-gpu/src/draw.rs`: `ambient`, the comment on stencil-plane views: 1 variant name,
  1 hash and 1 capture resource id (replaced with "a texture").
- `crates/leonida-gpu/src/host/card_steps.rs`: the doc comment on `stage`: 4 hashes.
- `crates/leonida-gpu/src/indirect.rs`: the doc comment on `widest`: 2 hashes.
- `crates/leonida-gpu/src/picked.rs`: the module comment: 1 hash.
- `crates/leonida-shader/src/emit/lower.rs`: the doc comment on `raw_twin`: 1 hash.
- `crates/leonida-shader/src/emit/mod.rs`: the doc comment on `emit`: 1 hash (the `scene_kernel`
  code below it was not touched).

Test comments:

- `crates/leonida-shader/src/emit/lower_tests.rs`, in
  `packed_elements_behind_another_take_the_first_free_dword`: 1 name-shaped word and 3 hashes.

Docs:

- `docs/fork-notes.md`: 18 name-shaped words.
- `docs/notes/2026-11-27-wave32-far-early-outs.md`: 5 name-shaped words and 6 hashes (and the two
  container-name prefixes attached to them, dropped as part of the same identifiers).
- `docs/notes/2026-11-27-wave64-lds-single-wave.md`: 8 hashes (a "Shaders" table column, now a
  count).
- `docs/notes/2026-11-27-frame-generation.md`: 2 hashes.
- `TODO.md`, the R-7 row: 2 name-shaped words (the row's meaning kept).

## Synthetic replacement, not a removal

`crates/leonida-gpu/src/copystat.rs`, the test `commands_are_named_by_their_pipeline` parses two
listing lines that held 3 hash-shaped values whose origin a shape check cannot tell (a guess:
copied from a frame listing). `command_key` only slices out the `[...]` part and does not validate
the hex, so the 3 values were replaced with clearly-synthetic hex (`0123456789abcdef`,
`abcdef0123456789`, `fedcba9876543210`), keeping input and expected in agreement. The test still
passes; behaviour is unchanged.

## Left, uncertain

- `crates/leonida-game/src/sgd5.rs`: left untouched (another worker's file; the inventory notes its
  names look made up/ours).
- Semantic names in the reworded prose (`TEXCOORD*`, `COLOR3`, `TANGENT0`, `SV_IsFrontFace`) and the
  DXIL container part name `PSV0` are standard HLSL/DXIL identifiers, not the title's program names,
  and stayed.
- Git commit SHAs in URLs and upstream references in other notes
  (`docs/notes/2026-11-27-descriptor-record-sync.md`, `docs/notes/2026-11-28-proton-code-tables.md`)
  are credits, not title program hashes, and were out of scope here.
- `apps/leonida/src/upscaler_path.rs` and `leonida-gpu/src/shadow.rs` (a retail-executable SHA start
  and a title address) are not shader names or hashes and are a separate look, left as-is.
