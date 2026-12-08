# MemoryMesh installer — Windows (PowerShell)
#   irm https://raw.githubusercontent.com/deadhearth01/memory-mesh/main/install.ps1 | iex
# Set $env:MEMORYMESH_NO_SETUP=1 to skip auto-connecting your coding agents.
$ErrorActionPreference = "Stop"
$Repo = if ($env:MEMORYMESH_REPO) { $env:MEMORYMESH_REPO } else { "https://github.com/deadhearth01/memory-mesh" }

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
  Write-Host "-> Rust toolchain not found; installing rustup (https://rustup.rs)..."
  $tmp = Join-Path $env:TEMP "rustup-init.exe"
  Invoke-WebRequest -Uri "https://win.rustup.rs/x86_64" -OutFile $tmp
  & $tmp -y --profile minimal
  $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}

$here = if ($PSScriptRoot) { $PSScriptRoot } else { "" }
if ($here -and (Test-Path (Join-Path $here "Cargo.toml")) -and (Select-String -Path (Join-Path $here "Cargo.toml") -Pattern 'name = "memorymesh"' -Quiet)) {
  Write-Host "-> building MemoryMesh from $here"
  cargo install --path $here --force --locked
} else {
  Write-Host "-> installing MemoryMesh from $Repo"
  cargo install --git $Repo --force --locked
}

$bin = Join-Path $env:USERPROFILE ".cargo\bin\memorymesh.exe"
Write-Host "OK installed: $bin"
if (-not $env:MEMORYMESH_NO_SETUP) { & $bin setup }
Write-Host ""
Write-Host "Try it:   memorymesh demo --fresh ; memorymesh serve --open"
