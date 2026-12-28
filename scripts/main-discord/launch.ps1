# Starts Discord (Phoenix) with Phencord. The Discord shortcuts and the login entry run this through launch.vbs.
# Discord's own files are not changed. If anything fails, Discord opens normally.
#
# Crash guard: every pair of Discord build and phencord.dll starts on probation, and this script stays (hidden) to
# watch it. When Discord crashes, it is opened again at once without the mod, and that pair is not used again. A new
# Discord build or a new phencord.dll gets a new chance by itself.
#
# Discord restarts itself (after an update, or with a shortcut) by opening its own program, without the mod. So this
# script stays as long as Discord is open, and when another Discord follows right after it closed, that one is opened
# again with the mod.
#   launch.ps1 -Reset   forgets everything the guard has learned
# Files next to this script: launch-guard.json (state), launch-guard.log, mod-off.txt (only while the mod is off).
param(
  [switch]$StartInactive,
  [switch]$Reset,
  # The rest is for tests.
  [string]$DiscordRoot = (Join-Path $env:LOCALAPPDATA "Discord"),
  [string]$Dir = (Split-Path -Parent $MyInvocation.MyCommand.Path),
  [string]$HomeDir,
  [int]$WatchNew = 1800,
  [int]$WatchKnown = 180,
  [int]$WatchRestart = 10,
  [switch]$LibraryOnly
)
$ErrorActionPreference = "Continue"
if (-not $HomeDir) { $HomeDir = Join-Path (Split-Path -Parent $Dir) "phencord-home" }
$stateFile = Join-Path $Dir "launch-guard.json"
$noteFile = Join-Path $Dir "mod-off.txt"
$limitNew = 6; $limitGood = 12

# ---------------------------------------------------------------- decisions

# Copies all of $from over $to, after a copy of what it replaces went to $backup. $from is renamed when that is done, so
# it happens once.
function Copy-NextHome([string]$from, [string]$to, [string]$backup) {
  if (-not (Test-Path -LiteralPath $from)) { return $false }
  $from = (Get-Item -LiteralPath $from).FullName
  $files = @(Get-ChildItem -LiteralPath $from -Recurse -File)
  foreach ($f in $files) {
    $name = $f.FullName.Substring($from.Length + 1)
    $target = Join-Path $to $name
    if (Test-Path -LiteralPath $target) {
      $copy = Join-Path $backup $name
      New-Item -ItemType Directory -Force (Split-Path -Parent $copy) | Out-Null
      Copy-Item -LiteralPath $target $copy -Force -ErrorAction Stop
    }
  }
  foreach ($f in $files) {
    $target = Join-Path $to $f.FullName.Substring($from.Length + 1)
    New-Item -ItemType Directory -Force (Split-Path -Parent $target) | Out-Null
    Copy-Item -LiteralPath $f.FullName $target -Force -ErrorAction Stop
  }
  $done = "$from.done"
  if (Test-Path -LiteralPath $done) { Rename-Item -LiteralPath $done ("next-home.done-" + (Get-Date -Format "yyyyMMdd-HHmmss")) }
  Rename-Item -LiteralPath $from $done
  return $true
}

# Sets the plugins and plugin settings named in $patch in the config, and leaves all others as they are. Anything else in
# $patch replaces what the config has under the same name.
function Update-Config([string]$patch, [string]$config, [string]$backup) {
  if (-not (Test-Path -LiteralPath $patch)) { return $false }
  $utf8 = New-Object System.Text.UTF8Encoding $false
  $new = [IO.File]::ReadAllText($patch, $utf8) | ConvertFrom-Json
  $now = [IO.File]::ReadAllText($config, $utf8) | ConvertFrom-Json
  function Set-Member($to, [string]$name, $value) { $to | Add-Member -NotePropertyName $name -NotePropertyValue $value -Force }
  foreach ($p in $new.PSObject.Properties) { if ($p.Name -notin "plugins", "plugin_settings") { Set-Member $now $p.Name $p.Value } }
  foreach ($p in $new.plugins.PSObject.Properties) { Set-Member $now.plugins $p.Name $p.Value }
  foreach ($p in $new.plugin_settings.PSObject.Properties) {
    if ($null -eq $now.plugin_settings.PSObject.Properties[$p.Name]) { Set-Member $now.plugin_settings $p.Name ([pscustomobject]@{}) }
    foreach ($q in $p.Value.PSObject.Properties) { Set-Member $now.plugin_settings.($p.Name) $q.Name $q.Value }
  }
  New-Item -ItemType Directory -Force (Split-Path -Parent $backup) | Out-Null
  Copy-Item -LiteralPath $config $backup -Force -ErrorAction Stop
  [IO.File]::WriteAllText($config, ($now | ConvertTo-Json -Depth 32), $utf8)
  Move-Item -LiteralPath $patch "$patch.done" -Force
  return $true
}

# What an exit code says. -1 is Stop-Process, 1 is Task Manager or taskkill, the two hex codes are a logoff.
function Get-ExitVerdict($code) {
  if ($null -eq $code) { return "lost" }
  switch ("{0:X8}" -f [int]$code) {
    "00000000" { return "quit" }
    "FFFFFFFF" { return "killed" }
    "40010004" { return "killed" }
    "C000013A" { return "killed" }
    "00000001" { return "ended" }
  }
  # Windows' error codes (access violation, abort, breakpoint, ..) and Rust's panic. Any other code may be a normal
  # way to quit, so Discord is then not opened again.
  $hex = "{0:X8}" -f [int]$code
  if ($hex -match '^[C8E]' -or $hex -eq "00000065") { return "crash" }
  return "ended"
}

# How much a run speaks against the mod. $stable: Discord itself noted that this start went well.
function Get-Points([string]$verdict, [double]$seconds, [bool]$stable) {
  if ($verdict -eq "crash") { return 6 }
  if ($stable) { return 0 }
  switch ($verdict) {
    "ended" { return 3 }        # perhaps it hung and was ended by hand
    "lost" { return 3 }         # gone before it could be watched, or nobody watched
    "quit" { if ($seconds -lt 15) { return 2 } }
  }
  return 0
}

function Test-Bad($pair) {
  if (-not $pair) { return $false }
  $limit = if ($pair.good) { $limitGood } else { $limitNew }
  return ([int]$pair.points -ge $limit)
}

# Applies one finished run to the state.
function Add-Result($state, [string]$key, [string]$verdict, [double]$seconds, [bool]$stable) {
  $pair = $state.pairs[$key]
  if (-not $pair) { $pair = @{ points = 0; good = $false } }
  if ($verdict -eq "alive" -or ($seconds -ge $WatchKnown -and $verdict -in "quit", "killed")) {
    $pair.good = $true; $pair.points = 0
  } else {
    $pair.points = [int]$pair.points + (Get-Points $verdict $seconds $stable)
  }
  $pair.last = "{0:yyyy-MM-dd HH:mm:ss} {1} after {2:n0} s" -f (Get-Date), $verdict, $seconds
  $pair.at = [DateTime]::UtcNow.Ticks
  $state.pairs[$key] = $pair
}

# "current", "previous" or "none".
function Select-Dll($state, $currentKey, $previousKey) {
  if ($currentKey -and -not (Test-Bad $state.pairs[$currentKey])) { return "current" }
  if ($previousKey -and $previousKey -ne $currentKey) {
    $p = $state.pairs[$previousKey]
    if ($p -and $p.good -and -not (Test-Bad $p)) { return "previous" }
  }
  return "none"
}

# ---------------------------------------------------------------- files

function Write-Log([string]$text) {
  try {
    $f = Join-Path $Dir "launch-guard.log"
    if ((Test-Path -LiteralPath $f) -and (Get-Item -LiteralPath $f).Length -gt 200KB) { Move-Item -LiteralPath $f "$f.old" -Force }
    [IO.File]::AppendAllText($f, ("{0:yyyy-MM-dd HH:mm:ss} [{1}] {2}`r`n" -f (Get-Date), $PID, $text))
  } catch {}
}

# A missing or damaged file is an empty state.
function Read-State {
  $state = @{ pairs = @{}; trial = $null }
  try {
    if (-not (Test-Path -LiteralPath $stateFile)) { return $state }
    $raw = [IO.File]::ReadAllText($stateFile) | ConvertFrom-Json -ErrorAction Stop
    foreach ($p in @($raw.pairs.PSObject.Properties)) {
      if ($p.Value -isnot [Management.Automation.PSCustomObject]) { continue }
      $state.pairs[$p.Name] = @{ points = [int]$p.Value.points; good = ($p.Value.good -eq $true); last = [string]$p.Value.last; at = [long]$p.Value.at }
    }
    if ($raw.trial -and $raw.trial.key -and $raw.trial.id) {
      $t = $raw.trial
      $state.trial = @{ id = [string]$t.id; key = [string]$t.key; version = [string]$t.version; startMs = [long]$t.startMs; launcher = [int]$t.launcher; logon = [string]$t.logon }
    }
  } catch { Write-Log "state unreadable, starting empty: $_"; $state = @{ pairs = @{}; trial = $null } }
  return $state
}

function Save-State($state) {
  try {
    $keep = @{}
    $state.pairs.GetEnumerator() | Sort-Object { [long]$_.Value.at } -Descending | Select-Object -First 30 | ForEach-Object { $keep[$_.Key] = $_.Value }
    $tmp = "$stateFile.$PID.tmp"
    [IO.File]::WriteAllText($tmp, (@{ pairs = $keep; trial = $state.trial } | ConvertTo-Json -Depth 5))
    Move-Item -LiteralPath $tmp $stateFile -Force -ErrorAction Stop
  } catch { Write-Log "state not saved: $_" }
}

function Get-DllHash([string]$path) {
  try {
    $s = [IO.File]::Open($path, "Open", "Read", "ReadWrite,Delete")
    try { return ([BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($s)) -replace "-", "").Substring(0, 16) } finally { $s.Dispose() }
  } catch { return $null }
}

# The build is named by folder, size and date: hashing its 570 MB would delay every start.
function Get-PairKey($exe, [string]$dllPath) {
  $h = Get-DllHash $dllPath
  if (-not $h) { return $null }
  return "{0}:{1}:{2}|{3}" -f $exe.Directory.Name, $exe.Length, $exe.LastWriteTimeUtc.Ticks, $h
}

function Get-NowMs { [long]([DateTime]::UtcNow - [DateTime]"1970-01-01").TotalMilliseconds }

# Discord writes {"version":..,"started_at":<ms>,"stable":true} about 33 s after a start that went well.
function Test-DiscordStable([string]$version, [long]$startMs) {
  try {
    $b = [IO.File]::ReadAllText((Join-Path $DiscordRoot "phoenix\boot-state")) | ConvertFrom-Json -ErrorAction Stop
    return ($b.stable -eq $true -and $b.version -eq $version -and [long]$b.started_at -ge $startMs - 2000)
  } catch { return $false }
}

# Differs after a restart, a shutdown (also with fast startup) and a logoff.
function Get-LogonId { try { return [string](& "$env:WINDIR\System32\whoami.exe" /logonid 2>$null) } catch { return "" } }

# ---------------------------------------------------------------- Discord

# The build Discord wants to start next; the newest folder may still be a half finished download.
function Find-Phoenix {
  try {
    $toml = [IO.File]::ReadAllText((Join-Path $DiscordRoot "install-state\phoenix.toml"))
    if ($toml -match '(?m)^\s*next\s*=\s*"([0-9.]+)"') {
      $e = Get-Item -LiteralPath (Join-Path $DiscordRoot "phoenix-$($Matches[1])\Discord.exe") -ErrorAction SilentlyContinue
      if ($e) { return $e }
    }
  } catch {}
  return Get-ChildItem (Join-Path $DiscordRoot "phoenix-*\Discord.exe") -ErrorAction SilentlyContinue |
    Sort-Object { $v = [version]"0.0"; [void][version]::TryParse(($_.Directory.Name -replace '^phoenix-', ''), [ref]$v); $v } -Descending | Select-Object -First 1
}

# False once Discord has gone back to its older (Electron) app, which it does itself after a series of crashes.
function Test-WantsPhoenix {
  try {
    $t = [IO.File]::ReadAllText((Join-Path $DiscordRoot "launcher_settings.toml"))
    if ($t -match '(?m)^\s*distribution\s*=\s*"([^"]*)"') { return ($Matches[1] -eq "phoenix") }
  } catch {}
  return $true
}

function Get-RunningDiscord([string]$kind = "*") {
  $root = $DiscordRoot.TrimEnd("\")
  return Get-Process Discord -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -like "$root\phoenix-*\Discord.exe" -or ($kind -eq "*" -and $_.Path -like "$root\app-*\Discord.exe") } | Select-Object -First 1
}

function Wait-Discord([double]$seconds) {
  $until = (Get-Date).AddSeconds($seconds)
  do { if (Get-RunningDiscord) { return $true }; Start-Sleep -Milliseconds 200 } while ((Get-Date) -lt $until)
  return $false
}

function Start-File([string]$path) {
  $a = @{ FilePath = $path; WorkingDirectory = (Split-Path -Parent $path) }
  if ($StartInactive) { $a.ArgumentList = "--start-inactive" }
  try { Start-Process @a -ErrorAction Stop } catch { Write-Log "could not start ${path}: $_" }
}

# Discord without the mod. Its own launcher is the second try.
function Start-Plain($exe) {
  Remove-Item Env:PHENCORD_DISCORD_ARGS -ErrorAction SilentlyContinue
  if ($exe) { Start-File $exe.FullName; if (Wait-Discord 6) { return } }
  Start-File (Join-Path $DiscordRoot "Discord.exe")
}

function Set-Note([string]$text) {
  try {
    if ($text) { [IO.File]::WriteAllText($noteFile, $text) } else { Remove-Item -LiteralPath $noteFile -Force -ErrorAction SilentlyContinue }
  } catch {}
}

# Starts Discord with the mod. Returns the process, "gone" when it ended at once, or $null when it never started.
function Start-Modded($exe, [string]$dll) {
  $env:PHENCORD_HOME = $HomeDir
  # The mod's Restart button runs this script again, once Discord has closed.
  $env:PHENCORD_RELAUNCH = Join-Path $Dir "launch.ps1"
  # What an earlier start left here comes along with such a restart.
  Remove-Item Env:PHENCORD_DISCORD_ARGS -ErrorAction SilentlyContinue
  if ($StartInactive) { $env:PHENCORD_DISCORD_ARGS = "--start-inactive" }
  $log = Join-Path $Dir "launch.log"
  Remove-Item -LiteralPath "$log.out" -Force -ErrorAction SilentlyContinue
  $argv = "run", "--app", "`"$($exe.FullName)`"", "--dylib", "`"$dll`""
  $p = Start-Process (Join-Path $Dir "phencord.exe") -ArgumentList $argv -WindowStyle Hidden -PassThru -RedirectStandardError $log -RedirectStandardOutput "$log.out" -ErrorAction Stop
  $null = $p.Handle
  $until = (Get-Date).AddSeconds(30)
  while ((Get-Date) -lt $until) {
    $ended = $p.HasExited
    $text = ""
    try {
      $s = [IO.File]::Open("$log.out", "Open", "Read", "ReadWrite,Delete")
      try { $text = (New-Object IO.StreamReader $s).ReadToEnd() } finally { $s.Dispose() }
    } catch {}
    if ($text -match 'started .*pid=(\d+)') {
      try {
        $d = [Diagnostics.Process]::GetProcessById([int]$Matches[1])
        $null = $d.Handle   # keeps the exit code readable after the end
        return $d
      } catch { return "gone" }
    }
    if ($ended) { break }
    Start-Sleep -Milliseconds 50
  }
  return $null
}

# ---------------------------------------------------------------- one start at a time

$script:mutex = $null; $script:held = $false
function Enter-Lock([int]$seconds) {
  try {
    if (-not $script:mutex) {
      $script:mutex = New-Object Threading.Mutex($false, ("Local\PhencordLaunch-" + ($Dir.ToLowerInvariant() -replace '[^a-z0-9]', '_')))
    }
    try { $script:held = $script:mutex.WaitOne($seconds * 1000) } catch [Threading.AbandonedMutexException] { $script:held = $true }
  } catch { $script:held = $false }
}
function Exit-Lock { if ($script:held) { try { $script:mutex.ReleaseMutex() } catch {}; $script:held = $false } }

function Test-LauncherAlive($trial) {
  if (-not $trial -or $trial.launcher -eq $PID) { return $false }
  $p = Get-Process -Id $trial.launcher -ErrorAction SilentlyContinue
  return [bool]($p -and $p.ProcessName -match '^(powershell|pwsh)')
}

# Whether a Discord without the mod came up within $seconds after the one with it was closed. It is closed again then.
function Stop-PlainRestart([double]$seconds) {
  $until = (Get-Date).AddSeconds($seconds)
  while (-not (Get-RunningDiscord "phoenix")) {
    if ((Get-Date) -ge $until) { return $false }
    Start-Sleep -Milliseconds 100
  }
  # Another launcher holds the lock until its Discord is there, and is named in the state from then on.
  Enter-Lock 45
  try {
    if (-not $script:held -or (Test-LauncherAlive (Read-State).trial)) { return $false }
    for ($i = 0; $i -lt 50; $i++) {
      $d = Get-RunningDiscord "phoenix"
      if (-not $d) { return $true }
      Stop-Process -Id $d.Id -Force -ErrorAction SilentlyContinue
      Start-Sleep -Milliseconds 100
    }
    Write-Log "Discord restarted without the mod and could not be closed"
    return $false
  } finally { Exit-Lock }
}

# ---------------------------------------------------------------- main

if ($LibraryOnly) { return }
if ($Reset) { Remove-Item -LiteralPath $stateFile, $noteFile -Force -ErrorAction SilentlyContinue; Write-Log "reset"; exit 0 }

$exe = $null; $up = $false   # $up: Discord was open, so closing it is the user's business from then on
try {
  $exe = Find-Phoenix
  if (-not $exe -or -not (Test-WantsPhoenix)) { $up = $true; Start-File (Join-Path $DiscordRoot "Discord.exe"); exit 0 }

  # A Discord that ended just now: its launcher is about to write down how.
  for ($i = 0; $i -lt 25 -and -not (Get-RunningDiscord); $i++) {
    if (-not (Test-LauncherAlive (Read-State).trial)) { break }
    Start-Sleep -Milliseconds 200
  }
  Enter-Lock 45
  if (Get-RunningDiscord) {
    # A second start only asks the open Discord to show its window.
    $up = $true; Exit-Lock
    if (-not $StartInactive) { Start-File $exe.FullName }
    exit 0
  }

  $version = $exe.Directory.Name -replace '^phoenix-', ''
  $logon = Get-LogonId
  $state = Read-State
  if ($state.trial) {
    # Nobody saw the end of the last run: the PC was shut down, or this script was stopped.
    $t = $state.trial
    if ($t.logon -eq $logon) { Add-Result $state $t.key "lost" 0 (Test-DiscordStable $t.version $t.startMs); Write-Log "last run has no result, points=$($state.pairs[$t.key].points)" }
    $state.trial = $null
    Save-State $state
  }

  # Plugins and settings that belong to the new build wait in next-home. They go in together with it.
  try { if (Copy-NextHome (Join-Path $Dir "next-home") $HomeDir (Join-Path $Dir "previous-home")) { Write-Log "took over the new plugins" } }
  catch { Write-Log "new plugins not taken over: $_" }
  try { if (Update-Config (Join-Path $Dir "next-config.json") (Join-Path $HomeDir "config.json") (Join-Path $Dir "previous-home\config.json")) { Write-Log "took over the new settings" } }
  catch { Write-Log "new settings not taken over: $_" }

  # A new build waits here until Discord is closed; the old one is kept as phencord.previous.dll, unless it was bad.
  $dll = Join-Path $Dir "phencord.dll"; $next = Join-Path $Dir "phencord.next.dll"; $prev = Join-Path $Dir "phencord.previous.dll"
  if (Test-Path -LiteralPath $next) {
    try {
      $k = Get-PairKey $exe $dll
      if ($k -and -not (Test-Bad $state.pairs[$k])) { Copy-Item -LiteralPath $dll $prev -Force -ErrorAction Stop }
      Move-Item -LiteralPath $next $dll -Force -ErrorAction Stop
    } catch { Write-Log "new dll not taken over: $_" }
  }

  $currentKey = Get-PairKey $exe $dll
  $choice = Select-Dll $state $currentKey (Get-PairKey $exe $prev)
  if ($choice -eq "none") {
    $last = if ($currentKey) { $state.pairs[$currentKey].last } else { "phencord.dll is missing or unreadable" }
    Write-Log "mod off for Discord ${version}: $last"
    Set-Note "Discord $version was started without Phencord, because it did not run well with it.`r`nLast result: $last`r`n`r`nIt is tried again by itself after an update of Discord or of phencord.dll.`r`nTo try again now: close Discord, run launch.ps1 -Reset, start Discord.`r`n"
    Start-Plain $exe
    $up = $true
    exit 0
  }
  $useDll = $dll; $key = $currentKey
  if ($choice -eq "previous") {
    $useDll = $prev; $key = Get-PairKey $exe $prev
    Write-Log "phencord.dll is marked bad, using phencord.previous.dll"
    Set-Note "phencord.dll did not run well with Discord $version ($($state.pairs[$currentKey].last)).`r`nphencord.previous.dll is used until there is a new phencord.dll.`r`n"
  } else { Set-Note "" }

  $id = [guid]::NewGuid().ToString(); $startMs = Get-NowMs; $clock = [Diagnostics.Stopwatch]::StartNew()
  $state.trial = @{ id = $id; key = $key; version = $version; startMs = $startMs; launcher = $PID; logon = $logon }
  Save-State $state
  $watch = if ($state.pairs[$key] -and $state.pairs[$key].good) { $WatchKnown } else { $WatchNew }

  $d = $null
  try { $d = Start-Modded $exe $useDll } catch { Write-Log "phencord.exe failed: $_" }
  if ($null -eq $d) {
    # The mod never got into Discord, which says nothing about it.
    $state.trial = $null; Save-State $state
    Write-Log "Discord did not start through phencord.exe"
    if (-not (Get-RunningDiscord)) { Start-Plain $exe }
    $up = $true
    exit 0
  }

  $verdict = "lost"; $detail = "no exit code"
  if ($d -isnot [string]) {
    $up = $true
    Exit-Lock
    if (-not $d.WaitForExit($watch * 1000)) { $verdict = "alive"; $detail = "still running" }
    else {
      $code = $null; try { $code = $d.ExitCode } catch {}
      $verdict = Get-ExitVerdict $code
      if ($null -ne $code) { $detail = "exit code 0x{0:X8}" -f $code }
    }
  }
  $seconds = $clock.Elapsed.TotalSeconds

  # First Discord, then the bookkeeping. If Discord opened itself again already, that one stays.
  $reopened = $false
  if ($verdict -in "crash", "lost") {
    $up = $false
    if (-not (Wait-Discord 2)) { Start-Plain $exe; $reopened = $true }
    $up = $true
  }
  if (-not $script:held) { Enter-Lock 20 }
  $state = Read-State
  if ($state.trial -and $state.trial.id -eq $id) {
    $state.trial = $null
    Add-Result $state $key $verdict $seconds (Test-DiscordStable $version $startMs)
    Save-State $state
  }
  $pair = $state.pairs[$key]
  Write-Log ("Discord {0}: {1} after {2:n0} s ({3}), good={4} points={5} bad={6}{7}" -f $version, $verdict, $seconds, $detail, $pair.good, $pair.points, (Test-Bad $pair), $(if ($reopened) { ", opened again without the mod" }))
  Exit-Lock

  if ($verdict -eq "alive") {
    $d.WaitForExit()
    $code = $null; try { $code = $d.ExitCode } catch {}
    $verdict = Get-ExitVerdict $code
  }
  # Not after a crash: that Discord is meant to be without the mod.
  if ($verdict -eq "quit" -and -not (Test-Bad $pair) -and (Stop-PlainRestart $WatchRestart)) {
    Write-Log "Discord restarted itself, opening it again with the mod"
    $up = $false
    $again = "-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", "`"$PSCommandPath`""
    Start-Process (Join-Path $PSHOME "powershell.exe") -ArgumentList $again -WindowStyle Hidden -ErrorAction Stop
    $up = $true
  }
} catch {
  Write-Log "launcher error: $_"
} finally {
  # Whatever went wrong above, Discord opens.
  if (-not $up -and -not (Get-RunningDiscord)) { Start-Plain $exe }
  Exit-Lock
}
