# Update an install while its machines are running: the installer has to wait for them.
# -Old is the older build (build.ps1 -Version ... -Stale). Presses the wizard's buttons, so it needs a desktop.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Old,
    [Parameter(Mandatory)][string]$Work
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$AE = [System.Windows.Automation.AutomationElement]
Add-Type -Namespace Win -Name User -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
'@
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Origami'
$cli = "$dir\bin\origami.exe"
$uninstKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{1EC46053-31E6-486A-8AE3-C2DE12CE825F}_is1'
$oldVer = [IO.Path]::GetFileName($Old) -replace '^origami-(.+)-windows-.*$', '$1'
$newVer = [IO.Path]::GetFileName($Setup) -replace '^origami-(.+)-windows-.*$', '$1'
# Indy runs on Iris, inside an origami.exe rather than a QEMU.
# The box has to spell a non-English name as the user does.
$names = 'Octane two', 'o2 é 山', 'Indy'
$presets = 'octane2-vpro', 'o2', 'indy'
New-Item -ItemType Directory -Force $Work | Out-Null

function Check([bool]$ok, [string]$what) {
    if (-not $ok) { throw "FAILED: $what" }
    "ok: $what"
}
function Emulators { @(Get-Process qemu-system-* -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" }).Count }
function Check-Untouched([string]$when) {
    Check (@(Get-Process -Id $script:alive -ErrorAction SilentlyContinue).Count -eq $script:alive.Count) "every machine is still running $when"
    Check ((Test-Path "$dir\app\stale-from-older.txt") -and (Get-ItemProperty $uninstKey).DisplayVersion -eq $oldVer) "nothing was replaced $when"
}
function Start-Setup([string]$tag, [string[]]$more = @()) {
    $a = @('/CURRENTUSER', '/NORESTART', "/LOG=$Work\$tag.log") + $more
    $p = Start-Process $Setup -ArgumentList $a -PassThru
    $null = $p.Handle
    $p
}
# Everything in the installer's windows.
# BM_CLICK, posted so a button that opens a box does not hold us; UI Automation's Invoke does nothing here.
function Click($b) {
    [void][Win.User]::SetForegroundWindow([IntPtr]$b.Current.NativeWindowHandle)
    [void][Win.User]::PostMessage([IntPtr]$b.Current.NativeWindowHandle, 0xF5, [IntPtr]::Zero, [IntPtr]::Zero)
}
function Elements {
    $pids = @(Get-Process origami-*setup* -ErrorAction SilentlyContinue | ForEach-Object Id)
    $all = [System.Windows.Automation.Condition]::TrueCondition
    foreach ($w in $AE::RootElement.FindAll('Children', $all)) {
        if ($pids -notcontains $w.Current.ProcessId) { continue }
        $w
        $w.FindAll('Descendants', $all)
    }
}
function Texts { @(try { Elements | ForEach-Object { $_.Current.Name } | Where-Object { $_ } } catch { }) }
function Button([string]$name) {
    try {
        Elements | Where-Object { $_.Current.Name -match $name -and $_.Current.IsEnabled } | Select-Object -First 1
    } catch { }
}
function Press([string]$name) {
    for ($i = 0; $i -lt 60; $i++) {
        $b = Button $name
        if ($b) { Click $b; Start-Sleep 2; return }
        Start-Sleep 1
    }
    throw "no button $name in: $((Texts) -join ' | ')"
}
# Click through the wizard until the message naming the machines is up, and return it.
function Reach-Box {
    for ($i = 0; $i -lt 60; $i++) {
        $said = Texts | Where-Object { $_ -match '^Power off ' } | Select-Object -First 1
        if ($said -and (Button '^Retry$')) { return $said }
        $b = Button '^&?(Next( >)?|Install)$'
        if ($b) { Click $b }
        Start-Sleep 2
    }
    throw "no message asking to power off: $((Texts) -join ' | ')"
}
function Cancel-Setup($p) {
    # The box's Cancel is the one beside Retry; the wizard behind it has its own.
    $row = (Button '^Retry$').Current.BoundingRectangle.Y
    Click (Elements | Where-Object { $_.Current.Name -eq 'Cancel' -and $_.Current.BoundingRectangle.Y -eq $row } | Select-Object -First 1)
    Start-Sleep 2
    # The wizard then says it cannot continue; its own Cancel closes it.
    Press '^Cancel$'
    Check ($p.WaitForExit(30000)) 'setup closed'
    Check ($p.ExitCode -ne 0) "setup returned $($p.ExitCode)"
}

# A silent first install has no folder to look in, and must not run what sits at a drive's root.
$planted = @(@($env:SystemDrive, (Split-Path $Work -Qualifier)) | Sort-Object -Unique | ForEach-Object { "$_\bin\origami.exe" })
Set-Content "$Work\planted.cs" 'class P { static void Main() { System.IO.File.WriteAllText(System.Reflection.Assembly.GetExecutingAssembly().Location + ".ran", ""); } }'
foreach ($x in $planted) {
    New-Item -ItemType Directory -Force (Split-Path $x) | Out-Null
    & "$env:windir\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo "/out:$x" "$Work\planted.cs"
    Check ($LASTEXITCODE -eq 0) "planted $x"
}

$app = $null
try {
    $p = Start-Setup first '/VERYSILENT', '/SUPPRESSMSGBOXES'
    Check ($p.WaitForExit(300000) -and $p.ExitCode -eq 0) 'the silent first install finished'
    foreach ($x in $planted) { Check (-not (Test-Path "$x.ran")) "$x was not run" }
    Start-Process "$dir\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
    for ($i = 0; $i -lt 60 -and (Test-Path $dir); $i++) { Start-Sleep 1 }

    $p = Start-Process $Old -ArgumentList '/CURRENTUSER', '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', "/LOG=$Work\old.log" -Wait -PassThru
    Check ($p.ExitCode -eq 0) 'the older build installed'
    for ($i = 0; $i -lt $names.Count; $i++) {
        $m = Join-Path $Work "machines\$($names[$i])"
        & $cli create $m --preset $presets[$i] | Out-Host
        & $cli run -d -m $m | Out-Host
        Check ($LASTEXITCODE -eq 0) "$($names[$i]) started"
    }
    Start-Sleep 10
    $iris = @(& $cli ps --json | ConvertFrom-Json | Where-Object engine -eq 'iris')
    Check ($iris.Count -eq 1 -and (Emulators) -eq 2) 'two QEMU machines and an Iris one are up'
    $script:alive = @(Get-Process qemu-system-* | Where-Object { $_.Path -like "$dir\*" } | ForEach-Object Id) + $iris[0].pid
    Check-Untouched 'before setup'

    function Try-Silent {
        # No /SUPPRESSMSGBOXES: a box would leave setup waiting.
        $p = Start-Setup silent '/VERYSILENT'
        $done = $p.WaitForExit(90000)
        if (-not $done) { "on screen: $((Texts) -join ' | ')"; $p.Kill($true) }
        Check $done 'the silent install ended with nobody to press anything'
        "exit $($p.ExitCode); machines alive: $(@(Get-Process -Id $script:alive -ErrorAction SilentlyContinue).Count) of $($script:alive.Count)"
        Check ($p.ExitCode -ne 0) "the silent install failed (exit $($p.ExitCode))"
        Check-Untouched 'after the silent install'
    }

    '== silent'
    Try-Silent

    '== silent, with no record of where Origami is'
    # Setup then finds the machines only after it has started installing.
    reg.exe export ($uninstKey -replace '^HKCU:', 'HKCU') "$Work\uninstall.reg" /y | Out-Null
    Remove-Item $uninstKey
    $p = Start-Setup unrecorded '/VERYSILENT'
    $done = $p.WaitForExit(90000)
    if (-not $done) { "on screen: $((Texts) -join ' | ')"; $p.Kill($true) }
    reg.exe import "$Work\uninstall.reg" 2>&1 | Out-Null
    Check $done 'it ended with nobody to press anything'
    Check ($p.ExitCode -ne 0) "it failed (exit $($p.ExitCode))"
    Check-Untouched 'after it'

    '== Retry with the machines still running, then Cancel'
    $app = Start-Process "$dir\app\Origami.exe" -WorkingDirectory "$dir\app" -PassThru
    Start-Sleep 10
    $p = Start-Setup cancel
    $said = Reach-Box
    "box: $said"
    foreach ($n in $names) { Check ($said.Contains($n)) "the box names $n" }
    Check ($said -match '^Power off these machines before you update: .*\.$') 'the box says what to do'
    Start-Sleep 10
    Check-Untouched 'while the box is up'
    Check (-not $app.HasExited) 'the app is still open while the box is up'
    Press '^Retry$'
    $null = Reach-Box
    Check-Untouched 'after Retry'
    Cancel-Setup $p
    Check-Untouched 'after Cancel'
    Check (-not $app.HasExited) 'the app is still open after Cancel'

    '== no names to give'
    # A running program can be renamed where it is, not moved to another drive.
    Rename-Item $cli origami.away
    try {
        $p = Start-Setup unnamed
        $said = Reach-Box
        "box: $said"
        Check ($said -eq 'Power off your machines before you update.') 'the box asks without names'
        Cancel-Setup $p
    } finally { Rename-Item "$dir\bin\origami.away" origami.exe }
    Check-Untouched 'after the unnamed box'

    '== Iris alone'
    foreach ($n in $names[0, 1]) { & $cli stop -m (Join-Path $Work "machines\$n") | Out-Host }
    for ($i = 0; $i -lt 60 -and (Emulators) -gt 0; $i++) { Start-Sleep 1 }
    Check ((Emulators) -eq 0) 'both QEMU machines are off'
    $script:alive = @($iris[0].pid)
    Try-Silent

    '== Retry after powering off'
    $p = Start-Setup retry
    $said = Reach-Box
    "box: $said"
    Check ($said -eq 'Power off these machines before you update: Indy.') 'the box names only the Iris machine'
    Check-Untouched 'while the box is up'
    & $cli stop -m (Join-Path $Work 'machines\Indy') | Out-Host
    for ($i = 0; $i -lt 60 -and (Get-Process -Id $iris[0].pid -ErrorAction SilentlyContinue); $i++) { Start-Sleep 1 }
    Check (-not (Get-Process -Id $iris[0].pid -ErrorAction SilentlyContinue)) 'the Iris machine is off'
    Check (-not $app.HasExited) 'the app is still open, with no machine running'
    Press '^Retry$'
    for ($i = 0; $i -lt 150 -and -not $p.HasExited; $i++) {
        $b = Button '^&?(Next( >)?|Install|Finish)$'
        if ($b) { Click $b }
        Start-Sleep 2
    }
    Check ($p.HasExited -and $p.ExitCode -eq 0) 'setup finished'
    Check (-not (Test-Path "$dir\app\stale-from-older.txt") -and (Get-ItemProperty $uninstKey).DisplayVersion -eq $newVer) "the update to $newVer is in place"
} finally {
    Remove-Item ($planted + ($planted | ForEach-Object { "$_.ran" })) -ErrorAction SilentlyContinue
    Get-Process qemu-system-*, Origami, origami -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$dir\*" } | Stop-Process -Force
    Start-Sleep 3
    if (Test-Path "$dir\unins000.exe") {
        Start-Process "$dir\unins000.exe" -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART' -Wait
        for ($i = 0; $i -lt 60 -and (Test-Path $dir); $i++) { Start-Sleep 1 }
    }
}
'running-machine checks passed'
