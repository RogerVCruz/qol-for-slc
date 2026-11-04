# Publishes a signed mod update into update\ for the dinput8.dll auto-updater.
#
#   powershell -ExecutionPolicy Bypass -File tools\release.ps1
#
# Builds and tests, copies target\release\er_seamless_qol.dll to
# update\er_seamless_qol.dll, and writes update\manifest.txt signed with the
# private key from tools\new-signing-key.ps1. Then commit and push update\.
# Bump [workspace.package] version in Cargo.toml first: installed copies only
# update to a higher version.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $root

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'build failed' }
cargo test --workspace
if ($LASTEXITCODE -ne 0) { throw 'tests failed' }

$dllPath = Join-Path $root 'target\release\er_seamless_qol.dll'
$dll = [IO.File]::ReadAllBytes($dllPath)
$text = [Text.Encoding]::ASCII.GetString($dll)
$m = [regex]::Match($text, 'ER_QOL_VERSION=(\d+\.\d+\.\d+)\x00')
if (-not $m.Success) { throw 'version marker not found in the DLL' }
$version = $m.Groups[1].Value

$manifestPath = Join-Path $root 'update\manifest.txt'
if (Test-Path $manifestPath) {
    $old = (Get-Content $manifestPath | Where-Object { $_ -like 'version=*' }) -replace '^version=', ''
    if ($old -and ([version]$version -le [version]$old)) { throw "version $version is not newer than the published $old; bump it in Cargo.toml" }
}

$sha = [System.Security.Cryptography.SHA256]::Create().ComputeHash($dll)
$shaHex = ($sha | ForEach-Object { $_.ToString('x2') }) -join ''
$message = "qol-for-slc manifest v1`nversion=$version`nfile=er_seamless_qol.dll`nsize=$($dll.Length)`nsha256=$shaHex`n"

$keyFile = Join-Path $env:USERPROFILE '.qol-for-slc\signing-key.bin'
if (-not (Test-Path $keyFile)) { throw "no signing key at $keyFile (run tools\new-signing-key.ps1 once)" }
$blob = [System.Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($keyFile), $null, [System.Security.Cryptography.DataProtectionScope]::CurrentUser)
$key = [System.Security.Cryptography.CngKey]::Import($blob, [System.Security.Cryptography.CngKeyBlobFormat]::EccPrivateBlob)
$ecdsa = New-Object System.Security.Cryptography.ECDsaCng($key)
$ecdsa.HashAlgorithm = [System.Security.Cryptography.CngAlgorithm]::Sha256
$messageBytes = [Text.Encoding]::UTF8.GetBytes($message)
$sig = $ecdsa.SignData($messageBytes)
if (-not $ecdsa.VerifyData($messageBytes, $sig)) { throw 'signature self-check failed' }

# The public key in the loader must match this private key.
$xy = $key.Export([System.Security.Cryptography.CngKeyBlobFormat]::EccPublicBlob)[8..71]
$xyLiteral = ($xy | ForEach-Object { '0x{0:x2}' -f $_ }) -join ', '
$keyRs = Get-Content (Join-Path $root 'crates\dinput8_loader\src\update_key.rs') -Raw
if (-not $keyRs.Contains($xyLiteral)) { throw 'update_key.rs does not hold the public half of this signing key' }

New-Item -ItemType Directory -Force (Join-Path $root 'update') | Out-Null
Copy-Item $dllPath (Join-Path $root 'update\er_seamless_qol.dll') -Force
$sigHex = ($sig | ForEach-Object { $_.ToString('x2') }) -join ''
$manifest = "format=1`nversion=$version`nfile=er_seamless_qol.dll`nsize=$($dll.Length)`nsha256=$shaHex`nsignature=$sigHex`n"
[IO.File]::WriteAllText($manifestPath, $manifest, (New-Object System.Text.UTF8Encoding($false)))

"Release $version prepared in update\ ($($dll.Length) bytes, sha256 $shaHex)."
"Next: git add update; git commit -m 'Release $version'; git push"
