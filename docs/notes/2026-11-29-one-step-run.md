# U-1: one friendly step from download to playing

`run-gta6.ps1` already built the binary and started the game; it also already offered to find the game folder
and to warm the shader cache. This change keeps that flow and makes it legible and forgiving for someone who
cannot code, so a single copy-pasted line takes them from the downloaded code to playing.

## What changed

- The three stages are announced as they run: `Step 1 of 3: building...`, `Step 2 of 3: the shader cache.`,
  `Step 3 of 3: starting the game.`. The warm-up prompt now says to press Enter for yes.
- Every failure is caught at the top level and printed as a plain message that says what to do (close a running
  game window and retry the build; point `-GameDir` at the folder with `MicrosoftGame.config`; delete a
  hand-edited `leonida.toml`; close the program holding `leonida.toml`), followed by a pointer to the Discord
  and Telegram links in the README. The script exits non-zero instead of showing a raw PowerShell error with a
  stack trace. The existing environment save/restore and `Pop-Location` still run in `finally`.
- No new environment variables and no behaviour the user has to set by hand. The frame-rate settings are still
  resolved by the program from `gpu-profiles.json` and `leonida.toml`; this script does not touch that.
- The warm-up command is unchanged: `target\release\leonida.exe translate --warm all`, the same command
  `scripts\measure-gta6.ps1` uses. A failed warm-up still only warns and starts the game anyway.

`README.md` gains a short "One step: `run-gta6.ps1`" subsection under Getting started that lists, in plain words,
the four things the one script does, with the single command to copy and the `-WarmUp` / `-GameDir` options.

## Not measured

This is orchestration and wording only; it changes no rendering or timing, so there are no frame figures. The
full run (build, warm-up, game launch) needs the game and a human at the window, so it was not exercised here.
Verified only that the script parses (`[ScriptBlock]::Create` over its text) and that
`cargo check --workspace --all-targets --locked` and `cargo xtask policy` still pass. Someone with the game
should confirm the end-to-end flow and that each error message appears as intended.
