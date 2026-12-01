# UP-1: no unordered view in a format the host cannot store to

Ported from VIctory `ea488a9f` ("GPU: no typed unordered view in a format the
host cannot store to", #2462), narrowed to this fork's `fits`.

Some hosts (NVIDIA) remove the device when an unordered access view (UAV) is
made in a format they cannot store to, such as `B5G5R5A1_UNORM`. The console
allows a UAV in any format; our `descriptor::host::fits` already refuses views
the host denies (no UAV permission, typed depth, another family), but it did not
check whether the host can actually store to a typed UAV of the format, so a UAV
in the texture's own unstorable format was made and removed the device.

`typed_store(format)` now asks D3D12 once per format
(`CheckFeatureSupport(FORMAT_SUPPORT)`, `TYPED_UNORDERED_ACCESS_VIEW`) and
remembers the answer. `fits` requires it for an unordered view in the texture's
own format: when the host cannot store to it the view is refused, the slot stays
null and its writes drop — the safe outcome instead of a device loss.

## Scope

Narrowed to the own-format case (view format 0), which is the device loss the
upstream commit names. The upstream commit also guards an unordered view made in
a requested or cast format; this fork's `fits` reaches those through a different
path (the title-format stand-in, family and cast checks), so that broader guard
is left for a separate look rather than adapted blind.

## Verified

- `descriptor::host::tests::typed_store_is_answered_and_remembered`: the query
  answers (R32_UINT stores) and remembers (a second ask matches the first).
- `cargo test -p leonida-gpu --lib descriptor::host::tests`: 52 pass, no
  regression (the change only refuses an unordered own-format view the host
  cannot store to, which would otherwise remove the device).
- `cargo clippy -p leonida-gpu --all-targets -D warnings` and `cargo xtask
  policy`: clean.

## Not measured

Whether the title makes such a UAV on this fork is not observed here; the guard
is correct by construction (refusing a view the host reports it cannot store to,
rather than making it and losing the device) and strictly safer than before. No
frame-rate claim.
