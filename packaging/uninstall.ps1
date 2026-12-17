param([switch]$Purge)
$ErrorActionPreference = 'Stop'

$dest = Split-Path -Parent $MyInvocation.MyCommand.Path
if (($dest -eq [System.IO.Path]::GetPathRoot($dest)) -or
    !(Test-Path -LiteralPath (Join-Path $dest "kith.exe")) -or
    !(Test-Path -LiteralPath (Join-Path $dest "kithd.exe"))) {
    throw "Refusing to remove $dest`: it does not look like a Kith Server installation."
}

$kith = Join-Path $dest "kith.exe"
try {
    & $kith service uninstall *> $null
} catch {
}

if ($env:KITH_HOME) {
    $dataDir = $env:KITH_HOME
} elseif ($env:USERPROFILE) {
    $dataDir = Join-Path $env:USERPROFILE ".kith"
} else {
    $dataDir = $null
}

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath) {
    $normalizedDest = $dest.TrimEnd('\')
    $entries = @($userPath -split ';' | Where-Object { $_ -and $_.TrimEnd('\') -ine $normalizedDest })
    [Environment]::SetEnvironmentVariable("Path", ($entries -join ';'), "User")
}

Set-Location ([System.IO.Path]::GetTempPath())
Remove-Item -LiteralPath $dest -Recurse -Force
Write-Output "Removed $dest"

if ($Purge) {
    if (!$dataDir -or $dataDir -eq [System.IO.Path]::GetPathRoot($dataDir) -or $dataDir -eq $env:USERPROFILE) {
        throw "Refusing to remove data directory: $dataDir"
    }
    if (Test-Path -LiteralPath $dataDir) {
        Remove-Item -LiteralPath $dataDir -Recurse -Force
        Write-Output "Removed data directory $dataDir"
    } else {
        Write-Output "Data directory $dataDir does not exist"
    }
} else {
    Write-Output "Data directory left in place: $dataDir (pass -Purge to remove it)"
}
