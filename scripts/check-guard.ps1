# Tries `guard.ps1` with folders that it makes itself. Starts nothing.
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'guard.ps1')
$all = Join-Path ([IO.Path]::GetTempPath()) "dash-guard-$PID"
$real = "$all\Local\dash"
foreach ($it in "$real\prototype", "$all\tests\one") { [void](New-Item -ItemType Directory $it) }
$script:failed = 0; $script:done = 0
function Test-Guard([bool]$allowed, [string]$name, [hashtable]$with) {
    $script:done++
    $said = 'allowed'
    try { Assert-TestProfile @with } catch { $said = $_.Exception.Message }
    if (($said -eq 'allowed') -eq $allowed) { "ok   $name" } else { "FAIL $name ($said)"; $script:failed++ }
}
try {
    $made = @{ Real = $real, "$all\Local\Programs\dash"; Tests = "$all\tests" }
    Test-Guard $true 'one for tests' ($made + @{ Folder = "$all\tests\one" })
    Test-Guard $true 'a new one for tests' ($made + @{ Folder = "$all\tests\new\data" })
    Test-Guard $true 'a made-up user' ($made + @{ Local = "$all\tests\one" })
    Test-Guard $false 'none' $made
    Test-Guard $false 'an empty one' ($made + @{ Folder = '' })
    Test-Guard $false 'an option in its place' ($made + @{ Folder = '--mute' })
    Test-Guard $false 'not a whole path' ($made + @{ Folder = 'one' })
    Test-Guard $false 'the real one' ($made + @{ Folder = "$real\prototype" })
    Test-Guard $false 'its folder' ($made + @{ Folder = $real })
    Test-Guard $false 'a folder around it' ($made + @{ Folder = "$all\Local" })
    Test-Guard $false 'a new folder in it' ($made + @{ Folder = "$real\new" })
    Test-Guard $false 'in other letters' ($made + @{ Folder = "$all\LOCAL\Dash\Prototype" })
    Test-Guard $false 'with ".."' ($made + @{ Folder = "$all\tests\missing\..\..\Local\dash\prototype" })
    Test-Guard $false 'the real user' ($made + @{ Local = "$all\Local" })
    Test-Guard $false 'somewhere else' ($made + @{ Folder = "$all\elsewhere" })
    Test-Guard $false 'the folder of all tests' ($made + @{ Folder = "$all\tests" })
    [void](New-Item -ItemType Junction "$all\tests\link" -Target $real)
    Test-Guard $false 'a link to it' ($made + @{ Folder = "$all\tests\link\prototype" })
    Test-Guard $false 'a new folder behind a link' ($made + @{ Folder = "$all\tests\link\new" })
    # The real folders of this account: only names are asked for, nothing in them is opened.
    $usual = "$([Dash.Whole]::Local())\dash\prototype"
    Test-Guard $false 'the dash of this account' @{ Folder = $usual }
    $kept = $env:LOCALAPPDATA
    $env:LOCALAPPDATA = "$all\tests\one"
    Test-Guard $false 'the same, with another LOCALAPPDATA' @{ Folder = $usual }
    $env:LOCALAPPDATA = $kept
    Test-Guard $true 'a folder in TEMP' @{ Folder = "$all\tests\one" }
} finally {
    # The link first, so that nothing is followed.
    if (Test-Path "$all\tests\link") { [IO.Directory]::Delete("$all\tests\link") }
    Remove-Item $all -Recurse -Force
}
if ($script:failed) { throw "$script:failed of $script:done checks failed" }
"all $script:done checks passed"
