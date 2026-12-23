#requires -Version 7.0
# CPU-only isolated exercise of the real helper with private lock and ticket paths.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ("AgentMutexQueueTest-" + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$tool = Join-Path $root 'Isolated.ps1'
$source = Get-Content -LiteralPath "$PSScriptRoot/../../Invoke-AgentMutex.ps1" -Raw
$source = $source -replace '(?m)^\$lockPath = .*', '$lockPath = "$PSScriptRoot/test.lock"'
$source = $source -replace '(?m)^\$queuePath = .*', '$queuePath = "$PSScriptRoot/queue"'
if ($source.Contains('gpu-focus.lock') -or $source.Contains('AgentMutex\queue'))
{
    throw 'Isolation failed'
}
Set-Content -LiteralPath $tool -Value $source
$requests = Get-Content -Raw -LiteralPath "$PSScriptRoot/requests.json" | ConvertFrom-Json
$scenario = Get-Content -Raw -LiteralPath "$PSScriptRoot/fifo.json" | ConvertFrom-Json
if ($scenario.waiters.Count -ne 4)
{
    throw 'Invalid FIFO scenario'
}
$jobs = [Collections.Generic.List[object]]::new()
function Start-QueueProbe($name, $limit = 30, $resource = @('gpu', 'focus'))
{
    $job = Start-Job -ArgumentList $tool, $name, $limit, $root, $resource -ScriptBlock {
        param($tool, $name, $limit, $root, $resource)
        & $tool -Owner $name -WaitSeconds $limit -Resource $resource -Run {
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
    if ((& $tool -Status) -ne 'FREE')
    {
        throw 'Expected FREE'
    }
    & $tool -Owner $requests.holder -Run {
        $status = & $tool -Status
        if ($status -notmatch '^BUSY ' -or (($status.Substring(5) | ConvertFrom-Json).owner -ne $requests.holder))
        {
            throw 'Wrong holder status'
        }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        try
        {
            & $tool -Owner once -WaitSeconds 0 -Run { throw 'Unexpected admission' }; throw 'Expected busy'
        }
        catch
        {
            if ($_.Exception.Message -notlike 'GPU/focus busy after 0 s.*')
            {
                throw
            }
        }
        if ($clock.Elapsed.TotalSeconds -gt 3)
        {
            throw 'Try-once was slow'
        }

        foreach ($name in $scenario.waiters)
        {
            Start-QueueProbe $name
        }
        $entries = @(& $tool -Queue)
        foreach ($entry in $entries)
        {
            if (!$entry.owner -or !$entry.pid -or !$entry.seq -or !$entry.queuedUtc)
            {
                throw 'Incomplete queue label'
            }
        }
        $order = @($entries | ForEach-Object owner) -join ','
        if ($order -ne ($scenario.waiters -join ','))
        {
            throw $order
        }
        Stop-Job $jobs[([array]::IndexOf($scenario.waiters, $scenario.departing))]
        Start-QueueProbe $requests.timeout.owner $requests.timeout.seconds
        [void](Wait-Job $jobs[4] -Timeout 8)
        if ($jobs[4].State -ne 'Failed' -or $jobs[4].ChildJobs[0].JobStateInfo.Reason.Message -notlike '*GPU/focus busy*')
        {
            throw 'Timeout failed'
        }
        & $tool -Owner $requests.cancel -OnWait {
            if (@(& $tool -Queue).Count -ne 4)
            {
                throw 'Expected four tickets'
            }
            return $false
        } -Run { throw 'Cancelled request entered' }
        if ((@(& $tool -Queue | ForEach-Object owner) -join ',') -ne ($scenario.expected -join ','))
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
    Receive-Job $jobs[0], $jobs[2], $jobs[3] -Wait -ErrorAction Stop
    if (((Get-Content "$root/order.txt") -join ',') -ne ($scenario.expected -join ','))
    {
        throw 'FIFO failure'
    }
    if ((& $tool -Status) -ne 'FREE' -or @(& $tool -Queue).Count)
    {
        throw 'Leaked ticket'
    }
    if ((Get-Content -Raw -LiteralPath "$root/test.lock").Length -ne 0)
    {
        throw 'Lock content leaked'
    }
    $crashed = Start-Job -ArgumentList $tool, $root -ScriptBlock {
        param($tool, $root)
        & $tool -Owner crashholder -Run {
            Set-Content -LiteralPath "$root/holder-ready" -Value 'ready'
            Start-Sleep -Seconds 30
        }
    }
    $jobs.Add($crashed)
    for ($i = 0; $i -lt 100 -and !(Test-Path "$root/holder-ready"); $i++)
    {
        Start-Sleep -Milliseconds 100
    }
    if (!(Test-Path "$root/holder-ready"))
    {
        throw 'Crash holder did not start'
    }
    Stop-Job $crashed
    if ((& $tool -Status) -ne 'FREE')
    {
        throw 'Crashed holder did not release lease'
    }
    & $tool -Owner recovery -Run { }
    if ((Get-Content -Raw -LiteralPath "$root/test.lock").Length -ne 0)
    {
        throw 'Recovery did not clear label'
    }
    $sets = Get-Content -Raw -LiteralPath "$PSScriptRoot/resources.json" | ConvertFrom-Json
    Remove-Item -LiteralPath "$root/order.txt"
    $first = $jobs.Count
    & $tool -Owner $requests.holder -Resource $sets.holder -Run {
        foreach ($waiter in $sets.waiters)
        {
            Start-QueueProbe $waiter.owner 30 $waiter.resources
            $admitted = $true
            try
            {
                & $tool -Owner passing -Resource $sets.passing -Run { }
            }
            catch
            {
                if ($_.Exception.Message -notlike 'Focus busy*')
                {
                    throw
                }
                $admitted = $false
            }
            # Only the first waiter leaves the passing request free to go.
            if ($admitted -ne ($waiter.owner -eq $sets.waiters[0].owner))
            {
                throw "Admission wrong behind $($waiter.owner)"
            }
        }
    }
    Receive-Job $jobs.GetRange($first, $sets.waiters.Count) -Wait -ErrorAction Stop
    if (((Get-Content "$root/order.txt") -join ',') -ne ($sets.expected -join ','))
    {
        throw 'Resource order failure'
    }
    # A caller's strict mode reaches into the helper, with whole-PC tickets queued.
    & {
        Set-StrictMode -Version Latest
        & $tool -Owner strict-holder -Run {
            & $tool -Owner strict-waiter -OnWait {
                [void](& $tool -Status)
                [void](& $tool -Status -Resource gpu)
                [void](& $tool -Queue)
                foreach ($seconds in 0, 1)
                {
                    try
                    {
                        & $tool -Owner strict-once -Resource focus -WaitSeconds $seconds -Run { throw 'Jumped queue' }
                    }
                    catch
                    {
                        if ($_.Exception.Message -notlike 'Focus busy*')
                        {
                            throw
                        }
                    }
                }
                $false
            } -Run { throw 'Cancelled request entered' }
        }
        & $tool -Owner strict-gpu -Resource gpu -Run {
            & $tool -Owner strict-focus -Resource focus -Run { [void](& $tool -Status) }
        }
        if ((& $tool -Status) -ne 'FREE')
        {
            throw 'Strict mode left the lock busy'
        }
    }

    # -R still means -Run, and an omitted -Resource does not hide the caller's variable.
    & {
        $Resource = 'mine'
        & $tool -Owner alias -R {
            if ($Resource -ne 'mine')
            {
                throw "Shadowed -Run variable: $Resource"
            }
        }
        & $tool -Owner outer -Run {
            & $tool -Owner inner -OnWait {
                if ($Resource -ne 'mine')
                {
                    throw "Shadowed -OnWait variable: $Resource"
                }
                $false
            } -R { throw 'Cancelled request entered' }
        }
    }

    # A diagnostic reader of the lock file does not keep a crashed holder's label alive.
    Set-Content -LiteralPath "$root/test.lock" -Value '{"owner":"crashed"}'
    $reader = [IO.File]::Open("$root/test.lock", 'Open', 'Read', 'ReadWrite')
    try
    {
        & $tool -Owner after-crash -Resource gpu -Run {
            if ((Get-Item -LiteralPath "$root/test.lock").Length -ne 0)
            {
                throw 'Stale label survived a reader'
            }
        }
    }
    finally
    {
        $reader.Dispose()
    }
    'PASS: status, FIFO, no jumping, waiter exit, timeout, cancellation, holder crash, recovery, resources'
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
