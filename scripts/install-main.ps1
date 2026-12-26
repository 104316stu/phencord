# Adds Phencord to your usual Discord on Windows, instead of to a copy of its own.
#
#   irm https://raw.githubusercontent.com/104316stu/phencord/main/scripts/install-main.ps1 | iex
#
# Discord must be the new one: Settings > Phoenix > Switch to Phoenix. Its files are not changed. The Discord shortcuts
# and the login entry open main-discord\launch.vbs, which starts Discord together with Phencord. When that goes wrong,
# Discord opens without Phencord. Run it again to repair it. To put the shortcuts back:
#
#   powershell -ExecutionPolicy Bypass -File "$env:LOCALAPPDATA\PhencordMain\phencord\install-main.ps1" -Undo
param(
    [switch]$Undo,
    # The rest is for tests. $From is a folder with the files of a release.
    [string]$From = "",
    [string]$DiscordRoot = (Join-Path $env:LOCALAPPDATA "Discord"),
    [string]$Dest = (Join-Path $env:LOCALAPPDATA "PhencordMain"),
    [string[]]$ShortcutDirs = @(
        [Environment]::GetFolderPath("Desktop"),
        [Environment]::GetFolderPath("Programs"),
        (Join-Path $env:APPDATA "Microsoft\Internet Explorer\Quick Launch")
    ),
    [string]$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
)

& {
$ErrorActionPreference = "Stop"
# The progress bar of Windows PowerShell makes downloads many times slower.
$ProgressPreference = "SilentlyContinue"
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

$Repo = "104316stu/phencord"
$Zip = "phencord-windows-x86_64.zip"
$Main = "phencord-main-discord.zip"
$Bin = Join-Path $Dest "phencord"
$HomeDir = Join-Path $Dest "phencord-home"
$Vbs = Join-Path $Bin "launch.vbs"
$Backup = Join-Path $Bin "shortcuts-backup.json"
$WScript = Join-Path $env:WINDIR "System32\wscript.exe"
$Utf8 = New-Object System.Text.UTF8Encoding $false
$Shell = New-Object -ComObject WScript.Shell

function Read-Backup {
    if (Test-Path -LiteralPath $Backup) { return [IO.File]::ReadAllText($Backup, $Utf8) | ConvertFrom-Json }
    return [pscustomobject]@{ shortcuts = @(); run = $null }
}

function Test-Ours([string]$Command) { return $Command.IndexOf($Vbs, [StringComparison]::OrdinalIgnoreCase) -ge 0 }

function Get-LoginEntry {
    $Key = Get-ItemProperty -LiteralPath $RunKey -ErrorAction SilentlyContinue
    if ($Key -and $Key.PSObject.Properties["Discord"]) { return [string]$Key.Discord }
    return $null
}

function Restore-Shortcuts {
    $Old = Read-Backup
    foreach ($Saved in @($Old.shortcuts)) {
        if (-not (Test-Path -LiteralPath $Saved.Path)) { continue }
        if ($Saved.Created) { Remove-Item -LiteralPath $Saved.Path; continue }
        $Link = $Shell.CreateShortcut($Saved.Path)
        $Link.TargetPath = $Saved.Target; $Link.Arguments = $Saved.Args
        $Link.IconLocation = $Saved.Icon; $Link.WorkingDirectory = $Saved.WorkDir
        $Link.Save()
    }
    if ($Old.run -and (Get-LoginEntry)) { Set-ItemProperty -LiteralPath $RunKey -Name Discord -Value $Old.run }
    if (Test-Path -LiteralPath $Backup) { Remove-Item -LiteralPath $Backup }
    Write-Host "Your Discord shortcuts are back to normal. Phencord's files are still in $Dest."
}

function Update-Shortcuts {
    $Old = Read-Backup
    $Saved = @($Old.shortcuts)
    $Root = $DiscordRoot.TrimEnd("\") + "\"
    $Count = 0
    $Links = @($ShortcutDirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -Filter *.lnk -ErrorAction SilentlyContinue })
    foreach ($File in $Links) {
        $Link = $Shell.CreateShortcut($File.FullName)
        $IsOurs = Test-Ours $Link.Arguments
        if (-not $IsOurs -and -not $Link.TargetPath.StartsWith($Root, [StringComparison]::OrdinalIgnoreCase)) { continue }
        $Count++
        if ($IsOurs) { continue }
        # Discord may have made a shortcut anew since the last time.
        $Saved = @($Saved | Where-Object { $_.Path -ne $File.FullName })
        $Saved += [pscustomobject]@{ Path = $File.FullName; Target = $Link.TargetPath; Args = $Link.Arguments; Icon = $Link.IconLocation; WorkDir = $Link.WorkingDirectory; Created = $false }
        Save-Backup $Saved $Old.run
        Set-Shortcut $Link
    }
    if (-not $Count) {
        $Path = Join-Path $ShortcutDirs[0] "Discord.lnk"
        $Saved += [pscustomobject]@{ Path = $Path; Target = ""; Args = ""; Icon = ""; WorkDir = ""; Created = $true }
        Save-Backup $Saved $Old.run
        Set-Shortcut ($Shell.CreateShortcut($Path))
        $Count = 1
    }
    $Login = Get-LoginEntry
    if ($Login -and -not (Test-Ours $Login)) {
        Save-Backup $Saved $Login
        Set-ItemProperty -LiteralPath $RunKey -Name Discord -Value "`"$WScript`" `"$Vbs`" --start-inactive"
    }
    return $Count
}

function Save-Backup($Shortcuts, $Login) {
    [IO.File]::WriteAllText($Backup, (@{ shortcuts = @($Shortcuts); run = $Login } | ConvertTo-Json -Depth 4), $Utf8)
}

function Set-Shortcut($Link) {
    $Link.TargetPath = $WScript; $Link.Arguments = "`"$Vbs`""; $Link.WorkingDirectory = $Bin
    $Icon = Join-Path $DiscordRoot "app.ico"
    $Link.IconLocation = if (Test-Path -LiteralPath $Icon) { "$Icon,0" } else { "$(Join-Path $DiscordRoot 'Discord.exe'),0" }
    $Link.Save()
}

function Get-ReleaseFile([string]$Name, [string]$To) {
    $Path = Join-Path $To $Name
    if ($From) { Copy-Item -LiteralPath (Join-Path $From $Name) $Path } else {
        Invoke-WebRequest -Uri "https://github.com/$Repo/releases/latest/download/$Name" -OutFile $Path -UseBasicParsing
    }
    return $Path
}

function Assert-Checksum([string]$Path, [string]$Sums) {
    $Name = Split-Path -Leaf $Path
    $Line = Get-Content -LiteralPath $Sums | Where-Object { $_ -match "^[0-9a-fA-F]{64}\s+\*?$([regex]::Escape($Name))$" } | Select-Object -First 1
    if (-not $Line) { throw "The release has no checksum for $Name." }
    if (($Line -split "\s+")[0] -ne (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash) { throw "$Name did not arrive as it was sent. Try again." }
}

if ($Undo) { Restore-Shortcuts; return }

# Nothing is changed before it is clear that this Discord can take Phencord.
if (-not (Test-Path -LiteralPath (Join-Path $DiscordRoot "Discord.exe"))) {
    Write-Host "Discord is not installed here. Get it from https://discord.com/download, open it once and run this again." -ForegroundColor Yellow
    return
}
$Settings = Join-Path $DiscordRoot "launcher_settings.toml"
$IsOld = (Test-Path -LiteralPath $Settings) -and ([IO.File]::ReadAllText($Settings) -match '(?m)^\s*distribution\s*=\s*"(?!phoenix")')
if ($IsOld -or -not (Get-ChildItem (Join-Path $DiscordRoot "phoenix-*\Discord.exe") -ErrorAction SilentlyContinue)) {
    Write-Host "This is still the old Discord, and Phencord only works in the new one." -ForegroundColor Yellow
    Write-Host "Open Discord, go to Settings, search for Phoenix and choose Switch to Phoenix. Then run this again."
    Write-Host "No Phoenix there? Discord gives it to Nitro members first. Nothing was changed."
    return
}

$Commands = @(Get-LoginEntry) + @($ShortcutDirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -Filter *Discord*.lnk -ErrorAction SilentlyContinue } | ForEach-Object { $Shell.CreateShortcut($_.FullName).Arguments })
if ($Commands | Where-Object { $_ -like "*\launch.vbs*" -and -not (Test-Ours $_) }) {
    Write-Host "This Discord already starts with a Phencord from another folder. Nothing was changed." -ForegroundColor Yellow
    return
}

$Tmp = Join-Path ([IO.Path]::GetTempPath()) ("phencord-main-" + [Guid]::NewGuid())
New-Item -ItemType Directory -Path $Tmp | Out-Null
try {
    Write-Host "Downloading Phencord (about 65 MB)..."
    $Sums = Get-ReleaseFile "checksums.sha256" $Tmp
    foreach ($Name in $Zip, $Main) {
        $Path = Get-ReleaseFile $Name $Tmp
        Assert-Checksum $Path $Sums
        Expand-Archive -LiteralPath $Path -DestinationPath (Join-Path $Tmp "files") -Force
    }
    $Files = Join-Path $Tmp "files"
    foreach ($Name in "phencord.exe", "phencord.dll", "phencord-plugins-wasm.tar.gz", "launch.ps1", "launch.vbs", "install-main.ps1", "config.json") {
        if (-not (Test-Path -LiteralPath (Join-Path $Files $Name) -PathType Leaf)) { throw "The release has no $Name." }
    }
    $Plugins = Join-Path $Tmp "home\plugins\builtin"
    New-Item -ItemType Directory -Force $Plugins, $Bin, $HomeDir | Out-Null
    & (Join-Path $env:WINDIR "System32\tar.exe") -xzf (Join-Path $Files "phencord-plugins-wasm.tar.gz") -C $Plugins
    if ($LASTEXITCODE -ne 0) { throw "The plugins could not be unpacked ($LASTEXITCODE)." }

    foreach ($Name in "phencord.exe", "launch.ps1", "launch.vbs", "install-main.ps1") {
        Copy-Item -LiteralPath (Join-Path $Files $Name) (Join-Path $Bin $Name) -Force
    }
    # What an open Discord uses is replaced at its next start, by launch.ps1.
    if (Test-Path -LiteralPath (Join-Path $Bin "phencord.dll")) {
        $Next = Join-Path $Bin "next-home"
        if (Test-Path -LiteralPath $Next) { Remove-Item -LiteralPath $Next -Recurse -Force }
        Copy-Item -LiteralPath (Join-Path $Tmp "home") $Next -Recurse
        Copy-Item -LiteralPath (Join-Path $Files "phencord.dll") (Join-Path $Bin "phencord.next.dll") -Force
    } else {
        Copy-Item -Path (Join-Path $Tmp "home\*") $HomeDir -Recurse -Force
        Copy-Item -LiteralPath (Join-Path $Files "phencord.dll") (Join-Path $Bin "phencord.dll")
    }
    $Config = Join-Path $HomeDir "config.json"
    if (-not (Test-Path -LiteralPath $Config)) { Copy-Item -LiteralPath (Join-Path $Files "config.json") $Config }

    $Count = Update-Shortcuts
    Write-Host ""
    Write-Host "Done. Phencord is in your usual Discord now ($Count shortcuts changed)." -ForegroundColor Green
    Write-Host "Quit Discord completely (right-click its icon beside the clock, Quit Discord) and open it again as always."
} finally {
    Remove-Item -LiteralPath $Tmp -Recurse -Force -ErrorAction SilentlyContinue
}
}
