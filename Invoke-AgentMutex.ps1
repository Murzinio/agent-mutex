#requires -Version 7.0
[CmdletBinding(DefaultParameterSetName = 'Status')]
param(
    [Parameter(ParameterSetName = 'Status')][switch]$Status,
    [Parameter(Mandatory, ParameterSetName = 'Queue')][switch]$Queue,
    [Parameter(Mandatory, ParameterSetName = 'Run')][ValidateNotNullOrWhiteSpace()][string]$Owner,
    [Parameter(Mandatory, ParameterSetName = 'Run')][scriptblock]$Run,
    [Parameter(ParameterSetName = 'Run')][ValidateRange(0, 86400)][int]$WaitSeconds = 0,
    [Parameter(ParameterSetName = 'Run')][scriptblock]$OnWait
)
$ErrorActionPreference = 'Stop'
$lockPath = Join-Path $PSScriptRoot 'gpu-focus.lock'
$queuePath = Join-Path $env:LOCALAPPDATA 'AgentMutex\queue'
[void][IO.Directory]::CreateDirectory($queuePath)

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
    $lease = $null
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
                $first = !$line.Count -or ($ticket -and $line[0].id -eq $id)
                $expired = $ticket -and !$OnWait -and $clock.Elapsed.TotalSeconds -ge $WaitSeconds
                if ($first -and !$expired)
                {
                    try
                    {
                        $lease = [IO.File]::Open($lockPath, 'OpenOrCreate', 'ReadWrite', 'Read')
                    }
                    catch [IO.IOException]
                    {
                        if (($_.Exception.HResult -band 0xffff) -ne 32)
                        {
                            throw
                        }
                    }
                    if ($lease)
                    {
                        if ($mode -eq 'Status')
                        {
                            return 'FREE'
                        }
                        $description = [ordered]@{owner = $Owner; pid = $PID; startedUtc = [DateTime]::UtcNow.ToString('o') } | ConvertTo-Json -Compress
                        $bytes = [Text.Encoding]::UTF8.GetBytes($description)
                        $lease.SetLength(0)
                        $lease.Write($bytes, 0, $bytes.Length)
                        $lease.Flush()
                        $admitted = $true
                        return $lease
                    }
                }
                if ($mode -eq 'Status' -or (!$OnWait -and ($expired -or !$WaitSeconds)))
                {
                    $holder = $null
                    try
                    {
                        $holder = Read-LockLabel $lockPath
                    }
                    catch [IO.IOException]
                    {
                    }
                    if (!$holder -and $line.Count)
                    {
                        $holder = @{owner = "Next: $($line[0].owner)"; pid = $line[0].pid; queued = $true } | ConvertTo-Json -Compress
                    }
                    if (!$holder)
                    {
                        $holder = 'owner unavailable'
                    }
                    if ($mode -eq 'Status')
                    {
                        return "BUSY $holder"
                    }
                    throw "GPU/focus busy after $WaitSeconds s. $holder"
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
        if ($lease -and !$admitted)
        {
            $lease.Dispose()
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
$lease = Enter-TestLease 'Run'
if (!$lease)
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
        $lease.SetLength(0)
    }
    finally
    {
        $lease.Dispose()
    }
}
