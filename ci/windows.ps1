# Builds the Windows app on the fake engine and runs its tests and self-test. It needs a desktop session.
# ci/windows-libs.sh built the Rust parts.
$ErrorActionPreference = 'Stop'
$env:DOTNET_ROOT = "$env:CI_WORK\dotnet"
$env:PATH = "$env:DOTNET_ROOT;$env:PATH"
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
$libs = "$env:CI_IN\windows-libs"
Copy-Item -Recurse -Force "$libs\native-out", "$libs\Generated", "$libs\stills" apps\windows\Origami.App
if (Test-Path "$libs\origami.exe") {
  & "$libs\origami.exe" --version
  if ($LASTEXITCODE) { throw 'the runner with iris does not start' }
}
Set-Location apps\windows
# Keys, pointer modes, settings and the fake core.
dotnet run -c Release --project Origami.Logic.Tests
if ($LASTEXITCODE) { throw 'the logic tests failed' }
dotnet build Origami.App\Origami.App.csproj -c Release -p:Platform=x64
if ($LASTEXITCODE) { throw 'the app did not build' }

$out = "$env:CI_WORK\selftest"
$env:ORIGAMI_FIXTURES = (Resolve-Path ..\..\tests\fixtures\machines).Path
New-Item -ItemType Directory -Force $out | Out-Null
$exe = Get-ChildItem -Recurse -Filter Origami.exe Origami.App\bin | Select-Object -First 1
"exe: $($exe.FullName)"
$p = Start-Process -FilePath $exe.FullName -ArgumentList "--selftest","`"$out\selftest.json`"","--settings","`"$out\settings.json`"","--library","`"$out\library`"","--seed-fake","--force-fallback","--expect-renderer","`"d3d12 copy fallback`"" `
     -WorkingDirectory $exe.DirectoryName -PassThru
try {
  $null = $p.Handle
  $deadline = (Get-Date).AddSeconds(90)
  while (-not (Test-Path "$out\ready.txt") -and -not $p.HasExited -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
  if (Test-Path "$out\ready.txt") {
    Add-Type -AssemblyName System.Windows.Forms,System.Drawing
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width,$b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location,[System.Drawing.Point]::Empty,$b.Size)
    $bmp.Save("$out\desktop.png")
    "screenshot $($b.Width)x$($b.Height)"
    # The desktop grab can miss DirectComposition content on a VM session; PrintWindow with
    # PW_RENDERFULLCONTENT asks the compositor for the window itself.
    Add-Type -TypeDefinition 'using System;using System.Runtime.InteropServices;public class PW{[DllImport("user32.dll")]public static extern bool PrintWindow(IntPtr h,IntPtr dc,uint f);[DllImport("user32.dll")]public static extern bool GetWindowRect(IntPtr h,out RECT r);public struct RECT{public int L,T,R,B;}}'
    $p.Refresh()
    $r = New-Object PW+RECT
    [void][PW]::GetWindowRect($p.MainWindowHandle,[ref]$r)
    $wb = New-Object System.Drawing.Bitmap ($r.R-$r.L),($r.B-$r.T)
    $wg = [System.Drawing.Graphics]::FromImage($wb)
    $dc = $wg.GetHdc()
    $ok = [PW]::PrintWindow($p.MainWindowHandle,$dc,2)
    $wg.ReleaseHdc($dc)
    $wb.Save("$out\window.png")
    "printwindow ok=$ok $($wb.Width)x$($wb.Height)"
  } else { "no ready marker" }
  New-Item -ItemType File "$out\done.txt" -Force | Out-Null
  if (Test-Path "$out\app.log") { "--- app.log"; Get-Content "$out\app.log" -Tail 40 }
  if (-not $p.WaitForExit(580000)) { "self-test did not exit"; $p.Kill(); $code = 99 } else { $code = $p.ExitCode }
  if (Test-Path "$out\selftest.json") { Get-Content "$out\selftest.json" } else { "no selftest.json written"; if (Test-Path "$out\selftest.json.partial") { Get-Content "$out\selftest.json.partial" } }
  "exit code: $code"
} finally {
  Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
  # Without the seeded machines' disks, which are about 10 GB.
  robocopy $out $env:CI_REPORTS /E /XD drives /R:2 /W:1 /NFL /NDL /NJH /NJS | Out-Null
}
& ci\selftest-verdict.ps1 -Out $out -ExitCode $code
exit $LASTEXITCODE
