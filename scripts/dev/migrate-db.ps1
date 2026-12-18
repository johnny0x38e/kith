param([switch]$Apply, [string]$Database)
$ErrorActionPreference = 'Stop'
$sqlite = (Get-Command sqlite3.exe -CommandType Application).Source
if (!$Database) {
    if (![string]::IsNullOrWhiteSpace($env:KITH_DATA_HOME)) {
        $data = $env:KITH_DATA_HOME
    } elseif (![string]::IsNullOrWhiteSpace($env:KITH_HOME)) {
        $data = Join-Path $env:KITH_HOME 'data'
    } else {
        $local = $env:LOCALAPPDATA
        if ([string]::IsNullOrWhiteSpace($local)) { $local = Join-Path $env:USERPROFILE 'AppData\Local' }
        $data = Join-Path $local 'Kith'
    }
    $Database = Join-Path $data 'database\kith.db'
}
if (!(Test-Path -LiteralPath $Database -PathType Leaf)) { throw "Database not found: $Database" }
$db = (Get-Item -LiteralPath $Database).FullName
Write-Host "Database: $db"

function Assert-DatabaseIdle {
    try {
        $handle = [IO.File]::Open($db, [IO.FileMode]::Open, [IO.FileAccess]::ReadWrite, [IO.FileShare]::None)
        $handle.Dispose()
    } catch {
        throw "Cannot open $db exclusively. Quit Kith and stop kithd first. $_"
    }
}

function Invoke-DatabaseCommand {
    param([string]$File, [string]$Command, [switch]$ReadOnly)
    $options = @('-batch', '-bail')
    if ($ReadOnly) { $options += '-readonly' }
    & $sqlite @options $File $Command
    if ($LASTEXITCODE -ne 0) { throw "SQLite failed on $File ($LASTEXITCODE)" }
}

if ($Apply) { Assert-DatabaseIdle }
$backup = Join-Path (Split-Path -Parent $db) ("kith-backup." + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($backup) | Out-Null
Push-Location -LiteralPath $backup
try {
    Invoke-DatabaseCommand $db '.backup original.db' -ReadOnly
    if (!(Get-Item -LiteralPath 'original.db').Length) { throw 'Empty backup' }
    Write-Host "Backup: $backup\original.db"
    $check = Invoke-DatabaseCommand 'original.db' 'PRAGMA integrity_check;'
    if (($check -join ' ') -ne 'ok') { throw "Backup integrity check failed: $check" }
    Copy-Item -LiteralPath "$PSScriptRoot\migrations" -Destination . -Recurse
    Copy-Item -LiteralPath "$PSScriptRoot\..\..\crates\kith-store\migrations\0001_init.sql" -Destination 'init.sql'
    Invoke-DatabaseCommand 'expected.db' '.read init.sql'
    Invoke-DatabaseCommand 'original.db' '.backup preview.db'
    Write-Host 'Preview:'
    Invoke-DatabaseCommand 'preview.db' '.read migrations/run.sql'
    if ($Apply) {
        Assert-DatabaseIdle
        Write-Host "Applying to $db"
        Invoke-DatabaseCommand $db '.read migrations/run.sql'
        Write-Host 'Migration complete.'
    } else {
        Write-Host "Original database unchanged. Preview: $backup\preview.db"
    }
} finally {
    Pop-Location
}
