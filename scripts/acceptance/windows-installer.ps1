$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$Temp = Join-Path ([IO.Path]::GetTempPath()) ('xcast-installer-' + [Guid]::NewGuid().ToString('N'))
$Package = Join-Path $Temp 'package'
$Destination = Join-Path $Temp 'installed'
$Programs = Join-Path $Temp 'programs'
$Source = Join-Path $Package 'xcast-launcher.exe'
$Executable = Join-Path $Destination 'xcast-launcher.exe'
$Installer = Join-Path $Package 'install.ps1'
$Data = Join-Path $Temp 'profile\xcast\data.sqlite'

function Assert($Condition, $Message) { if (!$Condition) { throw $Message } }
function Install { & $Installer -Destination $Destination -ProgramsDirectory $Programs }
function Hash($Path) { (Get-FileHash -Algorithm SHA256 -LiteralPath $Path).Hash }
function AssertClean {
    Assert (@(Get-ChildItem -LiteralPath $Destination -Filter '.xcast-launcher-*.tmp' -Force).Count -eq 0) 'Staging file remains'
    Assert ((Get-Content -LiteralPath $Data -Raw) -eq 'user data') 'User data changed'
}

try {
    New-Item -ItemType Directory -Force $Package, $Destination, $Programs, (Split-Path $Data) | Out-Null
    Copy-Item (Join-Path $Root 'packaging/windows/install.ps1') $Installer
    Copy-Item (Join-Path $Root 'crates/xcast-core/data/CLDR-QUARTER-LICENSE.txt') $Package
    [IO.File]::WriteAllText($Data, 'user data')
    Copy-Item "$env:SystemRoot\System32\cmd.exe" $Executable
    $OldHash = Hash $Executable

    $Failed = $false
    try { Install } catch { $Failed = $true }
    Assert $Failed 'Missing package executable must fail'
    Assert ((Hash $Executable) -eq $OldHash) 'Missing executable damaged previous installation'
    AssertClean

    Copy-Item (Join-Path $Root 'target/release/xcast-launcher.exe') $Source
    $NewHash = Hash $Source
    $Notice = Join-Path $Package 'CLDR-QUARTER-LICENSE.txt'
    Move-Item $Notice (Join-Path $Package 'saved-notice')
    $Failed = $false
    try { Install } catch { $Failed = $true }
    Assert $Failed 'Missing Unicode notice must fail'
    Assert ((Hash $Executable) -eq $OldHash) 'Missing notice damaged previous installation'
    AssertClean
    Move-Item (Join-Path $Package 'saved-notice') $Notice
    $Lock = [IO.File]::Open($Source, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
    try {
        $Failed = $false
        try { Install } catch { $Failed = $true }
        Assert $Failed 'Locked package executable copy must fail'
    } finally { $Lock.Dispose() }
    Assert ((Hash $Executable) -eq $OldHash) 'Failed copy damaged previous installation'
    AssertClean

    $Lock = [IO.File]::Open($Executable, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::None)
    try {
        $Failed = $false
        try { Install } catch { $Failed = $true }
        Assert $Failed 'Locked executable replacement must fail'
    } finally { $Lock.Dispose() }
    Assert ((Hash $Executable) -eq $OldHash) 'Failed replacement damaged previous installation'
    AssertClean

    Install
    Assert ((Hash $Executable) -eq $NewHash) 'Upgrade did not install new executable'
    Assert ((Hash (Join-Path $Destination 'CLDR-QUARTER-LICENSE.txt')) -eq (Hash (Join-Path $Package 'CLDR-QUARTER-LICENSE.txt'))) 'Installed Unicode notice differs from package'
    Assert (Test-Path (Join-Path $Programs 'XCast.lnk')) 'Start menu shortcut missing'
    AssertClean

    Copy-Item "$env:SystemRoot\System32\cmd.exe" $Executable -Force
    $Running = Start-Process -FilePath $Executable -ArgumentList '/c ping -n 30 127.0.0.1 > nul' -PassThru -WindowStyle Hidden
    try {
        Start-Sleep -Milliseconds 500
        Assert (!$Running.HasExited) 'Running executable fixture exited early'
        $Failed = $false
        try { Install } catch { $Failed = $true }
        $Running.Refresh()
        Assert (!$Running.HasExited) 'Upgrade stopped the running executable'
        $ExpectedHash = if ($Failed) { $OldHash } else { $NewHash }
        Assert ((Hash $Executable) -eq $ExpectedHash) 'Running upgrade left an unexpected executable'
        AssertClean
    } finally {
        if (!$Running.HasExited) { Stop-Process -Id $Running.Id -Force }
    }
    Write-Host 'PASS: Windows installer preserves executable and data across upgrades'
} finally {
    Remove-Item -LiteralPath $Temp -Recurse -Force -ErrorAction SilentlyContinue
}
