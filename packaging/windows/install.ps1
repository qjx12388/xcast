param(
    [string]$Destination = (Join-Path $env:LOCALAPPDATA 'Programs\XCast'),
    [string]$ProgramsDirectory = [Environment]::GetFolderPath('Programs')
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force $Destination | Out-Null
$Executable = Join-Path $Destination 'xcast-launcher.exe'
$Staged = Join-Path $Destination ('.xcast-launcher-' + [Guid]::NewGuid().ToString('N') + '.tmp')
try {
    [IO.File]::Copy((Join-Path $PSScriptRoot 'xcast-launcher.exe'), $Staged)
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'CLDR-QUARTER-LICENSE.txt') -Destination $Destination -Force
    $Shell = New-Object -ComObject WScript.Shell
    $Shortcut = $Shell.CreateShortcut((Join-Path $ProgramsDirectory 'XCast.lnk'))
    $Shortcut.TargetPath = $Executable
    $Shortcut.WorkingDirectory = $Destination
    $Shortcut.IconLocation = "$Executable,0"
    $Shortcut.Save()
    if ([IO.File]::Exists($Executable)) {
        [IO.File]::Replace($Staged, $Executable, [NullString]::Value)
    } else {
        [IO.File]::Move($Staged, $Executable)
    }
} finally {
    Remove-Item -LiteralPath $Staged -Force -ErrorAction SilentlyContinue
}
Write-Host 'Installed XCast. Open it from the Start menu.'
