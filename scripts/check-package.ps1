# Checks what `package.ps1` made. Starts the portable dash.exe with an empty profile in a folder of
# its own, and the setup on a desktop that nobody sees, in throwaway folders. Nothing is pressed
# in it, so it installs nothing.
# With -ForTests, a dash that trusts the test key for updates is accepted.
# It counts its checks. One that could not run is a failure, not a pass.
param([string]$Out = 'target\package', [string]$Dash = '', [switch]$ForTests)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'guard.ps1')
$Dash0 = $Dash
$package = Join-Path (Split-Path $PSScriptRoot) $Out
$work = Join-Path ([IO.Path]::GetTempPath()) "dash-package-$PID"
New-Item -ItemType Directory $work | Out-Null
$failed = 0
$done = 0
function Test-That([string]$name, [bool]$good) {
    $script:done++
    if ($good) { "ok   $name" } else { "FAIL $name"; $script:failed++ }
}

Add-Type @'
using System; using System.Collections.Generic; using System.IO; using System.Runtime.InteropServices; using System.Text;
namespace Dash {
// What a program or library asks of Windows' loader: what it needs at the start and later, and the
// libraries that it passes its functions on to.
public class Program {
    byte[] b; int tables, sections, count;
    public bool OnlyWindows; public List<string> Start, Later, PassesTo = new List<string>();
    static Dictionary<string, Program> all = new Dictionary<string, Program>();
    public static Program Read(string path) {
        Program it;
        if (!all.TryGetValue(path, out it)) all[path] = it = new Program(File.ReadAllBytes(path));
        return it;
    }
    int Int(int at) { return BitConverter.ToInt32(b, at); }
    int At(int rva) {
        for (int i = 0; i < count; i++) {
            int s = sections + 40 * i, from = Int(s + 12);
            if (rva >= from && rva < from + Math.Max(Int(s + 16), Int(s + 8))) return rva - from + Int(s + 20);
        }
        throw new Exception("a bad address");
    }
    string Word(int rva) { int at = At(rva); return Encoding.ASCII.GetString(b, at, Array.IndexOf(b, (byte)0, at) - at); }
    List<string> Names(int table, int size, int place) {
        var names = new List<string>(); int rva = Int(tables + 8 * table);
        if (rva != 0) for (int e = At(rva); Int(e + place) != 0; e += size) names.Add(Word(Int(e + place)).ToLower());
        return names;
    }
    Program(byte[] bytes) {
        b = bytes; int pe = Int(60);
        if (BitConverter.ToUInt16(b, pe + 24) != 0x20b) throw new Exception("not a program of 64 bit");
        tables = pe + 136; sections = pe + 24 + BitConverter.ToUInt16(b, pe + 20); count = BitConverter.ToUInt16(b, pe + 6);
        Start = Names(1, 20, 12); Later = Names(13, 32, 4);
        int config = Int(tables + 80);
        OnlyWindows = config != 0 && BitConverter.ToUInt16(b, At(config) + 78) == 0x800;
        int from = Int(tables), end = from + Int(tables + 4);
        if (from == 0) return;
        int e2 = At(from), functions = Int(e2 + 20), list = functions == 0 ? 0 : At(Int(e2 + 28));
        for (int i = 0; i < functions; i++) {
            int rva = Int(list + 4 * i);
            // An address inside this table is not a function, but the name of one in another library.
            if (rva < from || rva >= end) continue;
            string name = Word(rva); name = name.Substring(0, name.LastIndexOf('.')).ToLower();
            if (!name.EndsWith(".dll")) name += ".dll";
            if (!PassesTo.Contains(name)) PassesTo.Add(name);
        }
    }
}
// Starts a program on a desktop that nobody sees.
public class Hidden {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct Info { public int size; public string a, desktop, title; public int x, y, w, h, cw, ch, fill, flags; public short show, b; public IntPtr c, i, o, e; }
    [StructLayout(LayoutKind.Sequential)] struct Made { public IntPtr process, thread; public int pid, tid; }
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr CreateDesktopW(string name, IntPtr a, IntPtr b, int flags, uint access, IntPtr c);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string path, StringBuilder line, IntPtr a, IntPtr b, bool inherit, uint flags, IntPtr environment, string folder, ref Info info, out Made made);
    [DllImport("kernel32")] public static extern uint SetErrorMode(uint mode);
    [DllImport("kernel32")] static extern bool CloseHandle(IntPtr it);
    static IntPtr desktop;
    public static int Start(string path, string folder) {
        if (desktop == IntPtr.Zero) desktop = CreateDesktopW("dash-package", IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero);
        if (desktop == IntPtr.Zero) throw new Exception("no desktop");
        var info = new Info(); info.size = Marshal.SizeOf(info); info.desktop = "winsta0\\dash-package"; Made made;
        if (!CreateProcessW(path, new StringBuilder("\"" + path + "\""), IntPtr.Zero, IntPtr.Zero, false, 0, IntPtr.Zero, folder, ref info, out made)) throw new Exception("not started");
        CloseHandle(made.thread); CloseHandle(made.process); return made.pid;
    }
}
}
'@

function Test-Own([string]$name) { $name -notmatch '^(api|ext)-ms-' }
# These libraries come from a list that Windows keeps in memory, with all that they ask for. It never
# looks for them in the folder of a program.
$values = (Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Session Manager\KnownDLLs').PSObject.Properties
$known = @('ntdll.dll', 'kernelbase.dll') + @($values | Where-Object { $_.Value -like '*.dll' } | ForEach-Object { $_.Value.ToLower() })
# Libraries of Windows, and everything that they ask for or pass their functions on to.
function Get-Below([string[]]$names, $seen, [hashtable]$askedBy) {
    foreach ($name in $names) {
        $path = "$env:SystemRoot\System32\$name"
        if (-not (Test-Own $name) -or -not $seen.Add($name) -or -not (Test-Path $path)) { continue }
        $read = [Dash.Program]::Read($path)
        $next = @($read.Start) + @($read.PassesTo) | Where-Object { $_ -and (Test-Own $_) }
        if ($askedBy) { foreach ($it in $next) { if (-not $askedBy[$it]) { $askedBy[$it] = $name } } }
        Get-Below $next $seen $askedBy
    }
}
$safe = New-Object 'Collections.Generic.HashSet[string]'
Get-Below $known $safe $null

# An empty file for every library that Windows has. If one of them is taken, the program ends at once.
function Add-FalseFiles([string]$folder) {
    foreach ($file in [IO.Directory]::GetFiles("$env:SystemRoot\System32", '*.dll')) {
        [IO.File]::WriteAllBytes((Join-Path $folder ([IO.Path]::GetFileName($file))), [byte[]]@())
    }
}
# Every library of Windows in this process comes from Windows' folder, and none from beside it.
function Test-Loaded([string]$name, $process, [string]$folder) {
    $process.Refresh()
    $paths = @($process.Modules | ForEach-Object { $_.FileName } | Where-Object { $_ -like '*.dll' -or $_ -like '*.drv' } | Sort-Object)
    foreach ($path in $paths) { "     $path" }
    $wrong = @($paths | Where-Object {
        $_ -notlike "$env:SystemRoot\*" -and ($_ -like "$folder\*" -or (Test-Path "$env:SystemRoot\System32\$(Split-Path $_ -Leaf)"))
    })
    Test-That "$name has $($paths.Count) libraries, and those of Windows are from Windows$(foreach ($it in $wrong) { ", not $it" })" ($paths.Count -gt 20 -and -not $wrong)
}

try {
    $sums = @(Get-Content (Join-Path $package 'SHA256SUMS.txt'))
    foreach ($line in $sums) {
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
    $words = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes($dash))
    $hasTestKey = $words -match '(?m)^test [0-9a-f]{128}'
    $hasKey = $words -match '(?m)^[0-9a-f]{128}\r?$'
    if ($ForTests) { "note it trusts the test key: $hasTestKey. Not for other people" }
    else { Test-That 'it trusts only the real keys for updates (docs/UPDATES.md)' ($hasKey -and -not $hasTestKey) }
    # The setup carries the uninstaller packed. This is the one that `package.ps1` put into it.
    if ($ForTests) { 'note the uninstaller is not looked at, because it is one for tests' }
    else {
        $remover = Join-Path $package 'for-check\dash-uninstall.exe'
        if (-not (Test-Path $remover)) { $remover = Join-Path (Split-Path $PSScriptRoot) 'target\setup-build\release\dash-uninstall.exe' }
        if (Test-Path $remover) { $programs += $remover }
        else { "     there is no dash-uninstall.exe in $Out\for-check or in target\setup-build\release" }
    }
    foreach ($program in $programs) {
        $name = Split-Path $program -Leaf
        $read = [Dash.Program]::Read($program)
        Test-That "$name takes Windows' files only from Windows" $read.OnlyWindows
        # The program asks Windows only for Windows' own. But what it gets asks for others in turn,
        # or passes its functions on to them.
        $early = @($read.Start | Where-Object { (Test-Own $_) -and $_ -notin $known })
        Test-That "$name starts only with libraries that Windows protects$(foreach ($it in $early) { ", not $it" })" (-not $early)
        $askedBy = @{}
        Get-Below $read.Start (New-Object 'Collections.Generic.HashSet[string]') $askedBy
        $beside = @($askedBy.Keys | Where-Object { -not $safe.Contains($_) } | Sort-Object)
        Test-That "$name starts with nothing that could lie beside it$(foreach ($it in $beside) { ", $it for $($askedBy[$it])" })" (-not $beside)
        $all = @($read.Start) + @($read.Later) | Where-Object { $_ }
        $missing = $all | Where-Object { (Test-Own $_) -and -not (Test-Path "$env:SystemRoot\System32\$_") }
        Test-That "$name needs nothing that Windows lacks" (-not $missing -and -not ($all -match 'vcruntime|msvcp'))
    }

    # Neither the name of the user nor the folders of this PC.
    $private = @($env:USERNAME, $env:USERPROFILE, (Split-Path $PSScriptRoot)) | ForEach-Object { $_; $_ -replace '\\', '/' } | Sort-Object -Unique
    $given = @(Get-ChildItem $folder -File) + (Get-Item (Join-Path $package '*-setup.exe'))
    foreach ($file in $given) {
        $bytes = [IO.File]::ReadAllBytes($file.FullName)
        $one = [Text.Encoding]::GetEncoding(28591).GetString($bytes)
        if ($file.Name -like '*setup.exe' -or $file.Name -like '*uninstall.exe') { Test-That "$($file.Name) is not one for tests" ($one.IndexOf('dash-tests') -lt 0) }
        $two = [Text.Encoding]::Unicode.GetString($bytes) + [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
        $found = $private | Where-Object { $one.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 -or $two.IndexOf($_, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
        Test-That "$($file.Name) names nobody and no folder of this PC" (-not $found)
    }

    # So that a failure shows no window.
    [void][Dash.Hidden]::SetErrorMode(3)
    Add-FalseFiles $folder
    "     $(@(Get-ChildItem $folder -Filter *.dll).Count) empty files with the names of Windows' libraries lie beside dash.exe"
    $info = New-Object Diagnostics.ProcessStartInfo $dash, "--mute --status --control --profile `"$work\profile`""
    $info.UseShellExecute = $false
    $info.RedirectStandardInput = $true
    $info.RedirectStandardOutput = $true
    Assert-TestProfile "$work\profile"
    $process = [Diagnostics.Process]::Start($info)
    $seen = $process.StandardOutput.ReadLineAsync()
    Test-That 'dash.exe starts normally beside them' ($seen.Wait(20000) -and $seen.Result)
    if (-not $process.HasExited) {
        Start-Sleep 4
        Test-Loaded 'dash.exe' $process $folder
        # On a console with UTF-8, .NET has already sent an invisible mark. The empty line ends it,
        # so that "quit" stands alone.
        $quit = [Text.Encoding]::ASCII.GetBytes("`nquit`n")
        $process.StandardInput.BaseStream.Write($quit, 0, $quit.Length)
        $process.StandardInput.BaseStream.Flush()
    }
    Test-That 'it closes by itself' ($process.WaitForExit(20000) -and $process.ExitCode -eq 0)
    if (-not $process.HasExited) { $process.Kill() }

    # The setup, in a folder like Downloads, and with throwaway folders in the place of the real ones.
    $folder = Join-Path $work 'downloads'
    $home2 = Join-Path $work 'home'
    New-Item -ItemType Directory $folder, "$home2\Local", "$home2\Roaming" | Out-Null
    Add-FalseFiles $folder
    $setup = Join-Path $folder 'setup.exe'
    Copy-Item (Get-Item (Join-Path $package '*-setup.exe')).FullName $setup
    $kept = $env:LOCALAPPDATA, $env:APPDATA, $env:USERPROFILE
    $env:LOCALAPPDATA = "$home2\Local"; $env:APPDATA = "$home2\Roaming"; $env:USERPROFILE = $home2
    try { Assert-TestProfile -Local $env:LOCALAPPDATA; $process = Get-Process -Id ([Dash.Hidden]::Start($setup, $folder)) -ErrorAction SilentlyContinue }
    finally { $env:LOCALAPPDATA, $env:APPDATA, $env:USERPROFILE = $kept }
    if ($process) { [void]$process.Handle }
    Start-Sleep 4
    $runs = $process -and -not $process.HasExited
    Test-That 'the setup starts normally beside them' $runs
    if ($runs) {
        Test-Loaded 'the setup' $process $folder
        $process.Kill()
        [void]$process.WaitForExit(10000)
    }
} finally {
    Start-Sleep 2
    Remove-Item $work -Recurse -Force -ErrorAction SilentlyContinue
}
# The files, what the zip holds, two texts, which dash.exe, the key, four of each program, the names
# in each file, that the setup is not for tests, three of dash.exe and two of the setup.
$planned = $sums.Count + 3 + [int][bool]$Dash0 + [int](-not $ForTests) + 4 * (3 - [int][bool]$ForTests) + $given.Count + 1 + 3 + 2
if ($done -ne $planned) { throw "$done of $planned checks ran, and $failed of them failed. What did not run is not passed" }
if ($failed) { throw "$failed of $planned checks failed" }
"all $planned checks passed"
