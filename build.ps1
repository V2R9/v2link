# Builds the V2Link for Chrome package for the Chrome Web Store (and Edge Add-ons) into .\dist
#   powershell -ExecutionPolicy Bypass -File build.ps1
# For testing, load the .\extension folder itself with "Load unpacked" in chrome://extensions.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$dist = Join-Path $root 'dist'
$tmp  = Join-Path $env:TEMP ('v2link-build-' + [guid]::NewGuid())
New-Item -ItemType Directory -Force $dist | Out-Null
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem

# Zip with forward-slash entry names (Compress-Archive on Windows PowerShell uses backslashes,
# which the Chrome Web Store rejects).
function New-Zip([string]$src, [string]$dest) {
    if (Test-Path $dest) { Remove-Item $dest }
    $zip = [IO.Compression.ZipFile]::Open($dest, 'Create')
    try {
        $base = (Resolve-Path $src).Path.TrimEnd('\') + '\'
        Get-ChildItem $src -Recurse -File | ForEach-Object {
            $name = $_.FullName.Substring($base.Length).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $_.FullName, $name, 'Optimal')
        }
    } finally { $zip.Dispose() }
}

# ---- files shared with V2Link for Windows (Desktop\ui is the source of truth) ----
foreach ($f in 'parser.js', 'i18n.js', 'qr.js', 'ui.css', 'theme.js') {
    Copy-Item (Join-Path $root "Desktop\ui\$f") (Join-Path $root "extension\$f") -Force
}

# ---- store package: no "key" field (the store gives the extension its own id) ----
$ext = Join-Path $tmp 'extension'
Copy-Item (Join-Path $root 'extension') $ext -Recurse
Remove-Item (Join-Path $ext '_metadata') -Recurse -Force -ErrorAction SilentlyContinue   # created by Chrome for unpacked installs
$manifestPath = Join-Path $ext 'manifest.json'
$m = Get-Content $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
$m.PSObject.Properties.Remove('key')
[IO.File]::WriteAllText($manifestPath, ($m | ConvertTo-Json -Depth 20), (New-Object Text.UTF8Encoding $false))
Get-ChildItem $dist -Filter 'V2Link-*-chrome-web-store.zip' | Remove-Item
New-Zip $ext (Join-Path $dist "V2Link-$($m.version)-chrome-web-store.zip")

Remove-Item $tmp -Recurse -Force
Get-ChildItem $dist -Filter 'V2Link-*-chrome-web-store.zip' | Format-Table Name, Length -AutoSize
