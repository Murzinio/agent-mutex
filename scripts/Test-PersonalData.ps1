#requires -Version 7.0
$ErrorActionPreference = 'Stop'
$patterns = @(
    '[A-Z0-9._%+\-]+@(?!\dx\.)[A-Z0-9.\-]+\.[A-Z]{2,}',
    '[A-Z]:[\\/](?:Users|Documents and Settings)[\\/][^\\/\s]+'
)
# Supply a repository-owner handle through the environment; no personal values are stored here.
$ownerPattern = if ($env:AGENTMUTEX_OWNER_HANDLE)
{
    [regex]::Escape($env:AGENTMUTEX_OWNER_HANDLE)
}
$hits = @()
foreach ($path in (git ls-files))
{
    if (!(Test-Path -LiteralPath $path -PathType Leaf))
    {
        continue
    }
    $bytes = [IO.File]::ReadAllBytes((Resolve-Path -LiteralPath $path).Path)
    if ($bytes -contains 0)
    {
        continue
    }
    $text = [Text.Encoding]::UTF8.GetString($bytes)
    # Third-party license attribution may contain upstream email addresses.
    # Continue scanning this file for profile paths and the owner handle.
    $filePatterns = @(if ($path -ceq 'THIRD-PARTY-NOTICES.md')
        {
            $patterns[1]
        }
        else
        {
            $patterns
        })
    # LICENSE contains the copyright attribution.
    if ($ownerPattern -and $path -cne 'LICENSE')
    {
        $filePatterns += $ownerPattern
    }
    # This repository's URLs legitimately name the owner.
    $scanText = if ($ownerPattern)
    {
        [regex]::Replace($text, "((?:github\.com|raw\.githubusercontent\.com)/)$ownerPattern(?=/agent-mutex(?:[^a-zA-Z0-9_.-]|$))", '${1}owner', 'IgnoreCase')
    }
    else
    {
        $text
    }
    foreach ($pattern in $filePatterns)
    {
        if ([regex]::IsMatch($scanText, $pattern, [Text.RegularExpressions.RegexOptions]::IgnoreCase))
        {
            $hits += $path; break
        }
    }
}
if ($hits.Count)
{
    throw "Personal-data pattern found in: $($hits -join ', ')"
}
'PASS: no personal-data patterns in tracked text files'
