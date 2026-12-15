param([string]$Destination)
$ErrorActionPreference = 'Stop'
if (!$Destination) { $Destination = Join-Path $env:LOCALAPPDATA "Programs/Kith-Server" }
if (Test-Path -LiteralPath $Destination) {
    if (-not (Test-Path -LiteralPath (Join-Path $Destination "kithd.exe"))) {
        throw "Choose a different directory: $Destination already exists and does not look like a Kith installation."
    }
    Remove-Item -LiteralPath $Destination -Recurse -Force
}
New-Item -ItemType Directory -Path $Destination -Force | Out-Null
Copy-Item -Path "$PSScriptRoot/*" -Destination $Destination -Recurse -Force
Write-Output "Installed Kith Server in $Destination"
