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

$paths = & $kith paths --json | ConvertFrom-Json
$roots = @($paths.data, $paths.home)
if ($Purge) {
    foreach ($dir in $roots) {
        if (!$dir -or ![System.IO.Path]::IsPathRooted($dir)) {
            throw "Refusing to purge an invalid directory."
        }
        if (!(Test-Path -LiteralPath $dir -PathType Container)) { continue }
        $item = Get-Item -LiteralPath $dir -Force
        $markers = @("credentials/token", "database/kith.db", "state/desktop/window.json", "credentials/remote/desktop.json")
        $recognized = $markers | Where-Object { Test-Path -LiteralPath (Join-Path $dir $_) -PathType Leaf }
        if (!$recognized -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
            !$item.Parent -or $item.FullName -eq $env:USERPROFILE) {
            throw "Refusing to purge an unrecognized Kith directory: $dir"
        }
    }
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

foreach ($dir in $roots) {
    if ($Purge) {
        if (Test-Path -LiteralPath $dir -PathType Container) {
            Remove-Item -LiteralPath $dir -Recurse -Force
            Write-Output "Removed $dir"
        }
    } else {
        Write-Output "Kept $dir"
    }
}
