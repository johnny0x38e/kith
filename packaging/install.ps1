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

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
$entries = @()
if ($userPath) {
    $entries = @($userPath -split ';' | Where-Object { $_ })
}
$normalizedDest = $Destination.TrimEnd('\')
$alreadyInPath = $entries | Where-Object { $_.TrimEnd('\') -ieq $normalizedDest }
if (!$alreadyInPath) {
    $newPath = (@($entries + $Destination) -join ';')
    [Environment]::SetEnvironmentVariable("Path", $newPath, "User")
    $env:Path = "$env:Path;$Destination"
    Write-Output "Added $Destination to the user PATH (open a new terminal to use kith and kithd)."
}

Write-Output "Installed Kith Server in $Destination"
Write-Output "Uninstall: $Destination\uninstall.ps1"
