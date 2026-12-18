param([string]$Destination)
$ErrorActionPreference = 'Stop'
if (!$Destination) { $Destination = Join-Path $env:LOCALAPPDATA "Programs/Kith-Server" }

$serviceWasRunning = $false
$stoppedStandalone = $false

if (Test-Path -LiteralPath $Destination) {
    if (-not (Test-Path -LiteralPath (Join-Path $Destination "kithd.exe"))) {
        throw "Choose a different directory: $Destination already exists and does not look like a Kith installation."
    }

    $oldKith = Join-Path $Destination "kith.exe"
    if (Test-Path -LiteralPath $oldKith) {
        try {
            & $oldKith service status *> $null
            if ($LASTEXITCODE -eq 0) {
                $serviceWasRunning = $true
                & $oldKith service stop *> $null
            }
        } catch {
        }
    }

    $targetKithd = [System.IO.Path]::GetFullPath((Join-Path $Destination "kithd.exe"))
    $running = @(Get-Process -Name kithd -ErrorAction SilentlyContinue | Where-Object {
        try { $_.Path -and ([System.IO.Path]::GetFullPath($_.Path) -ieq $targetKithd) } catch { $false }
    })
    if ($running.Count -gt 0) {
        foreach ($proc in $running) {
            Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        }
        try {
            Wait-Process -Id ($running | ForEach-Object { $_.Id }) -Timeout 5 -ErrorAction SilentlyContinue
        } catch {
        }
        if (-not $serviceWasRunning) {
            $stoppedStandalone = $true
        }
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
if ($serviceWasRunning) {
    try {
        & (Join-Path $Destination "kith.exe") service start *> $null
        if ($LASTEXITCODE -eq 0) {
            Write-Output "Restarted the Kith user service."
        } else {
            Write-Warning "Could not restart the Kith user service automatically; run: kith service restart"
        }
    } catch {
        Write-Warning "Could not restart the Kith user service automatically; run: kith service restart"
    }
} elseif ($stoppedStandalone) {
    Write-Output "Stopped the previous kithd process before replacing files. Start kithd when ready."
}
