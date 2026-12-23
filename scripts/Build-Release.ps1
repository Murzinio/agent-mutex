#requires -Version 7.0
param([string]$OutputDirectory = (Join-Path $PSScriptRoot '../dist-release'), [string]$Tag = 'v1.1.0')
$ErrorActionPreference = 'Stop'
if ($Tag -notmatch '^v[0-9A-Za-z][0-9A-Za-z.+-]*$')
{
    throw 'Invalid release tag'
}
$root = Split-Path $PSScriptRoot -Parent
$output = [IO.Path]::GetFullPath($OutputDirectory)
$name = "AgentMutex-$Tag-windows-x64"
$stage = Join-Path $output $name
$zip = Join-Path $output "$name.zip"
New-Item -ItemType Directory -Force $output | Out-Null
if (Test-Path $stage)
{
    throw "Remove existing staging directory first: $stage"
}
if (Test-Path $zip)
{
    throw "Remove existing archive first: $zip"
}
function Invoke-Checked
{
    & $args[0] @($args[1..($args.Length - 1)]); if ($LASTEXITCODE -ne 0)
    {
        throw "Command failed: $($args[0])"
    }
}
# Map local source paths before compiling, including registry and toolchain sources.
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
$mapPaths = @($root, $env:CARGO_HOME, $env:RUSTUP_HOME, $env:USERPROFILE) | Where-Object { $_ } | Sort-Object { $_.Length } -Descending -Unique
$flags = @()
if ($oldFlags)
{
    $flags += $oldFlags
}
foreach ($path in $mapPaths)
{
    $flags += "--remap-path-prefix=$path=/source"
}
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
Push-Location $root
try
{
    Invoke-Checked cargo build --release --locked -p agentmutex
    Push-Location ui
    try
    {
        Invoke-Checked npm.cmd ci; Invoke-Checked cargo tauri build --no-bundle '--' --locked
    }
    finally
    {
        Pop-Location
    }
    New-Item -ItemType Directory $stage | Out-Null
    $files = @('Invoke-AgentMutex.ps1', 'Reserve-PC.ps1', 'LockPosition.ps1', 'Launch-AgentMutex.ps1', 'LICENSE', 'README.md', 'CHANGELOG.md', 'THIRD-PARTY-NOTICES.md')
    foreach ($file in $files)
    {
        Copy-Item (Join-Path $root $file) $stage
    }
    # Resolve relative documentation links and images in the packaged copy.
    $readme = Join-Path $stage 'README.md'
    $content = Get-Content -Raw -LiteralPath $readme
    $content = [regex]::Replace($content, '(!?\[[^\]]*\]\()((?:(?:assets|docs)/|CONTRIBUTING\.md|SECURITY\.md)[^)]*)(\))', {
            param($m)
            $base = if ($m.Groups[1].Value.StartsWith('!'))
            {
                'https://raw.githubusercontent.com/Murzinio/agent-mutex/'
            }
            else
            {
                'https://github.com/Murzinio/agent-mutex/blob/'
            }
            "$($m.Groups[1].Value)$base$Tag/$($m.Groups[2].Value)$($m.Groups[3].Value)"
        })
    $content = [regex]::Replace($content, '(?<=src=")[^" ]+|(?<=srcset=")[^" ]+', {
            param($m)
            if ($m.Value -match '^(assets|docs)/')
            {
                "https://raw.githubusercontent.com/Murzinio/agent-mutex/$Tag/$($m.Value)"
            }
            else
            {
                $m.Value
            }
        })
    Set-Content -LiteralPath $readme -Value $content -Encoding utf8NoBOM -NoNewline
    foreach ($file in @('agentmutex.exe', 'agentmutex-ui.exe'))
    {
        Copy-Item (Join-Path $root "target/release/$file") $stage
    }
    $forbidden = @($root, $env:USERPROFILE)
    if ($env:USERNAME -and $env:SystemDrive)
    {
        $forbidden += (Join-Path $env:SystemDrive "Users/$env:USERNAME")
    }
    foreach ($file in @('agentmutex.exe', 'agentmutex-ui.exe'))
    {
        $bytes = [IO.File]::ReadAllBytes((Join-Path $stage $file))
        $binary = [Text.Encoding]::Latin1.GetString($bytes)
        foreach ($path in ($forbidden | Where-Object { $_ } | Select-Object -Unique))
        {
            foreach ($variant in @($path, $path.Replace('\', '/')))
            {
                foreach ($encoding in @([Text.Encoding]::UTF8, [Text.Encoding]::Unicode))
                {
                    $pattern = [Text.Encoding]::Latin1.GetString($encoding.GetBytes($variant))
                    if ($binary.IndexOf($pattern, [StringComparison]::OrdinalIgnoreCase) -ge 0)
                    {
                        throw "Build path found in $file"
                    }
                }
            }
        }
    }
    Compress-Archive -Path $stage -DestinationPath $zip
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try
    {
        $actual = @($archive.Entries | Where-Object { $_.Name } | ForEach-Object { $_.FullName.Replace('\', '/') } | Sort-Object)
        $expected = @(($files + @('agentmutex.exe', 'agentmutex-ui.exe')) | ForEach-Object { "$name/$_" } | Sort-Object)
        if (Compare-Object $actual $expected)
        {
            throw 'Unexpected archive contents'
        }
    }
    finally
    {
        $archive.Dispose()
    }
    $sums = @($zip, (Join-Path $stage 'agentmutex.exe'), (Join-Path $stage 'agentmutex-ui.exe')) | ForEach-Object {
        $relative = if ($_ -eq $zip)
        {
            Split-Path $_ -Leaf
        }
        else
        {
            "$name/$(Split-Path $_ -Leaf)"
        }
        "$( (Get-FileHash -Algorithm SHA256 $_).Hash.ToLowerInvariant() )  $relative"
    }
    $sums | Set-Content -Encoding utf8NoBOM (Join-Path $output 'SHA256SUMS.txt')
    $sums
}
finally
{
    Pop-Location; $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
}
