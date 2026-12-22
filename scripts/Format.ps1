#requires -Version 7.0
param([switch]$Check)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
$nightly = 'nightly-2026-12-01'
if (-not ((rustup toolchain list) -match "^$nightly-"))
{
    throw "Install Rust formatter: rustup toolchain install $nightly --profile minimal --component rustfmt"
}
if (-not (Get-Module -ListAvailable PSScriptAnalyzer | Where-Object Version -eq ([version]'1.24.0')))
{
    throw 'Install PowerShell formatter: Install-Module PSScriptAnalyzer -RequiredVersion 1.24.0 -Scope CurrentUser'
}
Import-Module PSScriptAnalyzer -RequiredVersion 1.24.0
if (-not (Test-Path ui/node_modules/.bin/eslint.cmd))
{
    throw 'Install UI formatters: Set-Location ui; npm ci; Set-Location ..'
}
Push-Location ui
try
{
    & npm ls --depth=0 --silent 2>$null | Out-Null
    if ($LASTEXITCODE -ne 0)
    {
        throw 'Install UI formatters: Set-Location ui; npm ci; Set-Location ..'
    }
}
finally
{
    Pop-Location
}
$failed = $false
$psFiles = @(git ls-files '*.ps1')
if ($LASTEXITCODE -ne 0)
{
    throw 'git ls-files failed'
}
foreach ($file in $psFiles)
{
    $path = Join-Path $root $file
    $bytes = [IO.File]::ReadAllBytes($path)
    $stream = [IO.StreamReader]::new($path, $true)
    try
    {
        $source = $stream.ReadToEnd(); $encoding = $stream.CurrentEncoding
    }
    finally
    {
        $stream.Dispose()
    }
    $formatted = Invoke-Formatter -ScriptDefinition $source -Settings (Join-Path $PSScriptRoot 'FormatterSettings.psd1')
    if ($source.Contains("`r`n"))
    {
        $formatted = $formatted -replace "(?<!`r)`n", "`r`n"
    }
    # Remove whitespace only outside tokens, preserving multiline strings and comments.
    $protectedTokens = $null
    $protectedErrors = $null
    [void][Management.Automation.Language.Parser]::ParseInput($formatted, [ref]$protectedTokens, [ref]$protectedErrors)
    if ($protectedErrors.Count)
    {
        throw "PowerShell parse error: $file"
    }
    $matches = [regex]::Matches($formatted, '[ \t]+(?=\r?$)', [Text.RegularExpressions.RegexOptions]::Multiline)
    for ($i = $matches.Count - 1; $i -ge 0; $i--)
    {
        $match = $matches[$i]
        $insideToken = @($protectedTokens | Where-Object { $_.Extent.StartOffset -lt ($match.Index + $match.Length) -and $_.Extent.EndOffset -gt $match.Index }).Count -gt 0
        if (-not $insideToken)
        {
            $formatted = $formatted.Remove($match.Index, $match.Length)
        }
    }
    $beforeTokens = $null; $beforeErrors = $null; $afterTokens = $null; $afterErrors = $null
    [void][Management.Automation.Language.Parser]::ParseInput($source, [ref]$beforeTokens, [ref]$beforeErrors)
    [void][Management.Automation.Language.Parser]::ParseInput($formatted, [ref]$afterTokens, [ref]$afterErrors)
    $a = @($beforeTokens | Where-Object Kind -NotIn NewLine, LineContinuation | ForEach-Object { "$($_.Kind):$($_.Text)" })
    $b = @($afterTokens | Where-Object Kind -NotIn NewLine, LineContinuation | ForEach-Object { "$($_.Kind):$($_.Text)" })
    if ($beforeErrors.Count -or $afterErrors.Count -or @(Compare-Object $a $b -SyncWindow 0 -CaseSensitive).Count)
    {
        throw "PowerShell parse or token mismatch: $file"
    }
    if ($source -cne $formatted)
    {
        if ($Check)
        {
            Write-Output $file; $failed = $true
        }
        else
        {
            $preamble = $encoding.GetPreamble()
            $hasBom = $preamble.Length -gt 0 -and $bytes.Length -ge $preamble.Length
            for ($i = 0; $hasBom -and $i -lt $preamble.Length; $i++)
            {
                if ($bytes[$i] -ne $preamble[$i])
                {
                    $hasBom = $false
                }
            }
            $body = $encoding.GetBytes($formatted)
            if ($hasBom)
            {
                $body = $preamble + $body
            }
            [IO.File]::WriteAllBytes($path, $body)
        }
    }
}
if ($Check)
{
    & cargo "+$nightly" fmt --all -- --check
}
else
{
    & cargo "+$nightly" fmt --all
}
if ($LASTEXITCODE -ne 0)
{
    $failed = $true
}
Push-Location ui
try
{
    if ($Check)
    {
        & node format.mjs --check
    }
    else
    {
        & node format.mjs
    }
    if ($LASTEXITCODE -ne 0)
    {
        $failed = $true
    }
}
finally
{
    Pop-Location
}
if ($failed)
{
    exit 1
}
