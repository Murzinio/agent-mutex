#requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'Status')]
param(
    [Parameter(ParameterSetName = 'Status')][switch]$Status,
    [Parameter(Mandatory, ParameterSetName = 'Queue')][switch]$Queue,
    [Parameter(Mandatory, ParameterSetName = 'Run')][ValidateNotNullOrWhiteSpace()][string]$Owner,
    [Parameter(Mandatory, ParameterSetName = 'Run')][scriptblock]$Run,
    [Parameter(ParameterSetName = 'Run')][ValidateRange(0, 86400)][int]$WaitSeconds = 0,
    [Parameter(ParameterSetName = 'Run')][scriptblock]$OnWait,
    # No list means both, the whole PC.
    [Parameter(ParameterSetName = 'Status')][Parameter(ParameterSetName = 'Run')]
    [ValidateNotNullOrEmpty()][ValidateSet('gpu', 'focus')][string[]]$Resource
)
$ErrorActionPreference = 'Stop'
$lockPath = Join-Path $PSScriptRoot 'gpu-focus.lock'
$queuePath = Join-Path $env:LOCALAPPDATA 'AgentMutex\queue'
[void][IO.Directory]::CreateDirectory($queuePath)
$want = @('gpu', 'focus' | Where-Object { !$Resource -or $Resource -contains $_ })
$whole = $want.Count -eq 2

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
function Open-Shared($path, $mode, $access, $share)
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
function Test-Held($path)
{
    if (![IO.File]::Exists($path))
    {
        return $false
    }
    $probe = Open-Shared $path 'Open' 'Read' 'Read'
    if ($probe)
    {
        $probe.Dispose()
    }
    !$probe
}

# Anything but a list of known names conflicts with everything.
function Test-Conflict($entry)
{
    $theirs = $entry.resources
    if ($theirs -isnot [array] -or !$theirs.Count -or
        @($theirs | Where-Object { $_ -isnot [string] -or $_ -cnotin 'gpu', 'focus' }).Count)
    {
        return $true
    }
    [bool]@($theirs | Where-Object { $_ -in $want }).Count
}

function Get-Holder($ahead)
{
    $paths = if (Test-Held $lockPath)
    {
        $lockPath
    }
    else
    {
        $want | ForEach-Object { "$lockPath.$_" } | Where-Object { Test-Held $_ }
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
        return $labels[0] -replace '\}\s*$', ",`"holders`":[$($labels -join ',')]}"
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
function Open-Lease
{
    if ($whole)
    {
        return Open-Shared $lockPath 'OpenOrCreate' 'ReadWrite' 'Read'
    }
    $own = Open-Shared "$lockPath.$($want[0])" 'OpenOrCreate' 'ReadWrite' 'Read'
    if (!$own)
    {
        return
    }
    $shared = $null
    try
    {
        # Nobody else has the lock file open, so any label in it is stale.
        $stale = Open-Shared $lockPath 'OpenOrCreate' 'ReadWrite' 'None'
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
        $shared = Open-Shared $lockPath 'OpenOrCreate' 'Read' 'Read'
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
                        if (Test-Conflict $entry)
                        {
                            $entry; break
                        }
                    })
                $expired = $ticket -and !$OnWait -and $clock.Elapsed.TotalSeconds -ge $WaitSeconds
                if ($mode -eq 'Status')
                {
                    $free = !$ahead -and !(Test-Held $lockPath) -and
                    !@($want | Where-Object { Test-Held "$lockPath.$_" }).Count
                    if ($free -and $whole)
                    {
                        $probe = Open-Lease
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
                    return "BUSY $(Get-Holder $ahead)"
                }
                if (!$ahead -and !$expired)
                {
                    $lease = @(Open-Lease)
                    if ($lease.Count)
                    {
                        $description = [ordered]@{owner = $Owner; pid = $PID; startedUtc = [DateTime]::UtcNow.ToString('o') }
                        if (!$whole)
                        {
                            $description.resources = $want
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
                    $what = if ($whole)
                    {
                        'GPU/focus'
                    }
                    elseif ($want[0] -eq 'gpu')
                    {
                        'GPU'
                    }
                    else
                    {
                        'Focus'
                    }
                    throw "$what busy after $WaitSeconds s. $(Get-Holder $ahead)"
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
                    if (!$whole)
                    {
                        $entry.resources = $want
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
