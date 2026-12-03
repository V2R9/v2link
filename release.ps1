# Builds both products and puts the GitHub release files into .\release:
#   V2Link.exe         the portable Windows app (one file, no installer)
#   V2Link.exe.sha256  its checksum (the app's updater checks every update against it)
# The Chrome Web Store package goes to .\dist (upload it in the store's developer dashboard).
#   powershell -ExecutionPolicy Bypass -File release.ps1
# It does not upload anything: it prints the "gh release create" command to run yourself.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$out = Join-Path $root 'release'

& (Join-Path $root 'Desktop\build.ps1')
& (Join-Path $root 'build.ps1')

if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory $out | Out-Null

$exe = Join-Path $out 'V2Link.exe'
Copy-Item (Join-Path $root 'Desktop\dist\V2Link.exe') $exe
$hash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant()
# same format as sha256sum: "<hash>  <file>" (the updater reads the hex at the start)
[IO.File]::WriteAllText("$exe.sha256", "$hash  V2Link.exe`n", (New-Object Text.UTF8Encoding $false))

$ver = ([xml](Get-Content (Join-Path $root 'Desktop\V2LinkDesktop.csproj'))).Project.PropertyGroup.Version | Where-Object { $_ } | Select-Object -First 1
$store = Get-ChildItem (Join-Path $root 'dist') -Filter 'V2Link-*-chrome-web-store.zip' | Select-Object -First 1

Write-Host ''
Get-ChildItem $out | Format-Table Name, @{ n = 'MB'; e = { '{0:N1}' -f ($_.Length / 1MB) } } -AutoSize
Write-Host "SHA-256  $hash"
if ($store) { Write-Host "Chrome Web Store package: dist\$($store.Name)" }
Write-Host ''
Write-Host 'To publish this release (GitHub CLI, signed in to the account that owns the repository):' -ForegroundColor Cyan
Write-Host "  gh release create v$ver release\V2Link.exe release\V2Link.exe.sha256 --title `"V2Link $ver`" --notes-file <notes.md>"
