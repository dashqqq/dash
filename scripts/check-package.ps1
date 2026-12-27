# Checks what `package.ps1` made. Starts only the portable dash.exe, with an empty
# profile in a folder of its own. Never starts the installer.
param([string]$Out = 'target\package', [string]$Dash = '')
$ErrorActionPreference = 'Stop'
$package = Join-Path (Split-Path $PSScriptRoot) $Out
$work = Join-Path ([IO.Path]::GetTempPath()) "dash-package-$PID"
New-Item -ItemType Directory $work | Out-Null
$failed = 0
function Test-That([string]$name, [bool]$good) {
    if ($good) { "ok   $name" } else { "FAIL $name"; $script:failed++ }
}

# Reads what the program asks of Windows' loader, and the libraries it needs.
function Read-Program([string]$path) {
    $b = [IO.File]::ReadAllBytes($path)
    $pe = [BitConverter]::ToInt32($b, 60)
    $sections = $pe + 24 + [BitConverter]::ToUInt16($b, $pe + 20)
    $count = [BitConverter]::ToUInt16($b, $pe + 6)
    function At([int64]$rva) {
        for ($i = 0; $i -lt $count; $i++) {
            $s = $sections + 40 * $i
            $start = [BitConverter]::ToUInt32($b, $s + 12)
            if ($rva -ge $start -and $rva -lt $start + [BitConverter]::ToUInt32($b, $s + 16)) {
                return [int]($rva - $start + [BitConverter]::ToUInt32($b, $s + 20))
            }
        }
        throw "bad address in $path"
    }
    $tables = $pe + 24 + 112
    $config = At ([BitConverter]::ToUInt32($b, $tables + 80))
    $libraries = @()
    $entry = At ([BitConverter]::ToUInt32($b, $tables + 8))
    while ($name = [BitConverter]::ToUInt32($b, $entry + 12)) {
        $from = At $name
        $libraries += [Text.Encoding]::ASCII.GetString($b, $from, [Array]::IndexOf($b, [byte]0, $from) - $from).ToLower()
        $entry += 20
    }
    @{ OnlyWindows = [BitConverter]::ToUInt16($b, $config + 78) -eq 0x800; Libraries = $libraries }
}

try {
    foreach ($line in Get-Content (Join-Path $package 'SHA256SUMS.txt')) {
        $hash, $name = $line -split '  '
        $real = (Get-FileHash (Join-Path $package $name) -Algorithm SHA256).Hash.ToLower()
        Test-That "hash of $name" ($hash -eq $real)
    }
    $zip = Get-Item (Join-Path $package '*-portable.zip')
    Expand-Archive $zip $work
    $folder = Join-Path $work 'dash'
    $files = (Get-ChildItem $folder).Name | Sort-Object
    Test-That 'the zip holds only what it should' ("$files" -eq 'dash.exe INSTALL.txt LICENSE-APACHE LICENSE-MIT PRIVACY.txt THIRD-PARTY-NOTICES.txt')

    foreach ($file in 'INSTALL.txt', 'PRIVACY.txt') {
        $links = Select-String (Join-Path $folder $file) -Pattern '\]\((?!http)|docs/|\.md\b'
        Test-That "$file names only files that are in the package" (-not $links)
    }
    $program = Join-Path $folder 'dash.exe'
    if ($Dash) { Test-That 'it is that dash.exe' ((Get-FileHash $program).Hash -eq (Get-FileHash $Dash).Hash) }
    $dash = $program
    $programs = @($dash) + (Get-Item (Join-Path $package '*-setup.exe')).FullName
    foreach ($program in $programs) {
        $name = Split-Path $program -Leaf
        $read = Read-Program $program
        Test-That "$name takes Windows' files only from Windows" $read.OnlyWindows
        $missing = $read.Libraries | Where-Object { $_ -notlike 'api-ms-win-*' -and -not (Test-Path "$env:SystemRoot\System32\$_") }
        Test-That "$name needs nothing that Windows lacks" (-not $missing -and -not ($read.Libraries -match 'vcruntime|msvcp'))
    }

    # Neither the name of the user nor the folders of this PC.
    $private = @($env:USERNAME, $env:USERPROFILE, (Split-Path $PSScriptRoot)) | ForEach-Object { $_; $_ -replace '\\', '/' } | Sort-Object -Unique
    foreach ($file in @(Get-ChildItem $folder -File) + (Get-Item (Join-Path $package '*-setup.exe'))) {
        $bytes = [IO.File]::ReadAllBytes($file.FullName)
        $one = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
        $two = [Text.Encoding]::Unicode.GetString($bytes) + [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
        $found = $private | Where-Object { $one.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 -or $two.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
        Test-That "$($file.Name) names nobody and no folder of this PC" (-not $found)
    }

    # False libraries beside dash.exe. If one is used, dash does not start.
    foreach ($name in (Read-Program $dash).Libraries + 'version.dll', 'dbghelp.dll', 'cryptbase.dll', 'uxtheme.dll', 'webview2loader.dll', 'mfplat.dll', 'mfreadwrite.dll', 'amsi.dll', 'dcomp.dll', 'd3d11.dll', 'dxgi.dll', 'dwrite.dll', 'winhttp.dll', 'urlmon.dll', 'wintypes.dll') {
        if ($name -notlike 'api-ms-win-*') { Set-Content (Join-Path $folder $name) 'not a library' }
    }
    # So that a failure shows no window.
    $kernel = Add-Type -Name Kernel -Namespace Dash -PassThru -MemberDefinition '[DllImport("kernel32.dll")] public static extern uint SetErrorMode(uint mode);'
    [void]$kernel::SetErrorMode(3)
    $info = New-Object Diagnostics.ProcessStartInfo $dash, "--mute --status --control --profile `"$work\profile`""
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    $process = [Diagnostics.Process]::Start($info)
    $seen = $process.StandardOutput.ReadLineAsync()
    Test-That 'false libraries beside dash.exe are not used' ($seen.Wait(20000) -and $seen.Result)
    if (-not $process.HasExited) { $process.StandardInput.WriteLine('quit') }
    Test-That 'it closes by itself' ($process.WaitForExit(20000) -and $process.ExitCode -eq 0)
    if (-not $process.HasExited) { $process.Kill() }
} finally {
    Start-Sleep 2
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
if ($failed) { throw "$failed checks failed" }
'all checks passed'
