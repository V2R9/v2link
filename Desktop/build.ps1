# Builds V2Link for Windows as ONE self-contained file: dist\V2Link.exe
#   powershell -ExecutionPolicy Bypass -File build.ps1
# The exe carries the UI, the WebView2 libraries and the Xray core (xray.exe, geoip.dat,
# geosite.dat, wintun.dll). On first run they are unpacked to %LOCALAPPDATA%\V2Link.
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
Set-Location $root

# 1) pack the core folder into obj\core.zip (embedded into the exe by the csproj)
Add-Type -AssemblyName System.IO.Compression, System.IO.Compression.FileSystem
New-Item -ItemType Directory -Force "$root\obj" | Out-Null
$coreZip = "$root\obj\core.zip"
if (Test-Path $coreZip) { Remove-Item $coreZip -Force }
$zip = [System.IO.Compression.ZipFile]::Open($coreZip, 'Create')
try {
  foreach ($f in 'xray.exe', 'geoip.dat', 'geosite.dat', 'wintun.dll') {
    if (Test-Path "$root\core\$f") {
      [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, "$root\core\$f", $f, 'Optimal') | Out-Null
    } else { Write-Warning "core\$f is missing - the app will offer to download it" }
  }
} finally { $zip.Dispose() }

# 2) build
dotnet build "$root\V2LinkDesktop.csproj" -c Release --nologo -v q
if ($LASTEXITCODE -ne 0) { throw "Build failed" }

# 3) publish the single exe
New-Item -ItemType Directory -Force "$root\dist" | Out-Null
$target = "$root\dist\V2Link.exe"
foreach ($f in Get-ChildItem "$root\dist") {
  try { Remove-Item $f.FullName -Recurse -Force -ErrorAction Stop }
  catch {
    # the exe is running: Windows allows renaming it, so move it aside and keep going
    if ($f.FullName -eq $target) {
      $old = "$root\dist\V2Link.old.exe"
      if (Test-Path $old) { Remove-Item $old -Force -ErrorAction SilentlyContinue }
      Rename-Item $target "V2Link.old.exe"
      Write-Warning "V2Link.exe was running - moved it to V2Link.old.exe. Quit V2Link and start the new V2Link.exe."
    }
  }
}
Copy-Item "$root\bin\Release\V2Link.exe" $target
"V2Link.exe  {0:N1} MB" -f ((Get-Item "$root\dist\V2Link.exe").Length / 1MB)
