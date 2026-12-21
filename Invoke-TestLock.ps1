#requires -Version 7.0
# Deprecated alias for Invoke-AgentMutex.ps1, kept so existing agent prompts keep working.
[CmdletBinding()]
param(
    [switch]$Status,
    [switch]$Queue,
    [string]$Owner,
    [scriptblock]$Run,
    [int]$WaitSeconds,
    [scriptblock]$OnWait
)
& "$PSScriptRoot/Invoke-AgentMutex.ps1" @PSBoundParameters
