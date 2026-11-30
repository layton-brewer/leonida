# One step from download to playing. This script does everything for you, in order:
#   1. builds Leonida Legacy,
#   2. warms up the shader cache so the game doesn't stutter the first time you play (P-7),
#   3. starts the game with the frame-rate settings measured to help your graphics card,
#      resolved natively from profiles and leonida.toml.
#
# You don't need to know Rust, git or the command line. Copy one line into PowerShell and run it:
#
#   powershell -ExecutionPolicy Bypass -File .\run-gta6.ps1
#
# The first time, it offers to look for your copy of the game (the folder with
# MicrosoftGame.config in it) or asks for that folder (scripts\game-dir.ps1), and offers to
# remember it in leonida.toml, which git ignores. Nothing you have to set by hand.
#
#   powershell -ExecutionPolicy Bypass -File .\run-gta6.ps1 -GameDir 'D:\Games\GTA VI'   # this run only
#   powershell -ExecutionPolicy Bypass -File .\run-gta6.ps1 -WarmUp yes   # warm up the shader cache without asking
#
# To change the remembered folder: target\release\leonida.exe config --game-dir <folder>
#
# If anything goes wrong it stops with a plain message telling you exactly what to do.

param(
    [string]$GameDir = '',
    # yes: warm up the shader cache before starting, no: skip it, ask: ask (default).
    [ValidateSet('ask', 'yes', 'no')]
    [string]$WarmUp = 'ask'
)

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'scripts\leonida-settings.ps1')
$environmentBefore = Save-LeonidaEnvironment

function Test-GameDir([string]$dir) {
    $dir -ne '' -and (Test-Path -LiteralPath (Join-Path $dir 'MicrosoftGame.config') -PathType Leaf)
}

# leonida.toml is read from the current folder.
Push-Location $PSScriptRoot
try {
    # Step 1 of 3: build.
    Write-Host 'Step 1 of 3: building Leonida Legacy (a few minutes the first time)...'
    cargo build --release -p leonida
    if ($LASTEXITCODE -ne 0) {
        throw "The build failed. Close any Leonida or game window that is still open and run this script again. If it keeps failing, copy the red lines above and ask on our Discord (see the README)."
    }
    $exe = Join-Path $PSScriptRoot 'target\release\leonida.exe'

    if ($GameDir -ne '') {
        if (-not (Test-GameDir $GameDir)) {
            throw "There is no MicrosoftGame.config in the folder you gave with -GameDir ($GameDir). Point -GameDir at the folder of your copy of the game (the one that holds the file named MicrosoftGame.config)."
        }
        $dir = $GameDir
    } else {
        # What leonida.toml or LEONIDA_GAME_DIR already says.
        $out = & $exe config
        if ($LASTEXITCODE -ne 0) {
            throw "Could not read your settings. If you edited leonida.toml by hand, delete it (your saves stay safe) and run this script again; it will ask for your game folder afresh."
        }
        $dir = ''
        $line = $out | Where-Object { $_ -match '^game_dir\s*:' } | Select-Object -First 1
        if ($line -match '^game_dir\s*:\s*(.+?)\s*$') { $dir = $Matches[1] -replace '\s+\(does not exist\)$', '' }

        if (-not (Test-GameDir $dir)) {
            if ($dir -ne '' -and $dir -ne '(not set)') { Write-Host "The saved game folder has no MicrosoftGame.config: $dir" }
            . (Join-Path $PSScriptRoot 'scripts\game-dir.ps1')
            $dir = Read-GameDir

            $answer = Read-Host 'Remember this folder for next time? [Y/n]'
            if ($answer.Trim() -match '^(y|yes)?$') {
                & $exe config --game-dir $dir | Out-Null
                if ($LASTEXITCODE -ne 0) {
                    throw "Could not save the game folder to leonida.toml. Check that the file is not open in another program or marked read-only, then run this script again."
                }
                Write-Host 'Saved to leonida.toml.'
            }
        }
    }
    $env:LEONIDA_GAME_DIR = $dir

    # Show the settings the program will resolve again when it starts.
    Show-LeonidaGraphics (Get-LeonidaGraphics $exe)

    # Step 2 of 3: warm up the shader cache.
    # Shaders not in the cache are translated the first time the game uses them, mid-play.
    Write-Host ''
    Write-Host 'Step 2 of 3: the shader cache.'
    if ($WarmUp -eq 'ask') {
        Write-Host 'Warm up the shader cache first? It translates every shader before the game starts:'
        Write-Host 'about 1 to 2 minutes the first time (and after an update), about 30 s when the cache is full.'
        Write-Host 'WARNING: without it, the game translates shaders while you play, so it stutters and runs'
        Write-Host 'slower until the cache fills up. If you are not sure, just press Enter for yes.'
        $answer = Read-Host 'Warm up now? [Y/n]'
        $WarmUp = if ($answer.Trim() -match '^(y|yes)?$') { 'yes' } else { 'no' }
    }
    if ($WarmUp -eq 'yes') {
        Write-Host 'Warming up the shader cache; this runs once and is faster next time...'
        & $exe translate --warm all
        if ($LASTEXITCODE -ne 0) { Write-Warning "The warm-up did not finish (it is safe to keep going; the game will translate the rest while you play). Starting the game now." }
    } else {
        Write-Warning 'Starting without a warm-up: expect stutter until the shader cache fills up.'
    }

    # Only warnings and errors in the console; set LEONIDA_LOG=info to see the GPU layer's status lines.
    if (-not $env:LEONIDA_LOG) { $env:LEONIDA_LOG = 'warn' }

    # Step 3 of 3: play.
    Write-Host ''
    Write-Host 'Step 3 of 3: starting the game. Close its window when you are done.'
    & $exe run --execute
} catch {
    Write-Host ''
    Write-Host 'The game did not start. Here is what happened and what to do:' -ForegroundColor Yellow
    Write-Host ''
    Write-Host "  $($_.Exception.Message)"
    Write-Host ''
    Write-Host 'If you are stuck, ask for help on our Discord or Telegram (links in the README).'
    exit 1
} finally {
    Restore-LeonidaEnvironment $environmentBefore
    Pop-Location
}
