# ham-launcher

A small Windows launcher for the ham-up2 build: pick a profile, check the F1 menu file, launch through
`scripts/play-foxhound.ps1`, read the foxhound logs, see the builds and warm or set aside the pipeline cache.

WinForms host with a WebView2 page (`web/`, embedded in the exe). Needs the .NET 8 Desktop Runtime and the
Edge WebView2 Runtime.

```powershell
dotnet publish ham-launcher -c Release -o ham-launcher\publish
ham-launcher\publish\ham-launcher.exe
```

Profiles and settings live in `%LOCALAPPDATA%\VIctory\ham-launcher` (`profiles.json`, `settings.json`). Each launch
writes `last-launch.ps1` there and runs it with
`powershell.exe -NoProfile -ExecutionPolicy Bypass -File last-launch.ps1`, so the `-More` hashtable reaches
play-foxhound.ps1 as a hashtable. Backups of `victory-settings.txt` made by the Fix button go to `backups\`.

`web/index.html` opens in a plain browser too, with made-up data, for working on the page.
Set `HAM_LAUNCHER_DEVTOOLS=1` for the context menu and devtools in the app.
