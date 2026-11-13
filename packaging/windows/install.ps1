$ErrorActionPreference = 'Stop'
$Destination = Join-Path $env:LOCALAPPDATA 'Programs\XCast'
New-Item -ItemType Directory -Force $Destination | Out-Null
Copy-Item (Join-Path $PSScriptRoot 'xcast-launcher.exe') $Destination -Force
$Shell = New-Object -ComObject WScript.Shell
$Shortcut = $Shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath('Programs')) 'XCast.lnk'))
$Shortcut.TargetPath = Join-Path $Destination 'xcast-launcher.exe'
$Shortcut.WorkingDirectory = $Destination
$Shortcut.IconLocation = "$($Shortcut.TargetPath),0"
$Shortcut.Save()
Write-Host 'Installed XCast. Open it from the Start menu.'
