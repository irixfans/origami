# What accounts-test.ps1 runs as each account: install, then make, start and stop machines in the default folder.
param([switch]$Update)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = $OutputEncoding = [Text.UTF8Encoding]::new()
$root = $PSScriptRoot
# The process starts with the runner's own environment, so build this account's from its profile.
$env:USERPROFILE = [Environment]::GetFolderPath('UserProfile')
$env:USERNAME = [Environment]::UserName
$env:LOCALAPPDATA = "$env:USERPROFILE\AppData\Local"
$env:APPDATA = "$env:USERPROFILE\AppData\Roaming"
$env:TEMP = $env:TMP = "$env:LOCALAPPDATA\Temp"
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
$dir = "$env:LOCALAPPDATA\Programs\Origami"
$cli = "$dir\bin\origami.exe"
$library = "$env:LOCALAPPDATA\Origami\Machines"
$presets = 'octane2-vpro', 'o2', 'indy'

function Check([bool]$ok, [string]$what) {
    if (-not $ok) {
        Get-ChildItem "$library\*\logs\*" -ErrorAction SilentlyContinue | ForEach-Object { "--- $_"; Get-Content -LiteralPath $_ -Tail 15 } | Out-Host
        throw "FAILED: $what"
    }
    "ok: $what"
}
function Install([string]$exe, [string]$what) {
    $log = "$env:TEMP\$([IO.Path]::GetFileNameWithoutExtension($exe)).log"
    $p = Start-Process $exe -ArgumentList '/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=`"$log`"" -PassThru
    $null = $p.Handle
    if (-not $p.WaitForExit(180000)) { $p.Kill($true) }
    if ($p.ExitCode -ne 0) { Get-Content -LiteralPath $log -Tail 30 }
    Check ($p.ExitCode -eq 0 -and (Test-Path -LiteralPath $cli)) "installed $what into $dir"
    $version = @(& $cli --version)
    $version
    Check ($LASTEXITCODE -eq 0 -and -not ($version -match 'not found')) "$what finds all its parts"
}
function Create {
    foreach ($preset in $presets) {
        $m = "$library\$preset"
        for ($i = 1; $i -le 3; $i++) {
            & $cli create $m --preset $preset
            if ($LASTEXITCODE -eq 0) { break }
            Remove-Item -Recurse -Force -LiteralPath $m -ErrorAction SilentlyContinue
            Start-Sleep (5 * $i)
        }
        Check ($LASTEXITCODE -eq 0) "created $preset"
    }
}
# Start the machines together, and see them all still running a moment later.
function Cycle([string]$what) {
    $all = $presets | ForEach-Object { "$library\$_" }
    foreach ($m in $all) {
        & $cli run -d -m $m
        Check ($LASTEXITCODE -eq 0) "started $(Split-Path -Leaf $m) $what"
    }
    Start-Sleep 10
    $running = @(& $cli ps --json | ConvertFrom-Json | Where-Object state -eq 'running' | ForEach-Object dir)
    foreach ($m in $all) {
        Check ($running -contains $m) "$m is still running $what"
        & $cli stop -m $m
        Check ($LASTEXITCODE -eq 0) "stopped $(Split-Path -Leaf $m) $what"
    }
    for ($i = 0; $i -lt 30 -and (& $cli ps --json | ConvertFrom-Json); $i++) { Start-Sleep 1 }
}

"running as $([Security.Principal.WindowsIdentity]::GetCurrent().Name)"
if ($Update) {
    # A fault of its own must not block the release that fixes it, so then the new one makes them.
    $made = $true
    try {
        Install "$root\previous-setup.exe" 'the previous release'
        Create
        Cycle 'with the previous release'
    } catch {
        "::warning::the last release could not make and run the machines, so the update was not tested: $_"
        $made = $false
        Get-Process origami, qemu-system-* -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
        Start-Sleep 2
        Remove-Item -Recurse -Force -LiteralPath $library -ErrorAction SilentlyContinue
    }
    Install "$root\new-setup.exe" 'the update'
    if (-not $made) { Create }
    Cycle 'after the update'
} else {
    Install "$root\new-setup.exe" 'the app'
    Create
    Cycle 'after a fresh install'
}
foreach ($preset in $presets) {
    & $cli drive create -m "$library\$preset" 4096
    Check ($LASTEXITCODE -eq 0) "added a disk to $preset"
}
Cycle 'with a disk added'
'account checks passed'
