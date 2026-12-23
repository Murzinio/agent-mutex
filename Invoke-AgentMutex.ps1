#requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'Status')]
param(
    [Parameter(ParameterSetName = 'Status')][switch]$Status,
    [Parameter(Mandatory, ParameterSetName = 'Queue')][switch]$Queue,
    [Parameter(Mandatory, ParameterSetName = 'Run')][ValidateNotNullOrWhiteSpace()][string]$Owner,
    [Parameter(Mandatory, ParameterSetName = 'Run')][Alias('R')][scriptblock]$Run,
    [Parameter(ParameterSetName = 'Run')][ValidateRange(0, 86400)][int]$WaitSeconds = 0,
    [Parameter(ParameterSetName = 'Run')][scriptblock]$OnWait,
    # No list means both, the whole PC.
    [Parameter(ParameterSetName = 'Status')][Parameter(ParameterSetName = 'Run')]
    [Alias('Resource')][ValidateNotNullOrEmpty()][ValidateSet('gpu', 'focus')][string[]]$AgentMutexResource
)
$ErrorActionPreference = 'Stop'
$lockPath = Join-Path $PSScriptRoot 'gpu-focus.lock'
$queuePath = Join-Path $env:LOCALAPPDATA 'AgentMutex\queue'
[void][IO.Directory]::CreateDirectory($queuePath)
$agentMutexWant = @('gpu', 'focus' | Where-Object { !$AgentMutexResource -or $AgentMutexResource -contains $_ })
$agentMutexWhole = $agentMutexWant.Count -eq 2

function Read-LockLabel($path)
{
    $reader = [IO.StreamReader]::new([IO.File]::Open($path, 'Open', 'Read', 'ReadWrite'))
    try
    {
        $reader.ReadToEnd()
    }
    finally
    {
        $reader.Dispose()
    }
}

# Null on a sharing violation.
function Open-AgentMutexShared($path, $mode, $access, $share)
{
    try
    {
        [IO.File]::Open($path, $mode, $access, $share)
    }
    catch [IO.IOException]
    {
        if (($_.Exception.HResult -band 0xffff) -ne 32)
        {
            throw
        }
    }
}

# Whether someone holds write access. Creates and changes nothing.
function Test-AgentMutexHeld($path)
{
    if (![IO.File]::Exists($path))
    {
        return $false
    }
    $probe = Open-AgentMutexShared $path 'Open' 'Read' 'Read'
    if ($probe)
    {
        $probe.Dispose()
    }
    !$probe
}

# Anything but a list of known names conflicts with everything.
function Test-AgentMutexConflict($entry)
{
    $theirs = $null
    foreach ($property in $entry.PSObject.Properties)
    {
        if ($property.Name -ceq 'resources')
        {
            $theirs = $property.Value
        }
    }
    if ($theirs -isnot [array] -or !$theirs.Count -or
        @($theirs | Where-Object { $_ -isnot [string] -or $_ -cnotin 'gpu', 'focus' }).Count)
    {
        return $true
    }
    [bool]@($theirs | Where-Object { $_ -in $agentMutexWant }).Count
}

function Get-AgentMutexHolder($ahead)
{
    $paths = if (Test-AgentMutexHeld $lockPath)
    {
        $lockPath
    }
    else
    {
        $agentMutexWant | ForEach-Object { "$lockPath.$_" } | Where-Object { Test-AgentMutexHeld $_ }
    }
    $labels = @(foreach ($path in $paths)
        {
            try
            {
                Read-LockLabel $path
            }
            catch [IO.IOException]
            {
            }
        }) | Where-Object { $_ }
    $labels = @($labels)
    if ($labels.Count -eq 2 -and (Test-Json $labels[0] -ErrorAction Ignore) -and (Test-Json $labels[1] -ErrorAction Ignore))
    {
        # Appended literally: owner names may contain replacement sequences such as $&.
        $first = $labels[0].TrimEnd()
        return $first.Substring(0, $first.Length - 1) + ",`"holders`":[$($labels -join ',')]}"
    }
    if ($labels.Count)
    {
        return $labels[0]
    }
    if ($ahead)
    {
        return @{owner = "Next: $($ahead.owner)"; pid = $ahead.pid; queued = $true } | ConvertTo-Json -Compress
    }
    'owner unavailable'
}

# Returns the handles to hold, the labelled one first, or nothing when busy.
function Open-AgentMutexLease
{
    if ($agentMutexWhole)
    {
        return Open-AgentMutexShared $lockPath 'OpenOrCreate' 'ReadWrite' 'Read'
    }
    $own = Open-AgentMutexShared "$lockPath.$($agentMutexWant[0])" 'OpenOrCreate' 'ReadWrite' 'Read'
    if (!$own)
    {
        return
    }
    $shared = $null
    try
    {
        # Nobody else has the lock file open, so any label in it is stale.
        $stale = Open-AgentMutexShared $lockPath 'OpenOrCreate' 'ReadWrite' 'Read'
        if ($stale)
        {
            try
            {
                $stale.SetLength(0)
            }
            finally
            {
                $stale.Dispose()
            }
        }
        $shared = Open-AgentMutexShared $lockPath 'OpenOrCreate' 'Read' 'Read'
    }
    finally
    {
        if (!$shared)
        {
            $own.Dispose()
        }
    }
    if ($shared)
    {
        $own
        $shared
    }
}

# Serialize only registration and admission. A waiter keeps its own file open,
# so a dead host loses its place even if its PID gets reused.
function Get-LiveTickets
{
    foreach ($path in [IO.Directory]::GetFiles($queuePath, '*.wait') | Sort-Object)
    {
        try
        {
            $stale = [IO.File]::Open($path, 'Open', 'ReadWrite', 'None')
            $stale.Dispose()
            [IO.File]::Delete($path)
        }
        catch [IO.IOException]
        {
            if (($_.Exception.HResult -band 0xffff) -ne 32)
            {
                throw
            }
            Read-LockLabel $path | ConvertFrom-Json
        }
    }
}

function Enter-TestLease([string]$mode)
{
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $ticket = $null
    $id = $null
    $lease = @()
    $admitted = $false
    try
    {
        while ($true)
        {
            $gate = $null
            try
            {
                $gate = [IO.File]::Open("$queuePath\gate", 'OpenOrCreate', 'ReadWrite', 'None')
            }
            catch [IO.IOException]
            {
                if (($_.Exception.HResult -band 0xffff) -ne 32)
                {
                    throw
                }
                Start-Sleep -Milliseconds 15
                continue
            }
            try
            {
                $line = @(Get-LiveTickets)
                if ($mode -eq 'Queue')
                {
                    return $line
                }
                # The first earlier waiter that wants something we want.
                $ahead = $(foreach ($entry in $line)
                    {
                        if ($entry.id -eq $id)
                        {
                            break
                        }
                        if (Test-AgentMutexConflict $entry)
                        {
                            $entry; break
                        }
                    })
                $expired = $ticket -and !$OnWait -and $clock.Elapsed.TotalSeconds -ge $WaitSeconds
                if ($mode -eq 'Status')
                {
                    $free = !$ahead -and !(Test-AgentMutexHeld $lockPath) -and
                    !@($agentMutexWant | Where-Object { Test-AgentMutexHeld "$lockPath.$_" }).Count
                    if ($free -and $agentMutexWhole)
                    {
                        $probe = Open-AgentMutexLease
                        if ($probe)
                        {
                            $probe.Dispose()
                        }
                        $free = [bool]$probe
                    }
                    if ($free)
                    {
                        return 'FREE'
                    }
                    return "BUSY $(Get-AgentMutexHolder $ahead)"
                }
                if (!$ahead -and !$expired)
                {
                    $lease = @(Open-AgentMutexLease)
                    if ($lease.Count)
                    {
                        $description = [ordered]@{owner = $Owner; pid = $PID; startedUtc = [DateTime]::UtcNow.ToString('o') }
                        if (!$agentMutexWhole)
                        {
                            $description.resources = $agentMutexWant
                        }
                        $bytes = [Text.Encoding]::UTF8.GetBytes(($description | ConvertTo-Json -Compress))
                        $lease[0].SetLength(0)
                        $lease[0].Write($bytes, 0, $bytes.Length)
                        $lease[0].Flush()
                        $admitted = $true
                        return $lease
                    }
                }
                if (!$OnWait -and ($expired -or !$WaitSeconds))
                {
                    $what = if ($agentMutexWhole)
                    {
                        'GPU/focus'
                    }
                    elseif ($agentMutexWant[0] -eq 'gpu')
                    {
                        'GPU'
                    }
                    else
                    {
                        'Focus'
                    }
                    throw "$what busy after $WaitSeconds s. $(Get-AgentMutexHolder $ahead)"
                }
                if (!$ticket)
                {
                    $id = [guid]::NewGuid().ToString('N')
                    $seq = if ($line.Count)
                    {
                        [long]$line[-1].seq + 1
                    }
                    else
                    {
                        1
                    }
                    $path = Join-Path $queuePath ('{0:D12}-{1}.wait' -f $seq, $id)
                    $ticket = [IO.File]::Open($path, 'CreateNew', 'ReadWrite', 'Read')
                    $entry = [ordered]@{id = $id; seq = $seq; owner = $Owner; pid = $PID; queuedUtc = [datetime]::UtcNow.ToString('o') }
                    if (!$agentMutexWhole)
                    {
                        $entry.resources = $agentMutexWant
                    }
                    $bytes = [Text.Encoding]::UTF8.GetBytes(($entry | ConvertTo-Json -Compress))
                    $ticket.Write($bytes, 0, $bytes.Length)
                    $ticket.Flush()
                }
            }
            finally
            {
                $gate.Dispose()
            }
            # Manual reservations pump WPF and can cancel without losing their spot.
            if ($OnWait)
            {
                if (!(& $OnWait))
                {
                    return
                }
            }
            else
            {
                Start-Sleep -Milliseconds 250
            }
        }
    }
    finally
    {
        if (!$admitted)
        {
            $lease | ForEach-Object Dispose
        }
        if ($ticket)
        {
            $ticket.Dispose()
        } # Next scan prunes the closed ticket.
    }
}

if ($PSCmdlet.ParameterSetName -ne 'Run')
{
    Enter-TestLease $PSCmdlet.ParameterSetName; return
}
$lease = @(Enter-TestLease 'Run')
if (!$lease.Count)
{
    return
}
try
{
    & $Run
}
finally
{
    try
    {
        $lease[0].SetLength(0)
    }
    finally
    {
        $lease | ForEach-Object Dispose
    }
}
