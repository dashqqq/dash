# Used by the scripts that build for others. The paths of this PC, which have the name of its user in
# them, do not get into the programs. These flags replace those in .cargo\config.toml.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$separator = [string][char]0x1f
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-C', 'target-feature=+crt-static',
    "--remap-path-prefix=$cargo=cargo",
    "--remap-path-prefix=$(Split-Path $PSScriptRoot)=dash"
) -join $separator
