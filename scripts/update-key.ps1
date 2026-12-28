# The key that signs updates of dash. Only the maker of dash runs this, by hand.
#
#   scripts\update-key.ps1 make -Key C:\folder\dash-key.pfx
#       makes a key in a file that needs a password, and prints its public half.
#   scripts\update-key.ps1 check -Key C:\folder\dash-key.pfx
#       says whether the password opens it, and prints the public half again.
#   scripts\update-key.ps1 sign -Key C:\folder\dash-key.pfx -Setup target\package\dash-X-setup.exe
#       asks for one to three lines about what is new, and
#       writes dash-X-update.txt beside the setup. Both go to the release on GitHub.
#
# The secret half is only in the memory of this window and in the locked file, never in the key
# store of Windows. A file that is there is never replaced.
#
# See docs/UPDATES.md. Never give the file or its password to anyone, nor to a program that
# helps with dash.
param(
    [Parameter(Mandatory, Position = 0)][ValidateSet('make', 'check', 'sign')][string]$What,
    [Parameter(Mandatory)][string]$Key,
    [string]$Setup,
    [string[]]$New = @(),
    # Otherwise it is asked for.
    [Security.SecureString]$Password
)
$ErrorActionPreference = 'Stop'
$shortest = 20
$trusted = Join-Path (Split-Path $PSScriptRoot) 'crates\update\trusted-keys.txt'
$curve = [Security.Cryptography.ECCurve+NamedCurves]::nistP256
$sha = [Security.Cryptography.HashAlgorithmName]::SHA256

function Join-HexLetters([byte[]]$data) { -join ($data | ForEach-Object { $_.ToString('x2') }) }
function Get-Public($key) {
    $point = $key.ExportParameters($false).Q
    Join-HexLetters ($point.X + $point.Y)
}

$Key = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Key)
function Stop-Here($why) { Write-Host $why -ForegroundColor Red; exit 1 }

# The key in the file, only in memory. Whoever calls this lets go of it again.
function Open-Key([Security.SecureString]$Password, [string]$from = $Key) {
    try { [Security.Cryptography.X509Certificates.X509Certificate2]::new($from, $Password, 'EphemeralKeySet') }
    catch [Security.Cryptography.CryptographicException] { $null }
}

if ($What -eq 'make') {
    # Before anything is asked.
    if (Test-Path -LiteralPath $Key) { Stop-Here "$Key is there already. It is not replaced, and nothing was made." }
    if (-not (Test-Path -LiteralPath (Split-Path $Key) -PathType Container)) { Stop-Here "There is no folder $(Split-Path $Key). Nothing was made." }
    if (-not $Password) {
        $Password = Read-Host "A password of at least $shortest letters, such as five words" -AsSecureString
        if ($Password.Length -lt $shortest) { Stop-Here "At least $shortest letters. Nothing was made." }
        $again = Read-Host 'Once more' -AsSecureString
        $same = [Net.NetworkCredential]::new('', $Password).Password -ceq [Net.NetworkCredential]::new('', $again).Password
        if (-not $same) { Stop-Here 'These were two different ones. Nothing was made.' }
    }
    if ($Password.Length -lt $shortest) { Stop-Here "At least $shortest letters. Nothing was made." }
    $signer = $holder = $opened = $second = $file = $null; $done = $false
    try {
        # Without a name of its own Windows keeps it nowhere. (An empty name is a name: PowerShell
        # makes one of $null, and then Windows would store the key.)
        $signer = [Security.Cryptography.ECDsaCng]::new($curve)
        if (-not $signer.Key.IsEphemeral) { $signer.Key.Delete(); throw 'Windows would have stored the key. It was removed.' }
        $public = Get-Public $signer
        $request = [Security.Cryptography.X509Certificates.CertificateRequest]::new('CN=dash updates', $signer, $sha)
        $now = [DateTimeOffset]::UtcNow
        $holder = $request.CreateSelfSigned($now.AddDays(-1), $now.AddYears(50))
        $locked = $holder.Export('Pfx', $Password)
        # Under this name until it is whole, also if the power goes out. It is locked as well.
        $part = "$Key.unfinished"
        $file = [IO.File]::Open($part, 'Create', 'Write', 'None')
        $file.Write($locked, 0, $locked.Length); $file.Flush($true); $file.Dispose()
        $opened = Open-Key $Password $part
        if (-not $opened) { throw 'The file could not be opened again.' }
        $second = [Security.Cryptography.X509Certificates.ECDsaCertificateExtensions]::GetECDsaPrivateKey($opened)
        if ((Get-Public $second) -cne $public) { throw 'The file holds another key.' }
        # Fails if a file with this name has come in the meantime.
        [IO.File]::Move($part, $Key)
        $done = $true
    } catch {
        Write-Host "$($_.Exception.Message)" -ForegroundColor Red
    } finally {
        # Also after Ctrl+C.
        if ($file) { $file.Dispose(); [IO.File]::Delete($part) }
        foreach ($it in $second, $opened, $holder, $signer) { if ($it) { $it.Dispose() } }
    }
    if (-not $done) { Stop-Here 'Nothing was made.' }
    "The key is in $Key, and the password opens it. Copy that file to a second place that is not on this PC."
    ''
    'This is its public half. Everybody may see it. It belongs into crates\update\trusted-keys.txt:'
    ''
    $public
    exit 0
}

if (-not (Test-Path -LiteralPath $Key -PathType Leaf)) { Stop-Here "There is no file $Key." }
if ($What -eq 'check') {
    if (-not $Password) { $Password = Read-Host 'The password of the key' -AsSecureString }
    $holder = Open-Key $Password
    if (-not $holder) { Stop-Here 'The password is wrong, or the file is damaged.' }
    $signer = [Security.Cryptography.X509Certificates.ECDsaCertificateExtensions]::GetECDsaPrivateKey($holder)
    $public = Get-Public $signer; $signer.Dispose(); $holder.Dispose()
    $known = Select-String $trusted -Pattern "^$public$" -Quiet
    "The password opens it. $(if ($known) { 'dash trusts this key.' } else { 'It is not in crates\update\trusted-keys.txt yet.' }) Its public half:"
    ''
    $public
    exit 0
}

if (-not $Setup -or -not (Test-Path -LiteralPath $Setup -PathType Leaf)) { Stop-Here "There is no setup '$Setup'." }
$file = Get-Item -LiteralPath $Setup
if ($file.Name -notmatch '^dash-(\d+\.\d+\.\d+(?:-beta\.\d+)?)-setup\.exe$') { Stop-Here "$($file.Name) is not a setup of dash" }
$version = $Matches[1]
while ($New.Count -lt 3) {
    $line = Read-Host "What is new, line $($New.Count + 1) of 3 at most (only Enter: no more)"
    if (-not $line) { break }
    $New += $line
}
if ($New.Count -lt 1 -or $New.Count -gt 3) { Stop-Here 'dash shows one to three lines about what is new. Nothing was signed.' }
foreach ($line in $New) {
    if ($line.Length -gt 120 -or $line -match '[\x00-\x1f\x7f]') { Stop-Here "Longer than 120 letters, or more than one line: $line" }
}
if (-not $Password) { $Password = Read-Host 'The password of the key' -AsSecureString }
$holder = Open-Key $Password
if (-not $holder) { Stop-Here 'The password is wrong, or the file is damaged. Nothing was signed.' }
$signer = [Security.Cryptography.X509Certificates.ECDsaCertificateExtensions]::GetECDsaPrivateKey($holder)
$public = Get-Public $signer
if (-not (Select-String $trusted -Pattern "^$public$" -Quiet)) {
    Stop-Here 'This key is not in crates\update\trusted-keys.txt, so no dash would accept the update.'
}
$hash = (Get-FileHash $file -Algorithm SHA256).Hash.ToLower()
$text = "dash update 1`nversion $version`nsetup $($file.Length) $hash`n"
foreach ($line in $New) { $text += "new $line`n" }
$signature = $signer.SignData([Text.Encoding]::UTF8.GetBytes($text), $sha)
$signer.Dispose(); $holder.Dispose()
$note = Join-Path $file.DirectoryName "dash-$version-update.txt"
[IO.File]::WriteAllText($note, $text + "signature $(Join-HexLetters $signature)`n")
"$note is signed. Put it into the release together with $($file.Name)."
