#requires -Version 7.0
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ("AgentMutexInterop-" + [guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($root)
$env:AGENTMUTEX_TEST_ROOT = $root
$tool = Join-Path $root 'Isolated.ps1'
$source = Get-Content -Raw -LiteralPath "$PSScriptRoot/../../Invoke-AgentMutex.ps1"
$source = $source -replace '(?m)^\$lockPath = .*', '$lockPath = "$PSScriptRoot/test.lock"'
$source = $source -replace '(?m)^\$queuePath = .*', '$queuePath = "$PSScriptRoot/queue"'
if ($source.Contains('gpu-focus.lock') -or $source.Contains('AgentMutex\queue'))
{
    throw 'Isolation failed'
}
Set-Content -LiteralPath $tool -Value $source
$cli = (Resolve-Path "$PSScriptRoot/../../target/debug/agentmutex.exe").Path
$lock = Join-Path $root 'test.lock'; $queue = Join-Path $root 'queue'
$worker = Join-Path $root 'worker.ps1'; $wrapper = Join-Path $root 'wrapper.ps1'
Set-Content $worker 'param($root,$name,$hold); if ($name -eq "rust-holder") { Set-Content "$root/child-pid" $PID }; if ($name -eq "ps-holder") { Set-Content "$root/ps-pid" $PID }; if ($name -eq "first") { $oldPid = [int](Get-Content "$root/ps-pid"); if (Get-Process -Id $oldPid -ErrorAction SilentlyContinue) { throw "Old PowerShell holder still running at takeover" } }; if ($name -eq "takeover") { $oldPid = [int](Get-Content "$root/child-pid"); if (Get-Process -Id $oldPid -ErrorAction SilentlyContinue) { throw "Old child still running at takeover" } }; Add-Content "$root/order" $name; Set-Content "$root/ready-$name" ready; if ($hold -eq "hold") { while (!(Test-Path "$root/release-$name")) { Start-Sleep -Milliseconds 50 } } else { Start-Sleep -Milliseconds 200 }'
Set-Content $wrapper 'param($tool,$worker,$root,$name,$hold); & $tool -Owner $name -WaitSeconds 30 -Run { & $worker $root $name $hold }'
$processes = [Collections.Generic.List[Diagnostics.Process]]::new()
function Start-Probe($kind, $name, $hold = 'brief')
{
    $info = [Diagnostics.ProcessStartInfo]::new(); $info.FileName = if ($kind -eq 'ps')
    {
        'pwsh'
    }
    else
    {
        $cli
    }; $info.UseShellExecute = $false
    $args = if ($kind -eq 'ps')
    {
        @('-NoProfile', '-File', $wrapper, $tool, $worker, $root, $name, $hold)
    }
    else
    {
        @('--lock-path', $lock, '--queue-dir', $queue, 'run', '--owner', $name, '--wait', '30', '--', 'pwsh', '-NoProfile', '-File', $worker, $root, $name, $hold)
    }
    foreach ($arg in $args)
    {
        [void]$info.ArgumentList.Add($arg)
    }
    $p = [Diagnostics.Process]::Start($info); $processes.Add($p); return $p
}
function Wait-Until([scriptblock]$test, $description)
{
    $watch = [Diagnostics.Stopwatch]::StartNew(); while (!(& $test))
    {
        if ($watch.Elapsed.TotalSeconds -gt 15)
        {
            throw "Timed out: $description"
        }; Start-Sleep -Milliseconds 50
    }
}
function Get-Queue
{
    @(& $tool -Queue)
}
function Wait-Queue($name)
{
    Wait-Until { @(Get-Queue | Where-Object owner -eq $name).Count -eq 1 } "queue $name"
}
function Wait-Ready($name)
{
    Wait-Until { Test-Path "$root/ready-$name" } "ready $name"
}
function Wait-Exit($p)
{
    if (!$p.WaitForExit(15000))
    {
        throw "Process $($p.Id) did not exit"
    }; if ($p.ExitCode -ne 0)
    {
        throw "Process exited $($p.ExitCode)"
    }
}
try
{
    $holder = Start-Probe ps ps-holder hold; Wait-Ready ps-holder
    $first = Start-Probe rust first; Wait-Queue first
    $second = Start-Probe ps second; Wait-Queue second
    $third = Start-Probe rust third; Wait-Queue third
    $psStatus = & $tool -Status; $rustStatus = & $cli --lock-path $lock --queue-dir $queue status
    if (($psStatus.Substring(5) | ConvertFrom-Json).owner -ne 'ps-holder' -or ($rustStatus.Substring(5) | ConvertFrom-Json).owner -ne 'ps-holder')
    {
        throw 'Status disagreement'
    }
    $psQueue = @(Get-Queue | ForEach-Object owner) -join ','
    $rustQueue = @((& $cli --lock-path $lock --queue-dir $queue queue --json | ConvertFrom-Json) | ForEach-Object owner) -join ','
    if ($psQueue -ne 'first,second,third' -or $rustQueue -ne $psQueue)
    {
        throw 'Queue disagreement'
    }
    $holder.Kill(); $holder.WaitForExit(); Wait-Exit $first; Wait-Exit $second; Wait-Exit $third
    if (((Get-Content "$root/order") -join ',') -ne 'ps-holder,first,second,third')
    {
        throw 'Mixed FIFO failed'
    }
    $holder = Start-Probe rust rust-holder hold; Wait-Ready rust-holder
    $next = Start-Probe ps takeover; Wait-Queue takeover
    $holder.Kill(); $holder.WaitForExit(); Wait-Exit $next
    $holder = Start-Probe ps cancel-holder hold; Wait-Ready cancel-holder
    $psDead = Start-Probe ps ps-dead; Wait-Queue ps-dead
    $rsDead = Start-Probe rust rs-dead; Wait-Queue rs-dead
    $survivor = Start-Probe rust survivor; Wait-Queue survivor
    $psDead.Kill(); $psDead.WaitForExit(); $rsDead.Kill(); $rsDead.WaitForExit()
    & $tool -Owner manual -OnWait { $false } -Run { throw 'Cancelled request entered' }
    $remaining = @(Get-Queue | ForEach-Object owner) -join ','
    if ($remaining -ne 'survivor')
    {
        throw "Prune/cancellation failure: $remaining"
    }
    Set-Content -LiteralPath "$root/release-cancel-holder" -Value release
    Wait-Exit $holder; Wait-Exit $survivor
    if ((& $tool -Status) -ne 'FREE' -or @(Get-Queue).Count -ne 0)
    {
        throw 'Leaked lease or tickets'
    }
    'PASS: cross-client status, queue, FIFO, holder and waiter crashes, cancellation'
}
finally
{
    foreach ($p in $processes)
    {
        if (!$p.HasExited)
        {
            $p.Kill(); $p.WaitForExit()
        }; $p.Dispose()
    }
    if ((Get-Item -LiteralPath $root).FullName -eq $root -and !(Get-Item -LiteralPath $root).LinkType -and (Split-Path $root -Leaf) -match '^AgentMutexInterop-[0-9a-f]{32}$')
    {
        Remove-Item -LiteralPath $root -Recurse -Force
    }
}
