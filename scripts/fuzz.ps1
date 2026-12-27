# Runs every reader of dash with odd input. See fuzz/README.md.
param([double]$Minutes = 1, [string[]]$Only = @(), [int]$AtOnce = 6, [string]$Films = '')
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$pass = @(
    '-Cpasses=sancov-module', '-Cllvm-args=-sanitizer-coverage-level=3',
    '-Cllvm-args=-sanitizer-coverage-trace-pc-guard', '-Cllvm-args=-sanitizer-coverage-trace-compares',
    '-Ccodegen-units=1', '--cfg=fuzzing'
)
$target = 'x86_64-pc-windows-msvc'
$env:CARGO_ENCODED_RUSTFLAGS = $pass -join [char]0x1f
# With a named target, the programs that only help to build are left as they are.
cargo build --release --manifest-path "$root\fuzz\Cargo.toml" --target $target --target-dir "$root\target\fuzz-build"
if ($LASTEXITCODE) { exit 1 }
Remove-Item Env:\CARGO_ENCODED_RUSTFLAGS
$exe = "$root\target\fuzz-build\$target\release\fuzz.exe"
$env:DASH_FUZZ = "$root\target\fuzz"
if ($Films) { $env:DASH_FUZZ_FILMS = $Films }
New-Item -ItemType Directory -Force "$root\target\fuzz" | Out-Null
$names = @(& $exe)
if ($Only) { $names = @($names | Where-Object { $Only -contains $_ }) }
$running = @()
foreach ($name in $names) {
    while (@($running | Where-Object { -not $_.HasExited }).Count -ge $AtOnce) { Start-Sleep -Milliseconds 500 }
    $running += Start-Process $exe -ArgumentList $name, $Minutes -NoNewWindow -PassThru `
        -RedirectStandardOutput "$root\target\fuzz\$name.txt" -RedirectStandardError "$root\target\fuzz\$name.err"
}
$running | Wait-Process
foreach ($name in $names) { Get-Content "$root\target\fuzz\$name.txt" | Where-Object { $_ -match '^(END|FOUND|  )' } }
