# Builds the portable zip and the installer into target\package, or another folder. Runs neither.
# The folder is emptied first. With -Dash, that dash.exe goes in, and only the installer is built,
# in a folder of its own.
param([string]$Out = 'target\package', [string]$Dash = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
$out = Join-Path $root $Out
if ($out -notlike (Join-Path $root 'target\*')) { throw 'the folder must be in target' }
. (Join-Path $PSScriptRoot 'release-flags.ps1')
$files = Join-Path $out 'dash'
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory $files | Out-Null

function Invoke-Cargo {
    & cargo @args
    if ($LASTEXITCODE -ne 0) { throw "cargo $args failed" }
}

# So that every editor of Windows shows it well.
function Copy-Text([string]$from, [string]$to) {
    $text = [IO.File]::ReadAllText((Join-Path $root $from)) -replace "`r?`n", "`r`n"
    [IO.File]::WriteAllText($to, $text, (New-Object Text.UTF8Encoding $true))
}

$env:DASH_PAYLOAD = $null
# Only for tests: another place in the registry.
$env:DASH_TEST_ENTRY = $null
if ($Dash) {
    $built = Join-Path $root 'target\setup-build'
    $env:CARGO_TARGET_DIR = $built
    Invoke-Cargo build --release --locked -p setup
} else {
    $built = Join-Path $root 'target'
    # All of it, as `release.ps1` does. Otherwise another dash.exe comes out than the tested one.
    Invoke-Cargo build --release --locked
    $Dash = 'target\release\dash.exe'
}
$built = Join-Path $built 'release'
Copy-Item $Dash (Join-Path $files 'dash.exe')
(Get-Item (Join-Path $files 'dash.exe')).IsReadOnly = $false
Copy-Item LICENSE-APACHE, LICENSE-MIT $files
Copy-Text INSTALL.txt (Join-Path $files 'INSTALL.txt')
Copy-Text PRIVACY.md (Join-Path $files 'PRIVACY.txt')

# The licences of everything that is built into dash.exe.
$metadata = (& cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc) -join '' | ConvertFrom-Json
$packages = @{}
foreach ($package in $metadata.packages) { $packages["$($package.name) $($package.version)"] = $package }
$used = & cargo tree --locked -p app -p setup --edges normal --target x86_64-pc-windows-msvc --prefix none --format '{p}' |
    ForEach-Object { if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique
$text = New-Object System.Text.StringBuilder
[void]$text.AppendLine("dash contains the following software. Each part is used under the licence named here.`r`n")
$seen = @{}
$missing = @()
foreach ($name in $used) {
    $package = $packages[$name]
    $changed = $package.manifest_path -like '*\vendor\*'
    if (-not $package.source -and -not $changed) { continue }  # Part of dash itself.
    [void]$text.AppendLine(('=' * 78))
    [void]$text.AppendLine("$name`r`nLicence: $($package.license)`r`nSource: $($package.repository)")
    if ($changed) { [void]$text.AppendLine('Changed by the dash project: see DASH-CHANGES.md in its folder of the source code.') }
    $folder = Split-Path $package.manifest_path
    $found = Get-ChildItem $folder -File | Where-Object { $_.Name -match '^(licen[sc]e|copying|notice|unlicense|copyright)' }
    if (-not $found) {
        # Some packages leave it out. It is here from their official source, for this version only.
        $kept = Join-Path $PSScriptRoot "licences\$($package.name)-$($package.version)"
        if (Test-Path $kept) {
            $found = Get-ChildItem $kept -File
            # Some of these texts name nobody.
            $authors = ($package.authors -replace '\s*<[^>]*>', '') -join ', '
            if ($authors) { [void]$text.AppendLine("Authors, as the package names them: $authors") }
        } else { $missing += $name }
    }
    foreach ($file in $found) {
        $content = [IO.File]::ReadAllText($file.FullName).Trim()
        $key = $content -replace '\s+', ' '
        if ($seen.ContainsKey($key)) {
            [void]$text.AppendLine("`r`n$($file.Name): the same text as under $($seen[$key])")
        } else {
            $seen[$key] = $name
            [void]$text.AppendLine("`r`n--- $($file.Name) ---`r`n$content")
        }
    }
}
[void]$text.AppendLine("`r`n" + ('=' * 78))
if ($missing) { throw "no licence text, look in their official source: $($missing -join ', ')" }
[void]$text.AppendLine("The text field of dash (crates/ui/src/text_input.rs) is adapted from GPUI's examples/input.rs.`r`nCopyright Zed Industries, Inc. Licence: Apache-2.0 only, see gpui above. Changed by the dash project.")
$shaders = Join-Path $PSScriptRoot 'licences\gpui-shaders'
[void]$text.AppendLine("`r`n" + ('=' * 78) + "`r`nTwo pieces of drawing code inside gpui_renderer_d3d11 (shaders.hlsl)")
foreach ($piece in @('Slug, by Eric Lengyel', 'https://github.com/EricLengyel/Slug', 'slug-LICENSE-MIT'), @('Windows Terminal, by Microsoft', 'https://github.com/microsoft/terminal', 'terminal-LICENSE')) {
    [void]$text.AppendLine("`r`n$($piece[0])`r`nLicence: MIT`r`nSource: $($piece[1])`r`n`r`n--- $($piece[2]) ---`r`n" + [IO.File]::ReadAllText((Join-Path $shaders $piece[2])).Trim())
}
[void]$text.AppendLine("`r`n" + ('=' * 78))
$rust = (& rustc -V) -replace '^rustc (\S+).*', '$1'
[void]$text.AppendLine("Rust's standard library $rust, which is built into every Rust program`r`nCopyright: The Rust Project Developers (see https://thanks.rust-lang.org)`r`nLicence: MIT OR Apache-2.0. The text of Apache-2.0 is in LICENSE-APACHE.`r`nSource: https://github.com/rust-lang/rust`r`nIts Unicode tables: Copyright 1991-2024 Unicode, Inc. Licence: Unicode-3.0, text above.")
[void]$text.AppendLine("`r`n" + ('=' * 78))
[void]$text.AppendLine("`r`nSQLite is in the public domain. dash does not contain uBlock Origin Lite.")
[void]$text.AppendLine("`r`n" + ('=' * 78) + "`r`nMicrosoft WebView2 loader`r`n")
[void]$text.AppendLine([IO.File]::ReadAllText((Join-Path $PSScriptRoot 'webview2-loader-license.txt')))
[IO.File]::WriteAllText((Join-Path $files 'THIRD-PARTY-NOTICES.txt'), $text.ToString())

$version = ($metadata.packages | Where-Object { $_.name -eq 'app' }).version
$zip = Join-Path $out "dash-$version-portable.zip"
# Not Compress-Archive: it writes names with a backslash, which some programs do not understand.
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::Open($zip, 'Create')
foreach ($file in Get-ChildItem $files -File) {
    # A zip has times without a time zone. These are UTC.
    $file.LastWriteTime = [DateTime]::SpecifyKind([DateTime]::UtcNow, 'Local')
    [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, "dash/$($file.Name)", 'Optimal')
}
$archive.Dispose()

$payload = Join-Path $out 'payload'
Copy-Item $files $payload -Recurse
Copy-Item (Join-Path $built 'dash-uninstall.exe') $payload
# For `check-package.ps1`, which can't take it out of the setup again. It is not given to anyone.
[void](New-Item -ItemType Directory -Force (Join-Path $out 'for-check'))
Copy-Item (Join-Path $built 'dash-uninstall.exe') (Join-Path $out 'for-check')
$env:DASH_PAYLOAD = $payload
Invoke-Cargo build --release --locked -p setup --bin dash-setup
$env:DASH_PAYLOAD = $null
$env:CARGO_TARGET_DIR = $null
$setup = Join-Path $out "dash-$version-setup.exe"
Copy-Item (Join-Path $built 'dash-setup.exe') $setup
Remove-Item $payload -Recurse -Force

Copy-Item (Join-Path $files 'INSTALL.txt') $out
Remove-Item $files -Recurse -Force
Get-FileHash $setup, $zip, (Join-Path $out 'INSTALL.txt') -Algorithm SHA256 |
    ForEach-Object { "$($_.Hash.ToLower())  $(Split-Path $_.Path -Leaf)" } |
    Set-Content (Join-Path $out 'SHA256SUMS.txt') -Encoding ascii
Get-ChildItem $out -File | Select-Object Name, Length
