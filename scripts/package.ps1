# Build OpenXTW5-vX.Y.Z-win64.zip in target\. Fails if any release file (notably data\mdb.yg) is missing.
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$version = (Select-String -Path "$root\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$stage = "$root\target\package"
$zip = "$root\target\OpenXTW5-v$version-win64.zip"

if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory "$stage\data" | Out-Null
Copy-Item "$root\target\x86_64-pc-windows-gnu\release\open-xtw5.exe" "$stage\OpenXTW5.exe"
Copy-Item "$root\..\data\mdb.yg" "$stage\data\mdb.yg"
Copy-Item "$root\LICENSE", "$root\README.md", "$root\README_KO.md", "$root\SUPPORTED_CHIPS.md" $stage
Compress-Archive "$stage\*" $zip -Force
Write-Output $zip
