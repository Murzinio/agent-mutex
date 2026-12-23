#requires -Version 7.0
# CPU-only isolated exercise of the real helper with private lock and ticket paths.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ("AgentMutexQueueTest-" + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$tool = Join-Path $root 'Isolated.ps1'
$source = Get-Content -LiteralPath "$PSScriptRoot/Invoke-AgentMutex.ps1" -Raw
$source = $source -replace '(?m)^\$lockPath = .*', '$lockPath = "$PSScriptRoot/test.lock"'
$source = $source -replace '(?m)^\$queuePath = .*', '$queuePath = "$PSScriptRoot/queue"'
if ($source.Contains('gpu-focus.lock') -or $source.Contains('AgentMutex\queue'))
{
    throw 'Isolation failed'
}
Set-Content -LiteralPath $tool -Value $source
$jobs = [Collections.Generic.List[object]]::new()
function Start-QueueProbe($name, $limit = 30)
{
    $job = Start-Job -ArgumentList $tool, $name, $limit, $root -ScriptBlock {
        param($tool, $name, $limit, $root)
        & $tool -Owner $name -WaitSeconds $limit -Run {
            Add-Content -LiteralPath "$root/order.txt" -Value $name
            Start-Sleep -Milliseconds 150
        }
    }
    $jobs.Add($job)
    for ($i = 0; $i -lt 100; $i++)
    {
        if (@(& $tool -Queue | Where-Object owner -eq $name).Count)
        {
            return
        }
        Start-Sleep -Milliseconds 100
    }
    throw "Not queued: $name"
}
try
{
    # The helper's own variables must not shadow the caller's inside the block.
    $want = 'mine'; $whole = 'also mine'
    & $tool -Owner scope -Resource gpu -Run {
        if ($want -ne 'mine' -or $whole -ne 'also mine')
        {
            throw "Shadowed caller variables: $want $whole"
        }
    }
    & $tool -Owner holder -Run {
        Start-QueueProbe first
        Start-QueueProbe crash
        Start-QueueProbe last
        $order = @(& $tool -Queue | ForEach-Object owner) -join ','
        if ($order -ne 'first,crash,last')
        {
            throw $order
        }
        Stop-Job $jobs[1]
        Start-QueueProbe timeout 1
        [void](Wait-Job $jobs[3] -Timeout 8)
        if ($jobs[3].State -ne 'Failed' -or $jobs[3].ChildJobs[0].JobStateInfo.Reason.Message -notlike '*GPU/focus busy*')
        {
            throw 'Timeout failed'
        }
        & $tool -Owner manual -OnWait {
            if (@(& $tool -Queue).Count -ne 3)
            {
                throw 'Expected three tickets'
            }
            return $false
        } -Run { throw 'Cancelled request entered' }
        if ((@(& $tool -Queue | ForEach-Object owner) -join ',') -ne 'first,last')
        {
            throw 'Stale tickets'
        }
    }
    try
    {
        & $tool -Owner newcomer -Run { throw 'Jumped queue' }
    }
    catch
    {
        if ($_.Exception.Message -notlike 'GPU/focus busy*')
        {
            throw
        }
    }
    Receive-Job $jobs[0], $jobs[2] -Wait -ErrorAction Stop
    if (((Get-Content "$root/order.txt") -join ',') -ne 'first,last')
    {
        throw 'FIFO failure'
    }
    if ((& $tool -Status) -ne 'FREE' -or @(& $tool -Queue).Count)
    {
        throw 'Leaked ticket'
    }
    'PASS: FIFO, no jumping, waiter exit, timeout, cancellation, recovery'
}
finally
{
    foreach ($job in $jobs)
    {
        Remove-Job $job -Force
    }
    if ((Get-Item -LiteralPath $root).FullName -eq $root -and !(Get-Item -LiteralPath $root).LinkType -and
        (Split-Path $root -Leaf) -match '^AgentMutexQueueTest-[0-9a-f]{32}$')
    {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
