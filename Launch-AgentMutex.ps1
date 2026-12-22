#requires -Version 7.0
# Keep the shortcut entry point small so even a parse error in the UI is recorded.
$ErrorActionPreference = 'Stop'
$lockLauncherHandlesErrors = $true
try
{
    & "$PSScriptRoot/Reserve-PC.ps1"
}
catch
{
    $failure = $_
    $folder = Join-Path $env:LOCALAPPDATA 'AgentMutex'
    $log = Join-Path $folder 'errors.log'
    try
    {
        [void][IO.Directory]::CreateDirectory($folder)
        $entry = "$(Get-Date -Format o) PID $PID PowerShell $($PSVersionTable.PSVersion)" +
        "`n$($failure.Exception)`n$($failure.ScriptStackTrace)`n"
        [IO.File]::AppendAllText($log, $entry)
        $detail = "Details in $log"
    }
    catch
    {
        $detail = "Could not write $log. $($_.Exception.Message)"
    }
    Add-Type -AssemblyName PresentationFramework
    [void][System.Windows.MessageBox]::Show("$($failure.Exception.Message)`n`n$detail", 'AgentMutex', 'OK', 'Error')
    exit 1
}
