param(
    [string]$Destination,
    [switch]$Yes,
    [switch]$Start,
    [switch]$NoStart
)
$ErrorActionPreference = 'Stop'

if ($Start -and $NoStart) {
    throw "Cannot specify both -Start and -NoStart."
}

if (!$Destination) { $Destination = Join-Path $env:LOCALAPPDATA "Programs/Kith-Server" }

$serviceWasRunning = $false
$stoppedStandalone = $false
$firstInstall = $true

if (Test-Path -LiteralPath $Destination) {
    if (-not (Test-Path -LiteralPath (Join-Path $Destination "kithd.exe"))) {
        throw "Choose a different directory: $Destination already exists and does not look like a Kith installation."
    }
    $firstInstall = $false
}

$canPrompt = $false
if (-not $Yes -and [Environment]::UserInteractive) {
    try {
        $canPrompt = -not [Console]::IsInputRedirected
    } catch {
        $canPrompt = $false
    }
}

if ($canPrompt) {
    $modeLabel = if ($firstInstall) { "new installation" } else { "upgrade" }
    Write-Host ""
    Write-Host "Welcome to Kith Server installer ($modeLabel)"
    Write-Host "  Source: $PSScriptRoot"
    Write-Host "  Target: $Destination"
    Write-Host ""
    $answer = Read-Host "Proceed with installation? [y/N]"
    if ($answer -notmatch '^(?i:y|yes)$') {
        Write-Host "Installation cancelled."
        exit 0
    }
}

if (Test-Path -LiteralPath $Destination) {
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

$kithBin = Join-Path $Destination "kith.exe"
$shouldInstallService = $false
if ($serviceWasRunning) {
    try {
        & $kithBin service start *> $null
        if ($LASTEXITCODE -eq 0) {
            Write-Output "Restarted the Kith user service."
        } else {
            Write-Warning "Could not restart the Kith user service automatically; run: kith service restart"
        }
    } catch {
        Write-Warning "Could not restart the Kith user service automatically; run: kith service restart"
    }
} elseif ($Start) {
    $shouldInstallService = $true
} elseif ($NoStart) {
    Write-Output "To install and start the Kith user service later, run: kith service install --enable --now"
} elseif ($stoppedStandalone) {
    Write-Output "Stopped the previous kithd process before replacing files. Start kithd when ready (or run: kith service install --enable --now)."
} elseif ($firstInstall) {
    if ($canPrompt) {
        $startAnswer = Read-Host "Install and start the Kith background service now? [Y/n]"
        if ([string]::IsNullOrWhiteSpace($startAnswer) -or $startAnswer -match '^(?i:y|yes)$') {
            $shouldInstallService = $true
        } else {
            Write-Output "Start it later with: kith service install --enable --now"
        }
    } else {
        Write-Output "To install and start the Kith user service, run: kith service install --enable --now"
    }
}

if ($shouldInstallService) {
    try {
        & $kithBin service install --enable --now
        if ($LASTEXITCODE -eq 0) {
            Write-Output "Installed and started the Kith user service."
        } else {
            Write-Warning "Could not install/start the Kith user service automatically; run: kith service install --enable --now"
        }
    } catch {
        Write-Warning "Could not install/start the Kith user service automatically; run: kith service install --enable --now"
    }
}
