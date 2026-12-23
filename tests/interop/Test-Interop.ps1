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
Set-Content $wrapper 'param($tool,$worker,$root,$name,$hold,$resources); $extra = @{}; if ($resources) { $extra.Resource = $resources -split "," }; & $tool -Owner $name -WaitSeconds 30 @extra -Run { & $worker $root $name $hold }'

# The released v1 helper, or a minimal equivalent when the clone has no tags.
$v1Source = (git -C $PSScriptRoot show v1.0.0:Invoke-AgentMutex.ps1 2>$null) -join "`n"
if (!$v1Source -and $env:CI)
{
    throw 'The v1.0.0 tag is missing; CI must fetch it.'
}
if (!$v1Source)
{
    $v1Source = @'
[CmdletBinding(DefaultParameterSetName = 'Status')]
param([switch]$Status, [switch]$Queue, [string]$Owner, [scriptblock]$Run, [int]$WaitSeconds = 0)
$ErrorActionPreference = 'Stop'
$lockPath = ''
$queuePath = ''
[void][IO.Directory]::CreateDirectory($queuePath)
function Open-Shared($path, $mode, $access, $share)
{
    try { [IO.File]::Open($path, $mode, $access, $share) }
    catch [IO.IOException] { if (($_.Exception.HResult -band 0xffff) -ne 32) { throw } }
}
function Read-Label($path)
{
    $reader = [IO.StreamReader]::new([IO.File]::Open($path, 'Open', 'Read', 'ReadWrite'))
    try { $reader.ReadToEnd() } finally { $reader.Dispose() }
}
$ticket = $null; $lease = $null; $id = $null; $clock = [Diagnostics.Stopwatch]::StartNew()
try
{
    while (!$lease)
    {
        $gate = Open-Shared "$queuePath/gate" 'OpenOrCreate' 'ReadWrite' 'None'
        if (!$gate) { Start-Sleep -Milliseconds 15; continue }
        try
        {
            $line = @(foreach ($path in [IO.Directory]::GetFiles($queuePath, '*.wait') | Sort-Object)
                {
                    $stale = Open-Shared $path 'Open' 'ReadWrite' 'None'
                    if ($stale) { $stale.Dispose(); [IO.File]::Delete($path) }
                    else { Read-Label $path | ConvertFrom-Json }
                })
            if ($Queue) { return $line }
            $expired = $ticket -and $clock.Elapsed.TotalSeconds -ge $WaitSeconds
            if ((!$line.Count -or ($ticket -and $line[0].id -eq $id)) -and !$expired)
            {
                $lease = Open-Shared $lockPath 'OpenOrCreate' 'ReadWrite' 'Read'
            }
            if ($Status) { if ($lease) { return 'FREE' }; return "BUSY $(Read-Label $lockPath)" }
            if ($lease)
            {
                $bytes = [Text.Encoding]::UTF8.GetBytes((@{owner = $Owner; pid = $PID; startedUtc = [DateTime]::UtcNow.ToString('o') } | ConvertTo-Json -Compress))
                $lease.SetLength(0); $lease.Write($bytes, 0, $bytes.Length); $lease.Flush()
                break
            }
            if ($expired -or !$WaitSeconds) { throw "GPU/focus busy after $WaitSeconds s." }
            if (!$ticket)
            {
                $id = [guid]::NewGuid().ToString('N')
                $seq = if ($line.Count) { [long]$line[-1].seq + 1 } else { 1 }
                $ticket = [IO.File]::Open((Join-Path $queuePath ('{0:D12}-{1}.wait' -f $seq, $id)), 'CreateNew', 'ReadWrite', 'Read')
                $bytes = [Text.Encoding]::UTF8.GetBytes(([ordered]@{id = $id; seq = $seq; owner = $Owner; pid = $PID; queuedUtc = [DateTime]::UtcNow.ToString('o') } | ConvertTo-Json -Compress))
                $ticket.Write($bytes, 0, $bytes.Length); $ticket.Flush()
            }
        }
        finally { $gate.Dispose() }
        Start-Sleep -Milliseconds 250
    }
    if ($ticket) { $ticket.Dispose(); $ticket = $null }
    try { & $Run } finally { $lease.SetLength(0) }
}
finally
{
    if ($ticket) { $ticket.Dispose() }
    if ($lease) { $lease.Dispose() }
}
'@
}
$v1 = Join-Path $root 'V1.ps1'
$v1Source = $v1Source -replace '(?m)^\$lockPath = [^\r\n]*', '$lockPath = "$PSScriptRoot/test.lock"'
$v1Source = $v1Source -replace '(?m)^\$queuePath = [^\r\n]*', '$queuePath = "$PSScriptRoot/queue"'
if ($v1Source.Contains('gpu-focus.lock') -or $v1Source.Contains('AgentMutex\queue'))
{
    throw 'v1 isolation failed'
}
Set-Content -LiteralPath $v1 -Value $v1Source
$processes = [Collections.Generic.List[Diagnostics.Process]]::new()
function Start-Probe($kind, $name, $hold = 'brief', $resources = '')
{
    $info = [Diagnostics.ProcessStartInfo]::new(); $info.FileName = if ($kind -ne 'rust')
    {
        'pwsh'
    }
    else
    {
        $cli
    }; $info.UseShellExecute = $false
    $args = if ($kind -ne 'rust')
    {
        $script = if ($kind -eq 'v1')
        {
            $v1
        }
        else
        {
            $tool
        }
        @('-NoProfile', '-File', $wrapper, $script, $worker, $root, $name, $hold, $resources)
    }
    else
    {
        $extra = if ($resources)
        {
            '--resource', $resources
        }
        @('--lock-path', $lock, '--queue-dir', $queue, 'run', '--owner', $name, '--wait', '30') + @($extra) +
        @('--', 'pwsh', '-NoProfile', '-File', $worker, $root, $name, $hold)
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
# Try once: was the request admitted?
function Test-Admitted($client, $resources = '')
{
    if ($client -eq 'rust')
    {
        $extra = if ($resources)
        {
            '--resource', $resources
        }
        & $cli --lock-path $lock --queue-dir $queue run --owner probe @extra -- cmd.exe /d /c exit 0 2>$null
        if ($LASTEXITCODE -notin 0, 75)
        {
            throw "CLI probe exited $LASTEXITCODE"
        }
        return $LASTEXITCODE -eq 0
    }
    $script = if ($client -eq 'v1')
    {
        $v1
    }
    else
    {
        $tool
    }
    $extra = @{}
    if ($resources)
    {
        $extra.Resource = $resources -split ','
    }
    try
    {
        & $script -Owner probe @extra -Run { }
        return $true
    }
    catch
    {
        if ($_.Exception.Message -notlike '*busy after*')
        {
            throw
        }
        return $false
    }
}
function Get-Status($client, $resources = '')
{
    $extra = if ($client -eq 'rust' -and $resources)
    {
        '--resource', $resources
    }
    if ($client -eq 'rust')
    {
        return & $cli --lock-path $lock --queue-dir $queue status @extra
    }
    $named = @{}
    if ($resources)
    {
        $named.Resource = $resources -split ','
    }
    & $tool -Status @named
}
function Assert($condition, $description)
{
    if (!$condition)
    {
        throw "Failed: $description"
    }
}
function Stop-Holder($p, $name)
{
    Set-Content -LiteralPath "$root/release-$name" -Value release; Wait-Exit $p
}
function Test-Resources
{
    $sets = @{gpu = 'gpu'; focus = 'focus'; both = 'gpu,focus' }
    $n = 0
    foreach ($kind in 'ps', 'rust')
    {
        $other = if ($kind -eq 'ps')
        {
            'rust'
        }
        else
        {
            'ps'
        }
        foreach ($held in $sets.Keys)
        {
            $name = "matrix-$((++$n))"
            $p = Start-Probe $kind $name hold $sets[$held]; Wait-Ready $name
            foreach ($wanted in $sets.Keys)
            {
                $free = $held -ne 'both' -and $wanted -ne 'both' -and $held -ne $wanted
                Assert ((Test-Admitted $other $sets[$wanted]) -eq $free) "$other $wanted while $kind holds $held"
                $status = Get-Status $other $sets[$wanted]
                Assert (($status -eq 'FREE') -eq $free) "$other status $wanted while $kind holds $held"
                if (!$free)
                {
                    Assert (($status.Substring(5) | ConvertFrom-Json).owner -eq $name) "$other holder of $held"
                }
            }
            # The released v1 helper only knows the whole PC.
            Assert (!(Test-Admitted v1)) "v1 while $kind holds $held"
            Assert ((& $v1 -Status) -like 'BUSY *') "v1 status while $kind holds $held"
            Stop-Holder $p $name
            Assert (Test-Admitted v1) "v1 after $kind released $held"
        }
    }
    $p = Start-Probe v1 v1-holder hold; Wait-Ready v1-holder
    foreach ($client in 'ps', 'rust')
    {
        foreach ($wanted in $sets.Keys)
        {
            Assert (!(Test-Admitted $client $sets[$wanted])) "$client $wanted while v1 holds"
            $status = Get-Status $client $sets[$wanted]
            Assert (($status.Substring(5) | ConvertFrom-Json).owner -eq 'v1-holder') "$client status while v1 holds"
        }
    }
    Stop-Holder $p v1-holder

    # Two partial holders, seen identically by both clients.
    $odd = 'pair $& $1 $$ focus'
    $g = Start-Probe ps pair-gpu hold gpu; Wait-Ready pair-gpu
    $f = Start-Probe rust $odd hold focus; Wait-Ready $odd
    foreach ($client in 'ps', 'rust')
    {
        $holder = (Get-Status $client).Substring(5) | ConvertFrom-Json
        Assert ($holder.owner -eq 'pair-gpu' -and ($holder.holders.owner -join ',') -eq "pair-gpu,$odd") "$client holders"
    }
    Stop-Holder $g pair-gpu; Stop-Holder $f $odd

    # Field names are case-sensitive: this ticket asks for the whole PC.
    [void][IO.Directory]::CreateDirectory($queue)
    $ticket = [IO.File]::Open("$queue/000000000001-case.wait", 'CreateNew', 'ReadWrite', 'Read')
    try
    {
        $bytes = [Text.Encoding]::UTF8.GetBytes('{"id":"case","seq":1,"owner":"case","pid":1,"queuedUtc":"x","Resources":["gpu"]}')
        $ticket.Write($bytes, 0, $bytes.Length); $ticket.Flush()
        foreach ($client in 'ps', 'rust')
        {
            Assert (!(Test-Admitted $client focus)) "$client ignores a miscased field"
        }
    }
    finally
    {
        $ticket.Dispose()
    }

    # Mixed queue: focus passes a GPU waiter but not a whole-PC one, v1 included.
    Remove-Item -LiteralPath "$root/order"
    $h = Start-Probe ps q-holder hold gpu; Wait-Ready q-holder
    $a = Start-Probe rust q-gpu brief gpu; Wait-Queue q-gpu
    Assert ((Test-Admitted rust focus) -and (Test-Admitted ps focus)) 'focus passes a GPU waiter'
    $b = Start-Probe v1 q-v1; Wait-Queue q-v1
    Assert (!(Test-Admitted rust focus) -and !(Test-Admitted ps focus)) 'focus behind a v1 waiter'
    $c = Start-Probe ps q-focus brief focus; Wait-Queue q-focus
    $d = Start-Probe rust q-both brief 'gpu,focus'; Wait-Queue q-both
    Assert ((@(& $v1 -Queue | ForEach-Object owner) -join ',') -eq 'q-gpu,q-v1,q-focus,q-both') 'v1 reads the queue'
    Stop-Holder $h q-holder
    foreach ($p in $a, $b, $c, $d)
    {
        Wait-Exit $p
    }
    Assert (((Get-Content "$root/order") -join ',') -eq 'q-holder,q-gpu,q-v1,q-focus,q-both') 'mixed resource order'
    Assert ((& $tool -Status) -eq 'FREE' -and (& $v1 -Status) -eq 'FREE') 'left free'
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
    Test-Resources
    'PASS: cross-client status, queue, FIFO, holder and waiter crashes, cancellation, resources, v1 compatibility'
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
