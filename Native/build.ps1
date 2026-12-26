# Builds V2Link for Windows as ONE file: dist\V2Link.exe
#   powershell -ExecutionPolicy Bypass -File build.ps1
# Needs Rust (https://rustup.rs). The exe carries the Xray core (xray.exe, geoip.dat, geosite.dat, wintun.dll) from ..\Desktop\core and
# unpacks it to %LOCALAPPDATA%\V2Link Desktop on the first run. The first build takes a while: Windows' own interfaces are big.
param([switch]$PackOnly)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
Set-Location $root

# 1) pack the core with Windows' own LZMS: a third smaller than a .zip, and Windows unpacks it by itself
Add-Type @'
using System; using System.Runtime.InteropServices;
public static class Lzms {
  [DllImport("cabinet.dll", SetLastError = true)] static extern bool CreateCompressor(uint a, IntPtr r, out IntPtr h);
  [DllImport("cabinet.dll", SetLastError = true)] static extern bool SetCompressorInformation(IntPtr h, int c, ref uint v, UIntPtr n);
  [DllImport("cabinet.dll", SetLastError = true)] static extern bool Compress(IntPtr h, byte[] d, UIntPtr n, byte[] o, UIntPtr m, out UIntPtr done);
  [DllImport("cabinet.dll")] static extern bool CloseCompressor(IntPtr h);
  public static byte[] Pack(byte[] d) {
    IntPtr h; if (!CreateCompressor(5, IntPtr.Zero, out h)) throw new Exception("CreateCompressor"); uint block = 64 << 20; SetCompressorInformation(h, 1, ref block, (UIntPtr)4);
    var o = new byte[d.Length + 1000000]; UIntPtr n; if (!Compress(h, d, (UIntPtr)d.Length, o, (UIntPtr)o.Length, out n)) throw new Exception("Compress"); CloseCompressor(h); Array.Resize(ref o, (int)n); return o;
  }
}
'@
$pack = "$root\assets\core.pack"
$core = "$root\..\Desktop\core"
$new = Get-ChildItem $core | Sort-Object LastWriteTime | Select-Object -Last 1
if (-not (Test-Path $pack) -or (Get-Item $pack).LastWriteTime -lt $new.LastWriteTime) {
  $out = New-Object System.IO.MemoryStream; $w = New-Object System.IO.BinaryWriter $out   # for each file: name, size, packed size, content
  foreach ($f in 'wintun.dll', 'geosite.dat', 'geoip.dat', 'xray.exe') {
    if (-not (Test-Path "$core\$f")) { Write-Warning "Desktop\core\$f is missing - the app will offer to download it"; continue }
    $d = [System.IO.File]::ReadAllBytes("$core\$f"); $z = [Lzms]::Pack($d); $w.Write($f); $w.Write([uint32]$d.Length); $w.Write([uint32]$z.Length); $w.Write($z)
    '{0,-12} {1,5:N1} MB -> {2,4:N1} MB' -f $f, ($d.Length / 1MB), ($z.Length / 1MB)
  }
  $w.Flush(); [System.IO.File]::WriteAllBytes($pack, $out.ToArray())
}
if ($PackOnly) { return }

# 2) build
cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }

# 3) the finished exe. Never rename a V2Link.exe that is running to another .exe name: Windows makes its shortcuts follow it.
New-Item -ItemType Directory -Force "$root\dist" | Out-Null
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$root\target" }
Copy-Item "$target\release\V2Link.exe" "$root\dist\V2Link.exe" -Force
'V2Link.exe  {0:N1} MB' -f ((Get-Item "$root\dist\V2Link.exe").Length / 1MB)
