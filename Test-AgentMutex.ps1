#requires -Version 7.0
$ErrorActionPreference = 'Stop'
$tool = Join-Path $PSScriptRoot 'Invoke-AgentMutex.ps1'
if ((& $tool -Status) -ne 'FREE')
{
    throw 'Another test is running. Retry later.'
}
$label = "mutex-selftest-$(New-Guid)"
function Start-TestHolder([int]$seconds)
{
    $job = Start-Job -ArgumentList $tool, $label, $seconds -ScriptBlock {
        param($path, $name, $duration)
        & $path -Owner $name -Run { Start-Sleep -Seconds $duration }
    }
    try
    {
        for ($i = 0; $i -lt 100; $i++)
        {
            if ((& $tool -Status) -like "BUSY *$label*")
            {
                return $job
            }
            Start-Sleep -Milliseconds 100
        }
        throw 'Child did not acquire the mutex'
    }
    catch
    {
        Remove-Job $job -Force; throw
    }
}
$holderJob = Start-TestHolder 2
try
{
    try
    {
        & $tool -Owner contender -Run { throw 'Entered a held lock' }
        throw 'Missing contention error'
    }
    catch
    {
        if ($_.Exception.Message -notlike "GPU/focus busy*$label*")
        {
            throw
        }
    }
    if ((& $tool -Owner waiter -WaitSeconds 10 -Run { 'entered' }) -ne 'entered')
    {
        throw 'Wait failed'
    }
    Receive-Job $holderJob -Wait -ErrorAction Stop
}
finally
{
    Remove-Job $holderJob -Force
}
try
{
    & $tool -Owner exception -Run { throw 'expected' }
}
catch
{
    if ($_.Exception.Message -ne 'expected')
    {
        throw
    }
}
if ((& $tool -Status) -ne 'FREE')
{
    throw 'Exception leaked the lock'
}
# Simulate a host exiting without a PowerShell finally. Never stop another job.
$command = "& '$tool' -Owner '$label' -Run { [Environment]::Exit(17) }"
$encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($command))
$child = Start-Process -FilePath (Join-Path $PSHOME 'pwsh.exe') -ArgumentList "-NoProfile -EncodedCommand $encoded" -WindowStyle Hidden -Wait -PassThru
if ($child.ExitCode -ne 17)
{
    throw 'Child did not exit inside the lock'
}
& $tool -Owner recovery -WaitSeconds 3 -Run { 'Recovered after child exit' }
if ((& $tool -Status) -ne 'FREE')
{
    throw 'Lock leaked'
}
'PASS: exclusion, status, wait, exception, process exit, recovery'
