param(
  [string]$OutputDir = "release"
)

$ErrorActionPreference = "Stop"

function Resolve-RepoRoot {
  $scriptDir = Split-Path -Parent $PSCommandPath
  return (Resolve-Path (Join-Path $scriptDir "..")).Path
}

function Should-Exclude([string]$RelativePath) {
  $normalized = $RelativePath.Replace("\", "/")
  $excludedPrefixes = @(
    ".git/",
    ".agents/",
    ".codex/",
    ".private-docs/",
    "node_modules/",
    "dist/",
    "tmp/",
    "release/",
    "_install-probe/",
    "docs/",
    "src-tauri/target/",
    "src-tauri/target-local/",
    "src-tauri/gen/"
  )
  foreach ($prefix in $excludedPrefixes) {
    if ($normalized.StartsWith($prefix)) { return $true }
  }
  $fileName = [IO.Path]::GetFileName($RelativePath)
  $excludedNames = @("Thumbs.db", "Desktop.ini", ".DS_Store")
  if ($excludedNames -contains $fileName) { return $true }
  if ($fileName -like "*.log") { return $true }
  if ($fileName -like "*.db") { return $true }
  if ($fileName -like "*.db-*") { return $true }
  if ($fileName -like "*.sqlite3") { return $true }
  if ($fileName -like "*.sqlite3-*") { return $true }
  if ($fileName -like "library.sqlite3*") { return $true }
  if ($fileName -like "*.bak") { return $true }
  if ($fileName -like ".env*") { return $true }
  if ($fileName -like "*.exe") { return $true }
  if ($normalized -like "scripts/qa-phase-*.mjs") { return $true }
  return $false
}

function Get-RelativePath([string]$BasePath, [string]$FullPath) {
  $base = (Resolve-Path -LiteralPath $BasePath).Path.TrimEnd("\") + "\"
  $full = (Resolve-Path -LiteralPath $FullPath).Path
  if (-not $full.StartsWith($base, [StringComparison]::OrdinalIgnoreCase)) {
    throw "Path '$FullPath' is not under '$BasePath'."
  }
  return $full.Substring($base.Length)
}

$repoRoot = Resolve-RepoRoot
$packageJson = Get-Content -Raw (Join-Path $repoRoot "package.json") | ConvertFrom-Json
$version = $packageJson.version
$dateStamp = Get-Date -Format "yyyyMMdd"
$outputRoot = Join-Path $repoRoot $OutputDir
$stageRoot = Join-Path $env:TEMP "FilmLoft-source-$version-$dateStamp"
$stageProject = Join-Path $stageRoot "FilmLoft-$version"

if (Test-Path -LiteralPath $stageRoot) {
  Remove-Item -LiteralPath $stageRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stageProject | Out-Null
New-Item -ItemType Directory -Force -Path $outputRoot | Out-Null

$files = Get-ChildItem -LiteralPath $repoRoot -Recurse -File -Force | Where-Object {
  $relative = Get-RelativePath $repoRoot $_.FullName
  -not (Should-Exclude $relative)
}

foreach ($file in $files) {
  $relative = Get-RelativePath $repoRoot $file.FullName
  $destination = Join-Path $stageProject $relative
  $destinationDir = Split-Path -Parent $destination
  if (-not (Test-Path -LiteralPath $destinationDir)) {
    New-Item -ItemType Directory -Force -Path $destinationDir | Out-Null
  }
  Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
}

$zipPath = Join-Path $outputRoot "FilmLoft_$version`_source_$dateStamp.zip"
if (Test-Path -LiteralPath $zipPath) {
  Remove-Item -LiteralPath $zipPath -Force
}
Compress-Archive -LiteralPath $stageProject -DestinationPath $zipPath -Force
Write-Host "Built source zip:"
Write-Host $zipPath

$tar = Get-Command tar.exe -ErrorAction SilentlyContinue
if ($tar) {
  $tarPath = Join-Path $outputRoot "FilmLoft_$version`_source_$dateStamp.tar.gz"
  if (Test-Path -LiteralPath $tarPath) {
    Remove-Item -LiteralPath $tarPath -Force
  }
  Push-Location $stageRoot
  try {
    & $tar.Source -czf $tarPath "FilmLoft-$version"
    if ($LASTEXITCODE -ne 0) {
      throw "tar failed with exit code $LASTEXITCODE"
    }
  } finally {
    Pop-Location
  }
  Write-Host "Built source tar.gz:"
  Write-Host $tarPath
}

Remove-Item -LiteralPath $stageRoot -Recurse -Force
