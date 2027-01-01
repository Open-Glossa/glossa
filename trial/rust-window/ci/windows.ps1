# Trial only: today's app is installed, then updates itself, through its own updater and installer, to a setup that
# holds the Rust window. Signed with a key made here; the real key is never used. Run from the repository root.
$ErrorActionPreference = 'Stop'
$root = (Get-Location).Path
$out = "$root\trial-out"; New-Item -ItemType Directory -Force $out, build\bin | Out-Null
function Check($what) { if ($LASTEXITCODE) { throw "$what failed ($LASTEXITCODE)" } }

go build -o build/bin/glossa-sign.exe ./cmd/glossa-sign; Check 'glossa-sign'
Remove-Item "$env:RUNNER_TEMP\key.txt" -ErrorAction SilentlyContinue
$pub = (.\build\bin\glossa-sign.exe keygen -out "$env:RUNNER_TEMP\key.txt")[-1]
Set-Content internal/update/pubkey.txt $pub
$env:GLOSSA_UPDATE_KEY = (Get-Content -Raw "$env:RUNNER_TEMP\key.txt").Trim()

Write-Host '== Today''s app, as its setup =='
git apply --recount trial/rust-window/seed.patch; Check 'seed patch'
./scripts/package-nsis.ps1 -Version 0.0.1
$old = "$root\build\bin\OpenGlossa-0.0.1-windows-x64-setup.exe"
go build -ldflags "-X github.com/Perlsowisdom/glossa/internal/command/core.Version=0.0.1" -o build/bin/glossa-cli.exe ./cmd/glossa; Check 'cli'

Write-Host '== The Rust window =='
cargo build --release --manifest-path trial/rust-window/Cargo.toml; Check 'cargo'
$rel = "$root\trial\rust-window\target\release"
go build -o "$rel\glossa-bridge.exe" ./cmd/glossa-bridge; Check 'bridge'

Write-Host '== Saved keys =='
$env:GLOSSA_KEYRING_SERVICE = 'glossa-trial'
go run ./cmd/glossa-keyseed; Check 'keyseed'
& "$rel\keyread.exe" | Tee-Object "$out\keys.txt"
go run ./cmd/glossa-keyseed delete
Remove-Item Env:\GLOSSA_KEYRING_SERVICE

node frontend/e2e/seed.mjs "$env:RUNNER_TEMP\lib"; Check 'seed library'
$env:GLOSSA_LIBRARY = "$env:RUNNER_TEMP\lib\library.db"

Write-Host '== Install today''s app and use it =='
$s = Start-Process $old -ArgumentList '/S' -PassThru
if (-not $s.WaitForExit(240000)) { $s.Kill(); throw 'today''s setup did not finish' }
$dir = "$env:LOCALAPPDATA\Programs\Glossa"
$env:GLOSSA_TRIAL_SEED = 'localStorage.setItem("glossa.theme", JSON.stringify("dark")); localStorage.setItem("glossa.ink.pen", JSON.stringify({colour:"#c0392b",width:3,tool:"pen"})); localStorage.setItem("glossa.trial.marker", "saved by the Wails app");'
$p = Start-Process "$dir\Glossa.exe" -PassThru
if (-not $p.WaitForExit(90000)) { $p.Kill(); throw 'today''s app did not quit after saving' }
Remove-Item Env:\GLOSSA_TRIAL_SEED

Write-Host '== Make and sign the new setup with the release scripts =='
# The trial's helper is not in the installer script; the real port has no helper.
Copy-Item "$rel\glossa-bridge.exe" $dir
$new = "$root\build\bin\OpenGlossa-0.0.2-windows-x64-setup.exe"
$nsis = (Get-Command makensis -ErrorAction SilentlyContinue).Source
if (-not $nsis) { $nsis = 'C:\Program Files (x86)\NSIS\makensis.exe' }
& $nsis /DVERSION=0.0.2 /DVERSION_NUM=0.0.2.0 "/DEXE=$rel\Glossa.exe" "/DOUTFILE=$new" "/DWEBVIEW2=$root\build\bin\MicrosoftEdgeWebview2Setup.exe" "$root\build\windows\installer\glossa.nsi" | Out-Null; Check 'makensis'
./scripts/release-files.ps1 -Version 0.0.2 -Setup $new
$m = Get-Content -Raw build/release/latest.json | ConvertFrom-Json
$m.url = "http://127.0.0.1:8765/$(Split-Path $new -Leaf)"
$m | ConvertTo-Json -Depth 5 | Set-Content build/release/latest.json
$web = Start-Process python -ArgumentList '-m', 'http.server', '8765', '--bind', '127.0.0.1', '--directory', "$root\build\release" -PassThru
Start-Sleep 3

Write-Host '== Today''s updater takes it =='
$env:GLOSSA_UPDATE_ENDPOINT = 'http://127.0.0.1:8765/latest.json'
$env:GLOSSA_TRIAL_OUT = $out
$env:GLOSSA_TRIAL_TOUR = "$root\trial\rust-window\tours\screens.js"
.\build\bin\glossa-cli.exe -library $env:GLOSSA_LIBRARY run update.settings.set channel=stable | Out-Null
.\build\bin\glossa-cli.exe -library $env:GLOSSA_LIBRARY run update.install | Tee-Object "$out\update.txt"; Check 'update.install'
# The installer restarts the app by itself; it inherits the tour.
$deadline = (Get-Date).AddMinutes(4)
while ((Get-Date) -lt $deadline) {
  Start-Sleep 5
  if ((Test-Path "$out\8-spelling.bmp") -and -not (Get-Process Glossa -ErrorAction SilentlyContinue)) { break }
}
Stop-Process -Id $web.Id
$same = (Get-FileHash "$dir\Glossa.exe").Hash -eq (Get-FileHash "$rel\Glossa.exe").Hash
$ver = (Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Glossa).DisplayVersion
"installed program is the Rust window: $same; installed version: $ver" | Tee-Object -Append "$out\update.txt"
Get-ChildItem $out\*.bmp | ForEach-Object { magick $_.FullName ($_.FullName -replace '\.bmp$', '.png'); Remove-Item $_.FullName }
Get-Content "$out\report.txt"
if (-not $same -or -not (Test-Path "$out\8-spelling.png")) { throw 'the update or the tour did not finish' }
