# An opt-in low-memory profile (LEONIDA_TEXTURE_BUDGET_MB)

On a PC whose RAM the title's working set does not fit, a `measure-run.ps1` (or
ordinary play) is killed before it settles: the host's low-memory reaper stops
the process, or a Rust allocation fails and aborts it. The `low-memory` profile
caps the host texture copies so the process fits, trading texture residency for
survival.

## Measured (RTX 5070 12 GB, Ryzen 7 7800X3D, 32 GB RAM, driver 621.40, Windows 11)

Unattended `measure-run.ps1`, `base,nvidia-swap`, Series X, first world minute,
2026-12-01. Figures only; shots, logs and the streaming log stay local.

The title's own texture working set is large: the diag memory line reports about
**23.5 GB of title textures** with no host copy yet, and the card (12 GB) runs
**over its budget** (about 11.9 GB in use of a 10.9 GB budget, spilling into
shared memory). On 32 GB that plus the session does not fit:

| Config | Result |
|---|---|
| nvidia-swap, no cap | host low-memory reaper killed the run |
| nvidia-swap + `TEXTURE_BUDGET_MB=4000` | ran the process out of memory — a failed allocation (3.6 MB) aborted it at ~77 s in the world |
| nvidia-swap + `TEXTURE_BUDGET_MB=2500` (this profile) | **completed**: world at 75 s, 18–30 fps, no crash report, no device loss |

So 2500 MB is the surviving point on this PC. The cap bounds the host texture
copies (`resource::room`); past it the texture queue stops filling and the title
re-streams textures it dropped, which warms the card (the re-stream churn shows
as host copies let go and remade in the memory line). It is a survival trade, not
a speed win — on a PC with enough RAM for the uncaught working set the card
collapses under nvidia-swap and the frame is shorter.

## Use

`-Profile nvidia-swap,low-memory` (or add `low-memory` to `leonida.toml`). Opt-in,
no card match: it is RAM-dependent, not card-dependent. Raise the number on a PC
with more RAM (less re-streaming, warmer memory), lower it if 2500 still reaps.
`LEONIDA_ALLOCATOR_TRIM=1` is included so it also helps when used without
nvidia-swap (which already sets it).

## Why the memory ceiling is the real limiter

Page-mapping (P-4) was measured on these same runs and is **not** the frame cost
(see `2026-12-01-p4-remap-redundancy.md`): it is cheap and runs on a background
streaming thread. The frame's prep is title-memory copies (P-3) and the GPU, and
on this PC both are inflated by the texture cap's re-streaming. The clean path to
smooth play here is fitting the working set — P-8 (shrink it) or more RAM/VRAM —
not any per-frame CPU lever. This profile is the best achievable on a 32 GB /
12 GB-VRAM PC for a title that wants more of both.

Investigation and measurement are AI-assisted.
