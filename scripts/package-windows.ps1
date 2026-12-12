param(
    [string]$Configuration = "release",
    [string]$OutputDirectory = "dist\windows-x64"
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$resourceBin = Join-Path $repoRoot "crates\ytdownloader-app\resources\bin"
$ffmpegBin = Join-Path $resourceBin "ffmpeg\bin"
$cargoProfile = if ($Configuration -eq "release") { "release" } else { "debug" }
$appExe = Join-Path $repoRoot "target\$cargoProfile\ytdownloader-rs.exe"
$outputPath = Join-Path $repoRoot $OutputDirectory

if (-not $IsWindows -and $env:OS -ne "Windows_NT") {
    throw "This packaging script creates a Windows x64 portable folder and must run on Windows."
}

# gpui-pre's Windows shader build invokes fxc by name. Windows SDK installs it
# outside PATH, so expose the newest SDK x64 tools directory for this build.
if (-not (Get-Command fxc.exe -ErrorAction SilentlyContinue)) {
    $sdkBin = Join-Path ${env:ProgramFiles(x86)} "Windows Kits\10\bin"
    if (Test-Path $sdkBin) {
        $fxcPath = Get-ChildItem -LiteralPath $sdkBin -Directory -ErrorAction SilentlyContinue |
            Sort-Object { try { [version]$_.Name } catch { [version]"0.0" } } -Descending |
            ForEach-Object { Join-Path $_.FullName "x64\fxc.exe" } |
            Where-Object { Test-Path $_ } |
            Select-Object -First 1
        if ($fxcPath) {
            $env:PATH = "$(Split-Path -Parent $fxcPath);$env:PATH"
        }
    }
}
if (-not (Get-Command fxc.exe -ErrorAction SilentlyContinue)) {
    throw "fxc.exe was not found. Install the Windows SDK or add its x64 bin directory to PATH."
}

if (-not (Test-Path (Join-Path $resourceBin "node.exe"))) {
    throw "Node.js is missing. Run the Windows tool download step first: $(Join-Path $resourceBin 'node.exe')"
}
foreach ($name in @("ffmpeg.exe", "ffprobe.exe")) {
    if (-not (Test-Path (Join-Path $ffmpegBin $name))) {
        throw "FFmpeg tool is missing. Run the Windows tool download step first: $(Join-Path $ffmpegBin $name)"
    }
}

Push-Location $repoRoot
try {
    cargo build -p ytdownloader-app --$Configuration
} finally {
    Pop-Location
}
if (-not (Test-Path $appExe)) {
    throw "Build did not produce $appExe"
}

if (Test-Path $outputPath) {
    throw "Output directory already exists; move or remove it before packaging: $outputPath"
}
New-Item -ItemType Directory -Path $outputPath -Force | Out-Null
Copy-Item -LiteralPath $appExe -Destination $outputPath
Copy-Item -LiteralPath (Join-Path $resourceBin "node.exe") -Destination $outputPath
$packagedFfmpegBin = Join-Path $outputPath "ffmpeg\bin"
New-Item -ItemType Directory -Path $packagedFfmpegBin -Force | Out-Null
Get-ChildItem -LiteralPath $ffmpegBin -File | Copy-Item -Destination $packagedFfmpegBin
Copy-Item -LiteralPath (Join-Path $repoRoot "crates\ytdownloader-app\resources\THIRD-PARTY-NOTICES.txt") -Destination $outputPath
Copy-Item -LiteralPath (Join-Path $repoRoot "crates\ytdownloader-app\resources\RUST-LICENSES.txt") -Destination $outputPath
Copy-Item -LiteralPath (Join-Path $repoRoot "LICENSE") -Destination $outputPath

Write-Host "Packaged portable Windows x64 app at $outputPath"
