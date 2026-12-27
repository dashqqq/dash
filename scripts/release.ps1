# Builds everything that is tested and packed: dash, the tests and the installer, and the build of
# dash that only `bench vault` uses.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)
. (Join-Path $PSScriptRoot 'release-flags.ps1')
& cargo build --release --locked
if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
& cargo build --release --locked -p app --features http-for-tests --target-dir target/vault-test
if ($LASTEXITCODE -ne 0) { throw 'the build for the vault test failed' }
(Get-FileHash target\release\dash.exe -Algorithm SHA256).Hash.ToLower()
