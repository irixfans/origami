# Installs the .NET SDK and downloads the Windows app's packages for ci/windows.ps1.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:DOTNET_ROOT = "$env:CI_WORK\dotnet"
$env:DOTNET_CLI_TELEMETRY_OPTOUT = '1'
Invoke-WebRequest https://dot.net/v1/dotnet-install.ps1 -UseBasicParsing -OutFile "$env:CI_WORK\dotnet-install.ps1"
& "$env:CI_WORK\dotnet-install.ps1" -Channel 8.0 -InstallDir $env:DOTNET_ROOT
& "$env:DOTNET_ROOT\dotnet.exe" restore apps\windows\Origami.Logic.Tests
if ($LASTEXITCODE) { exit 1 }
& "$env:DOTNET_ROOT\dotnet.exe" restore apps\windows\Origami.App\Origami.App.csproj -p:Platform=x64
exit $LASTEXITCODE
