# Install as real Windows accounts whose names are not plain English: one starts fresh, one updates
# the last published release. Runs account-try.ps1 as each; needs an administrator.
param(
    [Parameter(Mandatory)][string]$Setup,
    [Parameter(Mandatory)][string]$Previous
)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new()
$root = 'C:\origami-accounts'
New-Item -ItemType Directory -Force $root | Out-Null
icacls $root /grant '*S-1-5-32-545:(OI)(CI)M' | Out-Null
Copy-Item "$PSScriptRoot\account-try.ps1" $root
Copy-Item -LiteralPath $Setup "$root\new-setup.exe"
Copy-Item -LiteralPath $Previous "$root\previous-setup.exe"

$tries = foreach ($case in @{ user = 'Renée'; update = $false }, @{ user = '山田太郎'; update = $true }) {
    $bytes = [byte[]]::new(18)
    [Security.Cryptography.RandomNumberGenerator]::Fill($bytes)
    $password = ConvertTo-SecureString ('Aa1!' + [Convert]::ToBase64String($bytes)) -AsPlainText -Force
    New-LocalUser -Name $case.user -Password $password | Out-Null
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $case.user
    $a = @('-NoProfile', '-File', "$root\account-try.ps1")
    if ($case.update) { $a += '-Update' }
    $out = "$root\$($case.user)"
    $p = Start-Process pwsh -Credential ([pscredential]::new("$env:COMPUTERNAME\$($case.user)", $password)) -LoadUserProfile `
        -WorkingDirectory $root -ArgumentList $a -RedirectStandardOutput "$out.out" -RedirectStandardError "$out.err" -PassThru
    $null = $p.Handle
    @{ user = $case.user; process = $p; out = $out }
}
$failed = @()
$end = (Get-Date).AddMinutes(9)
foreach ($t in $tries) {
    $left = [int][Math]::Max(1, ($end - (Get-Date)).TotalMilliseconds)
    $done = $t.process.WaitForExit($left)
    if (-not $done) { $t.process.Kill($true) }
    "===== $($t.user)"
    Get-Content -Encoding utf8 "$($t.out).out", "$($t.out).err"
    # The last line, so a script that ended early does not pass.
    if (-not $done -or $t.process.ExitCode -ne 0 -or -not (Select-String -Quiet -LiteralPath "$($t.out).out" -Pattern '^account checks passed$')) { $failed += $t.user }
}
if ($failed) { throw "failed as: $($failed -join ', ')" }
