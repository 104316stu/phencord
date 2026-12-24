# Builds a self-contained Windows `PhencordInstaller-windows-<arch>.exe` (with embedded icon,
# no console window, and bundled phencord.dll + phencord.exe) plus `phencord-windows-<arch>.zip`.
param(
    [string]$Target = "",
    [string]$WasmDir = ""
)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$Dist = Join-Path $Root "dist"
New-Item -ItemType Directory -Force -Path $Dist | Out-Null

$ExplicitWasmDir = if ($WasmDir) { $WasmDir } elseif ($env:PHENCORD_WASM_DIR) { $env:PHENCORD_WASM_DIR } else { "" }
$ResolvedWasmDir = $ExplicitWasmDir
if (-not $ResolvedWasmDir) {
    $DistWasm = Join-Path $Root "dist\wasm-in"
    $TargetWasm = Join-Path $Root "target\wasm-plugins"
    if (Test-Path $DistWasm -PathType Container) {
        $ResolvedWasmDir = $DistWasm
    } elseif (Test-Path $TargetWasm -PathType Container) {
        $ResolvedWasmDir = $TargetWasm
    }
}

$WasmBundle = ""
$WasmManifest = ""
if ($ResolvedWasmDir) {
    $CandBundle = Join-Path $ResolvedWasmDir "phencord-plugins-wasm.tar.gz"
    $CandManifest = Join-Path $ResolvedWasmDir "plugins-manifest.json"
    if ((Test-Path $CandBundle -PathType Leaf) -and (Test-Path $CandManifest -PathType Leaf)) {
        $WasmBundle = (Resolve-Path -LiteralPath $CandBundle).Path
        $WasmManifest = (Resolve-Path -LiteralPath $CandManifest).Path
    } elseif ($ExplicitWasmDir) {
        throw "WasmDir '$ExplicitWasmDir' is missing phencord-plugins-wasm.tar.gz and plugins-manifest.json"
    }
}
if (-not $WasmBundle) {
    Write-Warning "No WASM plugin bundle found; packaging without built-in WASM plugins."
}

$CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($CargoToml -match '(?ms)\[workspace\.package\].*?^version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    throw "Failed to read workspace version from Cargo.toml"
}

$TargetRoot = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root "target" }
if (-not $Target) {
    $Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
    $TargetDir = Join-Path $TargetRoot "release"
    $TargetArgs = @()
} else {
    $Arch = if ($Target -like "aarch64*") { "aarch64" } else { "x86_64" }
    $TargetDir = Join-Path $TargetRoot "$Target\release"
    $TargetArgs = @("--target", $Target)
}

Push-Location $Root
try {
    Write-Host "Building Phencord loader & launcher v$Version (windows-$Arch)..."
    & cargo build --release @TargetArgs -p phencord-loader -p phencord-launcher
    if ($LASTEXITCODE -ne 0) { throw "cargo build loader/launcher failed ($LASTEXITCODE)" }

    $LoaderDll = Join-Path $TargetDir "phencord.dll"
    $LauncherExe = Join-Path $TargetDir "phencord.exe"
    if (-not (Test-Path $LoaderDll -PathType Leaf)) { throw "Missing $LoaderDll" }
    if (-not (Test-Path $LauncherExe -PathType Leaf)) { throw "Missing $LauncherExe" }

    Write-Host "Building self-contained PhencordInstaller-windows-$Arch.exe..."
    $env:PHENCORD_EMBED_LOADER_PATH = $LoaderDll
    $env:PHENCORD_EMBED_LAUNCHER_PATH = $LauncherExe
    if ($WasmBundle) {
        $env:PHENCORD_EMBED_WASM_BUNDLE_PATH = $WasmBundle
        $env:PHENCORD_EMBED_WASM_MANIFEST_PATH = $WasmManifest
    } else {
        Remove-Item Env:PHENCORD_EMBED_WASM_BUNDLE_PATH -ErrorAction SilentlyContinue
        Remove-Item Env:PHENCORD_EMBED_WASM_MANIFEST_PATH -ErrorAction SilentlyContinue
    }
    try {
        & cargo build --release @TargetArgs -p phencord-installer
        if ($LASTEXITCODE -ne 0) { throw "cargo build phencord-installer failed ($LASTEXITCODE)" }
    } finally {
        Remove-Item Env:PHENCORD_EMBED_LOADER_PATH -ErrorAction SilentlyContinue
        Remove-Item Env:PHENCORD_EMBED_LAUNCHER_PATH -ErrorAction SilentlyContinue
        Remove-Item Env:PHENCORD_EMBED_WASM_BUNDLE_PATH -ErrorAction SilentlyContinue
        Remove-Item Env:PHENCORD_EMBED_WASM_MANIFEST_PATH -ErrorAction SilentlyContinue
    }

    $InstallerExe = Join-Path $TargetDir "phencord-installer.exe"
    if (-not (Test-Path $InstallerExe -PathType Leaf)) { throw "Missing $InstallerExe" }

    $StandaloneOut = Join-Path $Dist "PhencordInstaller-windows-$Arch.exe"
    Copy-Item -Path $InstallerExe -Destination $StandaloneOut -Force

    $ZipOut = Join-Path $Dist "phencord-windows-$Arch.zip"
    if (Test-Path $ZipOut) { Remove-Item $ZipOut -Force }
    $ZipItems = @($InstallerExe, $LauncherExe, $LoaderDll)
    if ($WasmBundle) {
        $ZipItems += @($WasmBundle, $WasmManifest)
    }
    Compress-Archive -LiteralPath $ZipItems -DestinationPath $ZipOut -Force

    Write-Host "Packaged:"
    Write-Host "  Standalone: $StandaloneOut"
    Write-Host "  Archive:    $ZipOut"
} finally {
    Pop-Location
}
