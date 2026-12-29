param(
    [ValidateSet("debug", "release")]
    [string]$Profile = "release",
    [string]$OutputMsi = ""
)

$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$RepoRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
$ManifestPath = Join-Path $RepoRoot "Cargo.toml"
$ExePath = Join-Path $RepoRoot "target\$Profile\3suRfing.exe"
$IconPath = Join-Path $RepoRoot "assets\yeeng.ico"
$WxsPath = Join-Path $RepoRoot "assets\windows\installer.wxs"

if ([string]::IsNullOrWhiteSpace($OutputMsi)) {
    $ResolvedOutputMsi = Join-Path $RepoRoot "target\$Profile\3suRfing-windows-x86_64.msi"
} elseif ([System.IO.Path]::IsPathRooted($OutputMsi)) {
    $ResolvedOutputMsi = [System.IO.Path]::GetFullPath($OutputMsi)
} else {
    $ResolvedOutputMsi = [System.IO.Path]::GetFullPath((Join-Path (Get-Location).Path $OutputMsi))
}

$OutDir = Split-Path -Parent $ResolvedOutputMsi
if (-not (Test-Path -LiteralPath $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
}

if (-not (Test-Path -LiteralPath $IconPath)) {
    throw "Application icon not found: $IconPath"
}
if (-not (Test-Path -LiteralPath $WxsPath)) {
    throw "WiX manifest not found: $WxsPath"
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    $CargoArgs = @("build", "--manifest-path", $ManifestPath, "-p", "app")
    if ($Profile -eq "release") {
        $CargoArgs += "--release"
    }
    & cargo @CargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
}

if (-not (Test-Path -LiteralPath $ExePath)) {
    throw "Expected executable not found after build: $ExePath"
}

$CargoToml = Get-Content -LiteralPath $ManifestPath -Raw -Encoding UTF8
$SectionMatch = [regex]::Match(
    $CargoToml,
    '(?ms)^\[workspace\.package\]\s*(?<body>.*?)(?=^\[|\z)'
)
if (-not $SectionMatch.Success) {
    throw "Failed to locate [workspace.package] in $ManifestPath"
}

$VersionMatch = [regex]::Match(
    $SectionMatch.Groups["body"].Value,
    '(?m)^\s*version\s*=\s*"(?<ver>[^"]+)"'
)
if (-not $VersionMatch.Success) {
    throw "Failed to read version under [workspace.package] in $ManifestPath"
}

$RawVersion = $VersionMatch.Groups["ver"].Value.Trim()
$NumericMatch = [regex]::Match($RawVersion, '^\d+\.\d+\.\d+(?:\.\d+)?')
if (-not $NumericMatch.Success) {
    throw "Workspace version '$RawVersion' does not start with a valid X.Y.Z(.W) numeric prefix"
}
$ProductVersion = $NumericMatch.Value

if (-not (Get-Command wix -ErrorAction SilentlyContinue)) {
    throw "WiX Toolset v5 ('wix') not found in PATH. Install it with: dotnet tool install --global wix --version 5.0.2"
}

$WorkDir = Join-Path ([System.IO.Path]::GetTempPath()) ("3surfing-msi-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $WorkDir -Force | Out-Null

try {
    $TmpMsi = Join-Path $WorkDir "3suRfing-windows-x86_64.msi"

    & wix build $WxsPath `
        -arch x64 `
        -d "ProductVersion=$ProductVersion" `
        -d "ExePath=$ExePath" `
        -d "IconPath=$IconPath" `
        -o $TmpMsi
    if ($LASTEXITCODE -ne 0) {
        throw "wix build failed with exit code $LASTEXITCODE"
    }

    if (-not (Test-Path -LiteralPath $TmpMsi)) {
        throw "wix build completed without creating $TmpMsi"
    }

    $TmpInfo = Get-Item -LiteralPath $TmpMsi
    if ($TmpInfo.Length -le 0) {
        throw "Generated MSI is empty: $TmpMsi"
    }

    Move-Item -LiteralPath $TmpMsi -Destination $ResolvedOutputMsi -Force

    $FinalInfo = Get-Item -LiteralPath $ResolvedOutputMsi
    Write-Host "Packaged MSI: $ResolvedOutputMsi ($($FinalInfo.Length) bytes)"
} finally {
    Remove-Item -LiteralPath $WorkDir -Recurse -Force -ErrorAction SilentlyContinue
}
