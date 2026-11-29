# One command to play: the squeeze build, 1080p output, everything on (send thread, constants in
# place, the submit-thread changes). Extra switches still work: .\Play.ps1 -More @{VICTORY_X='1'}
# -SeriesS: the Series S profile (lighter console detail settings; the 1080p output patch is Series X only).
# -Exe: your own dump's game_scarlett_master.exe (or set VICTORY_GAME_EXE once).
param([hashtable]$More = @{}, [string]$Res = '1080', [switch]$SeriesS,
    [string]$Exe = $env:VICTORY_GAME_EXE)
if (-not $Exe) { throw 'Pass -Exe <path to your dump>\game_scarlett_master.exe, or set VICTORY_GAME_EXE.' }
$extra = @{}
if ($SeriesS) { $extra.SeriesS = $true }
& "$PSScriptRoot\scripts\play-foxhound.ps1" `
    -Exe $Exe `
    -Victory "$PSScriptRoot\target-squeeze\release\victory.exe" `
    -Res $Res -More $More @extra
