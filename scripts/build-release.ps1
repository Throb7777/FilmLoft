param(
  [ValidateSet("x64", "x86", "all")]
  [string]$Arch = "x64",
  [string]$MetadataProxyUrl = $env:LOCAL_CINEMA_METADATA_PROXY_URL,
  [switch]$SkipClean,
  [switch]$KeepAppData
)

$ErrorActionPreference = "Stop"
$DefaultMetadataProxyUrl = "https://filmloft-metadata-proxy.filmloft-peter.workers.dev"

function Resolve-RepoRoot {
  $scriptDir = Split-Path -Parent $PSCommandPath
  return (Resolve-Path (Join-Path $scriptDir "..")).Path
}

function Stop-IfAppRunning {
  $running = @(
    Get-Process FilmLoft -ErrorAction SilentlyContinue
    Get-Process local-cinema-library -ErrorAction SilentlyContinue
  )
  if ($running) {
    $ids = ($running | Select-Object -ExpandProperty Id) -join ", "
    throw "FilmLoft is still running (PID: $ids). Close it before building."
  }
}

function Stop-IfDevServerRunning {
  try {
    $nodes = Get-CimInstance Win32_Process -Filter "name = 'node.exe'" -ErrorAction Stop
    $devNodes = $nodes | Where-Object {
      $_.CommandLine -and
      ($_.CommandLine -match "vite|tauri dev|vite preview") -and
      ($_.CommandLine -match [regex]::Escape($script:RepoRoot))
    }
    if ($devNodes) {
      $ids = ($devNodes | Select-Object -ExpandProperty ProcessId) -join ", "
      throw "A local dev server appears to be running (node PID: $ids). Stop it before building."
    }
  } catch {
    Write-Warning "Could not inspect node command lines. If the build cannot clean dist, stop dev servers and browsers using this app."
  }
}

function Remove-PathOrExplain([string]$Path) {
  if (-not (Test-Path -LiteralPath $Path)) {
    return
  }
  try {
    Remove-Item -LiteralPath $Path -Recurse -Force
  } catch {
    throw "Cannot remove '$Path'. It is probably locked by the app, a dev server, browser/WebView, or antivirus scan. Close those processes and retry."
  }
}

function Resolve-ArchSpec([string]$Arch) {
  if ($Arch -eq "x86") {
    return [PSCustomObject]@{
      Name = "x86"
      TauriTarget = "i686-pc-windows-msvc"
      ReleaseRoot = Join-Path $script:RepoRoot "src-tauri\target\i686-pc-windows-msvc\release"
    }
  }
  return [PSCustomObject]@{
    Name = "x64"
    TauriTarget = $null
    ReleaseRoot = Join-Path $script:RepoRoot "src-tauri\target\release"
  }
}

function Rebuild-PatchedNsisInstaller([string]$ReleaseRoot) {
  $patchScript = Join-Path $script:RepoRoot "scripts\patch-nsis-player-options.mjs"
  $installerScript = Get-ChildItem -LiteralPath (Join-Path $ReleaseRoot "nsis") -Recurse -Filter "installer.nsi" -ErrorAction Stop | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  $nsisWorkDir = Split-Path -Parent $installerScript.FullName
  $makensis = Join-Path $env:LOCALAPPDATA "tauri\NSIS\makensis.exe"
  if (-not (Test-Path -LiteralPath $patchScript)) {
    throw "NSIS patch script was not found: $patchScript"
  }
  if (-not $installerScript) {
    throw "NSIS installer script was not found under: $ReleaseRoot"
  }
  if (-not (Test-Path -LiteralPath $makensis)) {
    $makensis = (Get-Command makensis.exe -ErrorAction Stop).Source
  }

  & node $patchScript $installerScript.FullName
  if ($LASTEXITCODE -ne 0) {
    throw "NSIS installer patch failed with exit code $LASTEXITCODE."
  }

  Push-Location $nsisWorkDir
  try {
    & $makensis $installerScript.FullName
    if ($LASTEXITCODE -ne 0) {
      throw "Patched NSIS rebuild failed with exit code $LASTEXITCODE."
    }
  } finally {
    Pop-Location
  }

  $patchedOutput = Join-Path $nsisWorkDir "nsis-output.exe"
  if (-not (Test-Path -LiteralPath $patchedOutput)) {
    throw "Patched NSIS build completed but output was not found: $patchedOutput"
  }
  $bundleDir = Join-Path $ReleaseRoot "bundle\nsis"
  $latestInstaller = Get-ChildItem -LiteralPath $bundleDir -Filter "*.exe" -ErrorAction Stop | Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $latestInstaller) {
    throw "Could not find Tauri NSIS installer to replace in $bundleDir"
  }
  Copy-Item -LiteralPath $patchedOutput -Destination $latestInstaller.FullName -Force
  Write-Host "Rebuilt NSIS installer with FilmLoft player options:"
  Write-Host $latestInstaller.FullName
}

function Copy-CacheSafeInstaller([string]$InstallerPath, [string]$ArchName) {
  if (-not (Test-Path -LiteralPath $InstallerPath)) {
    throw "Cannot create cache-safe installer copy because the source was not found: $InstallerPath"
  }
  $bundleDir = Split-Path -Parent $InstallerPath
  $releaseDir = Join-Path $script:RepoRoot "release"
  New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null
  $version = (Get-Content -Raw (Join-Path $script:RepoRoot "package.json") | ConvertFrom-Json).version
  $baseName = "FilmLoft_$version`_windows_$ArchName`_setup"
  $dateStamp = Get-Date -Format "yyyyMMdd"
  $cacheSafeName = "$baseName-$dateStamp.exe"
  $cacheSafePath = Join-Path $releaseDir $cacheSafeName
  $suffix = 2
  while (Test-Path -LiteralPath $cacheSafePath) {
    $cacheSafeName = "$baseName-$dateStamp-$suffix.exe"
    $cacheSafePath = Join-Path $bundleDir $cacheSafeName
    $suffix += 1
  }
  Copy-Item -LiteralPath $InstallerPath -Destination $cacheSafePath -Force
  Write-Host "Built cache-safe NSIS installer:"
  Write-Host $cacheSafePath
  return $cacheSafePath
}

$script:RepoRoot = Resolve-RepoRoot
Set-Location $script:RepoRoot

if ($Arch -eq "all") {
  $baseArgs = @()
  if ($SkipClean) { $baseArgs += "-SkipClean" }
  if ($KeepAppData) { $baseArgs += "-KeepAppData" }
  if ($MetadataProxyUrl) { $baseArgs += @("-MetadataProxyUrl", $MetadataProxyUrl) }
  & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Arch x64 @baseArgs
  if ($LASTEXITCODE -ne 0) { throw "x64 release build failed with exit code $LASTEXITCODE." }
  & powershell -NoProfile -ExecutionPolicy Bypass -File $PSCommandPath -Arch x86 @baseArgs -SkipClean
  if ($LASTEXITCODE -ne 0) { throw "x86 release build failed with exit code $LASTEXITCODE." }
  return
}

$archSpec = Resolve-ArchSpec $Arch

Stop-IfAppRunning
Stop-IfDevServerRunning

if (-not $SkipClean) {
  Remove-PathOrExplain (Join-Path $script:RepoRoot "dist")
  Remove-PathOrExplain (Join-Path $archSpec.ReleaseRoot ".cargo-lock")
}

if (-not $KeepAppData) {
  $appDataDir = Join-Path $env:APPDATA "com.localcinema.library"
  Remove-PathOrExplain $appDataDir
  Write-Host "Cleared local app data for a fresh packaged-app test:"
  Write-Host $appDataDir
}

Remove-Item Env:\LOCAL_CINEMA_TMDB_API_KEY -ErrorAction SilentlyContinue
Write-Host "Building without an embedded TMDB API key; metadata uses the proxy URL or a user-entered key."

if (-not ($MetadataProxyUrl -and $MetadataProxyUrl.Trim())) {
  $MetadataProxyUrl = $DefaultMetadataProxyUrl
}

if ($MetadataProxyUrl -and $MetadataProxyUrl.Trim()) {
  $normalizedProxyUrl = $MetadataProxyUrl.Trim().TrimEnd("/")
  if (-not $normalizedProxyUrl.StartsWith("https://")) {
    throw "LOCAL_CINEMA_METADATA_PROXY_URL must start with https://"
  }
  $env:LOCAL_CINEMA_METADATA_PROXY_URL = $normalizedProxyUrl
  Write-Host "Building with embedded metadata proxy URL from LOCAL_CINEMA_METADATA_PROXY_URL."
} else {
  Remove-Item Env:\LOCAL_CINEMA_METADATA_PROXY_URL -ErrorAction SilentlyContinue
}

$npm = (Get-Command npm.cmd -ErrorAction SilentlyContinue).Source
if (-not $npm) {
  $npm = (Get-Command npm -ErrorAction Stop).Source
}

if ($archSpec.TauriTarget) {
  & $npm run tauri build -- --target $archSpec.TauriTarget
} else {
  & $npm run tauri build
}
if ($LASTEXITCODE -ne 0) {
  throw "Tauri $($archSpec.Name) release build failed with exit code $LASTEXITCODE."
}

Rebuild-PatchedNsisInstaller $archSpec.ReleaseRoot

$exe = Join-Path $archSpec.ReleaseRoot "FilmLoft.exe"
if (-not (Test-Path -LiteralPath $exe)) {
  throw "Build completed but expected executable was not found: $exe"
}

Write-Host "Built release executable:"
Write-Host $exe

$bundleDir = Join-Path $archSpec.ReleaseRoot "bundle\nsis"
if (Test-Path -LiteralPath $bundleDir) {
  $installers = Get-ChildItem -LiteralPath $bundleDir -Filter "*.exe" -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending
  if ($installers) {
    Write-Host "Built NSIS installer:"
    Write-Host $installers[0].FullName
    Copy-CacheSafeInstaller $installers[0].FullName $archSpec.Name | Out-Null
  }
}
