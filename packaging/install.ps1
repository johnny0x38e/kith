param([string]$Destination)
$ErrorActionPreference = 'Stop'
$Edition = if (Test-Path "$PSScriptRoot/kith-desktop.exe") { 'Desktop' } else { 'Server' }
if (!$Destination) { $Destination = Join-Path $env:LOCALAPPDATA "Programs/Kith-$Edition" }
if (Test-Path -LiteralPath $Destination) { throw "Choose a new directory. $Destination already exists." }
New-Item -ItemType Directory -Path $Destination | Out-Null
Copy-Item -Path "$PSScriptRoot/*" -Destination $Destination -Recurse
Write-Output "Installed Kith $Edition in $Destination"
