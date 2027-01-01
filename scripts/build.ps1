# Builds the desktop app for Windows into build\bin\Glossa.exe with the version stamped in.
#   scripts\build.ps1                  direct-download build (has the updater)
#   scripts\build.ps1 -Store           Microsoft Store build (no updater: build tag "store")
# The frontend must already be built (cd frontend; npm ci; npm run build).
param([string]$Version = (& "$PSScriptRoot\version.ps1"), [switch]$Store, [string]$Out = 'build\bin\Glossa.exe')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Push-Location $root
try {
  $tags = 'desktop,production'
  if ($Store) { $tags += ',store' }
  $ld = "-s -w -H windowsgui -X github.com/Perlsowisdom/glossa/internal/command/core.Version=$Version"
  # OpenGlossa's Google sign-in client, when the build has it (docs/google-signin.md).
  if ($env:GLOSSA_GOOGLE_CLIENT_ID) {
    $ld += " -X github.com/Perlsowisdom/glossa/internal/plugin.GoogleClientID=$($env:GLOSSA_GOOGLE_CLIENT_ID) -X github.com/Perlsowisdom/glossa/internal/plugin.GoogleClientSecret=$($env:GLOSSA_GOOGLE_CLIENT_SECRET)"
  }
  New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
  # The icon, manifest and version info go in as a .syso file the linker picks up (not committed).
  Push-Location tools
  go run ./winres .. $Version
  $ok = $LASTEXITCODE
  Pop-Location
  if ($ok -ne 0) { throw 'winres failed' }
  # The Rust core, which the Go build links in (docs/building.md).
  Push-Location core
  rustup target add x86_64-pc-windows-gnu
  cargo build --release --locked --target x86_64-pc-windows-gnu
  $ok = $LASTEXITCODE
  Pop-Location
  if ($ok -ne 0) { throw 'cargo build failed' }
  New-Item -ItemType Directory -Force core/lib/windows_amd64 | Out-Null
  Copy-Item core/target/x86_64-pc-windows-gnu/release/libglossacore.a core/lib/windows_amd64/
  # Makes Go's build cache notice a changed library (scripts/build-core.sh).
  $stamp = (Get-FileHash core/lib/windows_amd64/libglossacore.a).Hash
  Set-Content internal/search/glossacore_stamp.h "#define GC_STAMP `"$stamp`""
  Copy-Item internal/search/glossacore_stamp.h internal/sqldriver/
  Copy-Item internal/search/glossacore_stamp.h internal/bible/biblecore/
  try {
    go build -trimpath -tags $tags -ldflags $ld -o $Out ./app
    if ($LASTEXITCODE -ne 0) { throw 'go build failed' }
  } finally { Remove-Item app/rsrc_windows_amd64.syso -ErrorAction SilentlyContinue }
  Write-Host "Built $Out version $Version tags $tags"
} finally { Pop-Location }
