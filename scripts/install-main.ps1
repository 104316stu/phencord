# Adds Phencord to your usual Discord on Windows, instead of to a copy of its own.
#
#   irm https://raw.githubusercontent.com/104316stu/phencord/main/scripts/install-main.ps1 | iex
#
# PhencordInstaller-windows-x86_64.exe of this fork runs it too, see crates/phencord-setup.
#
# Discord must be the new one: Settings > Phoenix > Switch to Phoenix. Its files are not changed. The Discord shortcuts
# and the login entry open main-discord\launch.vbs, which starts Discord together with Phencord. When that goes wrong,
# Discord opens without Phencord. At the end it starts Discord again and looks whether Phencord is in it. Run it again to
# repair it. To put the shortcuts back:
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
    [switch]$NoStart = ($env:PHENCORD_NO_START -eq "1"),
    [string]$ReportDir = [Environment]::GetFolderPath("Desktop"),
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
$Log = Join-Path $HomeDir "logs\phencord.log"
# What opens launch.vbs. Some versions of Windows come without VBScript, and there PowerShell opens launch.ps1.
$Starter = Join-Path $env:WINDIR "System32\wscript.exe"
$StarterArgs = "`"$Vbs`""
$ScriptHost = @("HKCU:", "HKLM:") | ForEach-Object { Get-ItemProperty -LiteralPath "$_\Software\Microsoft\Windows Script Host\Settings" -ErrorAction SilentlyContinue } | Where-Object { $_.PSObject.Properties["Enabled"] -and "$($_.Enabled)" -eq "0" }
if ($ScriptHost -or -not (Test-Path -LiteralPath $Starter) -or -not (Test-Path -LiteralPath (Join-Path $env:WINDIR "System32\vbscript.dll"))) {
    $Starter = Join-Path $env:WINDIR "System32\WindowsPowerShell\v1.0\powershell.exe"
    $StarterArgs = "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$(Join-Path $Bin 'launch.ps1')`""
}
$StarterInactive = if ($Starter -like "*wscript.exe") { "--start-inactive" } else { "-StartInactive" }
$Utf8 = New-Object System.Text.UTF8Encoding $false
$Shell = New-Object -ComObject WScript.Shell

function Read-Backup {
    if (Test-Path -LiteralPath $Backup) { return [IO.File]::ReadAllText($Backup, $Utf8) | ConvertFrom-Json }
    return [pscustomobject]@{ shortcuts = @(); run = $null }
}

function Test-Ours([string]$Command) { return $Command.IndexOf((Join-Path $Bin "launch."), [StringComparison]::OrdinalIgnoreCase) -ge 0 }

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
    # Icons pinned to the taskbar are in a hidden folder, which only -Force looks into.
    $Links = @($ShortcutDirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -Force -Filter *.lnk -ErrorAction SilentlyContinue })
    foreach ($File in $Links) {
        $Link = $Shell.CreateShortcut($File.FullName)
        $IsOurs = Test-Ours $Link.Arguments
        if (-not $IsOurs -and -not $Link.TargetPath.StartsWith($Root, [StringComparison]::OrdinalIgnoreCase)) { continue }
        $Count++
        if ($IsOurs) { Set-Shortcut $Link; continue }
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
    if ($Login) {
        if (-not (Test-Ours $Login)) { Save-Backup $Saved $Login }
        Set-ItemProperty -LiteralPath $RunKey -Name Discord -Value "`"$Starter`" $StarterArgs $StarterInactive"
    }
    return $Count
}

function Save-Backup($Shortcuts, $Login) {
    [IO.File]::WriteAllText($Backup, (@{ shortcuts = @($Shortcuts); run = $Login } | ConvertTo-Json -Depth 4), $Utf8)
}

function Set-Shortcut($Link) {
    $Link.TargetPath = $Starter; $Link.Arguments = $StarterArgs; $Link.WorkingDirectory = $Bin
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

# The Discord that is meant, and the ones of their own that Phencord's installer makes: Discord lets only one of them be
# open, and opening another one just shows it.
function Get-Discords {
    $Root = $DiscordRoot.TrimEnd("\") + "\"
    $Own = (Join-Path $env:LOCALAPPDATA "Phencord") + "\"
    Get-Process Discord, DiscordDevelopment, DiscordPhoenix, discord_media -ErrorAction SilentlyContinue | Where-Object {
        $_.ProcessName -in "DiscordDevelopment", "DiscordPhoenix" -or
        ($_.Path -and ($_.Path.StartsWith($Root, [StringComparison]::OrdinalIgnoreCase) -or $_.Path.StartsWith($Own, [StringComparison]::OrdinalIgnoreCase)))
    }
}

# The lines Phencord wrote since $Since, in seconds since 1970.
function Get-NewLog([long]$Since) {
    if (-not (Test-Path -LiteralPath $Log)) { return @() }
    try {
        $Stream = [IO.File]::Open($Log, "Open", "Read", "ReadWrite,Delete")
        try { $Lines = (New-Object IO.StreamReader $Stream).ReadToEnd() -split "\r?\n" } finally { $Stream.Dispose() }
    } catch { return @() }
    return @($Lines | Where-Object { $_ -match "^\[(\d+)\]" -and [long]$Matches[1] -ge $Since })
}

function Write-Report([long]$Since, [string]$Why) {
    $Text = @("Phencord did not start in Discord: $Why", "Windows $([Environment]::OSVersion.Version), PowerShell $($PSVersionTable.PSVersion), starts with $(Split-Path -Leaf $Starter)", "", "== Discord")
    $Text += Get-ChildItem -LiteralPath $DiscordRoot -ErrorAction SilentlyContinue | ForEach-Object { "$($_.LastWriteTime)  $($_.Name)" }
    foreach ($Name in "launcher_settings.toml", "install-state\phoenix.toml") { $Text += Get-Content -LiteralPath (Join-Path $DiscordRoot $Name) -ErrorAction SilentlyContinue }
    $Text += "", "== Open now"
    $Text += Get-Process Discord*, phencord* -ErrorAction SilentlyContinue | ForEach-Object { "$($_.Id)  $($_.ProcessName)  $($_.Path)" }
    $Text += "", "== Login entry", (Get-LoginEntry), "", "== Shortcuts"
    $Text += @((Read-Backup).shortcuts) | ForEach-Object { $Link = $Shell.CreateShortcut($_.Path); "$($_.Path) -> $($Link.TargetPath) $($Link.Arguments)" }
    foreach ($Name in "launch-guard.log", "launch.log", "launch.log.out", "mod-off.txt") {
        $Text += "", "== $Name"
        $Text += Get-Content -LiteralPath (Join-Path $Bin $Name) -Tail 20 -ErrorAction SilentlyContinue
    }
    $Text += "", "== phencord.log"
    $Text += Get-NewLog $Since | Select-Object -First 80
    $Path = Join-Path $ReportDir "phencord-report.txt"
    # Names of people do not belong into something that is sent around.
    $Text = ($Text -join "`r`n") -replace [regex]::Escape($env:USERNAME), "me"
    [IO.File]::WriteAllText($Path, $Text, $Utf8)
    return $Path
}

# Opens Discord as its shortcuts do and waits until Phencord says that its plugins run.
function Start-AndCheck {
    $Open = @(Get-Discords)
    if ($Open) {
        Write-Host "Closing Discord..."
        $Open | Stop-Process -Force -ErrorAction SilentlyContinue
        for ($i = 0; $i -lt 50 -and (Get-Discords); $i++) { Start-Sleep -Milliseconds 200 }
        # The script that watched it writes down how it ended.
        Start-Sleep -Seconds 2
    }
    if (Get-Discords) { return "Discord could not be closed. Close it yourself and run this again." }
    Write-Host "Opening Discord with Phencord. The first time takes up to a minute..."
    $script:Since = [DateTimeOffset]::UtcNow.ToUnixTimeSeconds()
    Start-Process -FilePath $Starter -ArgumentList $StarterArgs -WorkingDirectory $Bin
    $Plugins = $null
    for ($i = 0; $i -lt 180 -and -not $Plugins; $i++) {
        Start-Sleep -Milliseconds 500
        $Plugins = Get-NewLog $script:Since | Where-Object { $_ -match "started \d+ plugins" } | Select-Object -First 1
    }
    if ($Plugins -and (Get-Discords)) { return $null }
    if ($Plugins) { return "Discord closed right after its start." }
    if (Get-NewLog $script:Since) { return "Phencord is in Discord, but its plugins did not start." }
    if (Get-Discords) { return "Discord is open without Phencord." }
    return "Discord did not open."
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

$Commands = @(Get-LoginEntry) + @($ShortcutDirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | ForEach-Object { Get-ChildItem -LiteralPath $_ -Recurse -Force -Filter *Discord*.lnk -ErrorAction SilentlyContinue } | ForEach-Object { $Shell.CreateShortcut($_.FullName).Arguments })
if ($Commands | Where-Object { ($_ -like "*\launch.vbs*" -or $_ -like "*\launch.ps1*") -and -not (Test-Ours $_) }) {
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
    Write-Host "Phencord is set up ($Count shortcuts changed)."
    if ($NoStart) { return }
    $Why = Start-AndCheck
    if (-not $Why) {
        Write-Host "Done. Discord is open with Phencord in it. Open it with its usual icon from now on." -ForegroundColor Green
        return
    }
    Write-Host $Why -ForegroundColor Yellow
    Write-Host "What happened is in this file, please send it along: $(Write-Report $script:Since $Why)"
} finally {
    Remove-Item -LiteralPath $Tmp -Recurse -Force -ErrorAction SilentlyContinue
}
}
