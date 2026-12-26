# Phencord installer for Windows (x86_64 and arm64).
$ErrorActionPreference = "Stop"

# Enforce TLS 1.2+ (and TLS 1.3 when supported by the .NET runtime).
try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13
} catch {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
}

$Repo = if ($env:PHENCORD_REPO) { $env:PHENCORD_REPO } else { "aerosstube/phencord" }
if ($Repo -notmatch '^[A-Za-z0-9._-]+/[A-Za-z0-9._-]+$' -or $Repo -match '(^|/)\.\.?(/|$)') {
    throw "Invalid PHENCORD_REPO: $Repo"
}

$Arch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
$Asset = "phencord-windows-$Arch.zip"
$RequestedChannel = if ($env:PHENCORD_CHANNEL) { $env:PHENCORD_CHANNEL.ToLower() } else { "" }
$Channel = if ($RequestedChannel) { $RequestedChannel } else { "beta" }

function Get-GitHubReleases {
    Invoke-RestMethod -Uri "https://api.github.com/repos/$Repo/releases?per_page=30" -Headers @{ Accept = "application/vnd.github+json" }
}

function Find-BetaTag($Releases) {
    $Match = $Releases | Where-Object {
        -not $_.draft -and $_.tag_name -ne "nightly" -and $_.tag_name -match '^v\d+\.\d+\.\d+' -and $_.tag_name -notmatch '-nightly(\.|$)'
    } | Select-Object -First 1
    if ($Match) { return $Match.tag_name }
    return $null
}

function Find-NightlyTag($Releases) {
    $Match = $Releases | Where-Object {
        -not $_.draft -and $_.tag_name -match '^v\d+\.\d+\.\d+-nightly(\.|$)'
    } | Select-Object -First 1
    if ($Match) { return $Match.tag_name }
    $Legacy = $Releases | Where-Object { -not $_.draft -and $_.tag_name -eq "nightly" } | Select-Object -First 1
    if ($Legacy) { return $Legacy.tag_name }
    return $null
}

switch ($Channel) {
    { $_ -in @("beta", "stable") } {
        $Channel = "beta"
        $Base = "https://github.com/$Repo/releases/latest/download"
        try {
            Invoke-WebRequest -Uri "$Base/checksums.sha256" -Method Head -UseBasicParsing | Out-Null
        } catch {
            $Releases = Get-GitHubReleases
            $BetaTag = Find-BetaTag $Releases
            if ($BetaTag) {
                $Channel = "beta ($BetaTag)"
                $Base = "https://github.com/$Repo/releases/download/$BetaTag"
            } elseif (-not $RequestedChannel) {
                $NightlyTag = Find-NightlyTag $Releases
                if (-not $NightlyTag) { throw "No published release found in $Repo." }
                $Channel = "nightly ($NightlyTag)"
                $Base = "https://github.com/$Repo/releases/download/$NightlyTag"
                Write-Host "No beta release published yet; falling back to $Channel..."
            } else {
                throw "No published beta release found in $Repo."
            }
        }
    }
    "nightly" {
        $Releases = Get-GitHubReleases
        $Tag = Find-NightlyTag $Releases
        if (-not $Tag) { throw "No published nightly release found in $Repo." }
        $Channel = "nightly ($Tag)"
        $Base = "https://github.com/$Repo/releases/download/$Tag"
    }
    default { throw "Invalid PHENCORD_CHANNEL: $Channel (expected beta or nightly)" }
}

$Tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("phencord-install-" + [System.Guid]::NewGuid())
New-Item -ItemType Directory -Path $Tmp | Out-Null

try {
    Write-Host "Downloading $Asset ($Channel) and checksums.sha256..."
    $ZipPath = Join-Path $Tmp $Asset
    $SumsPath = Join-Path $Tmp "checksums.sha256"
    Invoke-WebRequest -Uri "$Base/$Asset" -OutFile $ZipPath -UseBasicParsing
    Invoke-WebRequest -Uri "$Base/checksums.sha256" -OutFile $SumsPath -UseBasicParsing

    $EscapedAsset = [regex]::Escape($Asset)
    $Line = Get-Content $SumsPath | Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$EscapedAsset$" } | Select-Object -First 1
    if (-not $Line) { throw "Checksum entry for $Asset not found." }
    $Expected = ($Line -split "\s+")[0].ToLower()
    $Actual = (Get-FileHash -Algorithm SHA256 -Path $ZipPath).Hash.ToLower()
    if ($Expected -ne $Actual) { throw "SHA-256 mismatch: expected $Expected, got $Actual" }

    $Stage = Join-Path $Tmp "extract"
    New-Item -ItemType Directory -Path $Stage | Out-Null
    Expand-Archive -Path $ZipPath -DestinationPath $Stage -Force

    foreach ($Required in @("phencord.exe", "phencord.dll")) {
        if (-not (Test-Path (Join-Path $Stage $Required) -PathType Leaf)) {
            throw "Extracted archive is missing $Required."
        }
    }
    $HasWasmBundle = Test-Path (Join-Path $Stage "phencord-plugins-wasm.tar.gz") -PathType Leaf
    $HasWasmManifest = Test-Path (Join-Path $Stage "plugins-manifest.json") -PathType Leaf
    if ($HasWasmBundle -ne $HasWasmManifest) {
        throw "Extracted archive must include both phencord-plugins-wasm.tar.gz and plugins-manifest.json."
    }

    $Dest = Join-Path $env:LOCALAPPDATA "Phencord\bin"
    New-Item -ItemType Directory -Force -Path $Dest | Out-Null
    Copy-Item -Path (Join-Path $Stage "*") -Destination $Dest -Recurse -Force
    if (-not $HasWasmBundle) {
        Remove-Item -LiteralPath (Join-Path $Dest "phencord-plugins-wasm.tar.gz") -Force -ErrorAction SilentlyContinue
        Remove-Item -LiteralPath (Join-Path $Dest "plugins-manifest.json") -Force -ErrorAction SilentlyContinue
    }

    & (Join-Path $Dest "phencord.exe") init
    if ($LASTEXITCODE -ne 0) { throw "phencord.exe init failed ($LASTEXITCODE)" }

    $Shell = New-Object -ComObject WScript.Shell
    $StartMenu = Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs"
    $Shortcut = $Shell.CreateShortcut((Join-Path $StartMenu "Phencord.lnk"))
    $Shortcut.TargetPath = Join-Path $Dest "phencord.exe"
    $Shortcut.Arguments = "run"
    $Shortcut.Save()

    $SafeShortcut = $Shell.CreateShortcut((Join-Path $StartMenu "Phencord (Safe Mode).lnk"))
    $SafeShortcut.TargetPath = Join-Path $Dest "phencord.exe"
    $SafeShortcut.Arguments = "safe"
    $SafeShortcut.Save()

    Write-Host "Copied Phencord to $Dest and added it to the Start Menu."
    $Installer = Join-Path $Dest "phencord-installer.exe"
    $Opened = $false
    # Over SSH nobody would see the window.
    if ($env:PHENCORD_NO_OPEN -ne "1" -and [Environment]::UserInteractive -and (Test-Path $Installer -PathType Leaf)) {
        Write-Host "Opening Phencord Installer. Click its button to go on."
        # Without a graphics driver the window ends at once with an error. Then commands do the same work.
        try {
            $Window = Start-Process -FilePath $Installer -PassThru
            # Windows PowerShell loses the exit code when nobody has asked for the handle.
            $null = $Window.Handle
            $Opened = -not ($Window.WaitForExit(3000) -and $Window.ExitCode)
        } catch {
            Write-Host $_.Exception.Message
        }
        if (-not $Opened) { Write-Host "The window cannot be shown on this computer." }
    }
    if (-not $Opened) {
        Write-Host "To finish, run these two commands. They download Discord Phoenix and put Phencord into it."
        Write-Host "  & `"$Dest\phencord.exe`" download-phoenix"
        Write-Host "  & `"$Dest\phencord.exe`" install"
    }
} finally {
    Remove-Item -Recurse -Force $Tmp -ErrorAction SilentlyContinue
}
