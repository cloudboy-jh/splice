[CmdletBinding()]
param(
    [string]$Dir = (Join-Path $env:LOCALAPPDATA "splice"),
    [string]$Version = "latest",
    [string]$BaseUrl = "https://github.com/cloudboy-jh/splice/releases",
    [switch]$FromSource,
    [switch]$NoSetup
)

$ErrorActionPreference = "Stop"
$repo = "cloudboy-jh/splice"
$target = "x86_64-pc-windows-msvc"
$headers = @{ "User-Agent" = "splice-installer" }
if ($env:GH_TOKEN) { $headers["Authorization"] = "Bearer $($env:GH_TOKEN)" }

function Get-ReleaseFile([string]$Name, [string]$Destination) {
    if (Test-Path $BaseUrl -PathType Container) {
        Copy-Item (Join-Path $BaseUrl $Name) $Destination -Force
        return
    }
    Invoke-WebRequest -Headers $headers -Uri "$BaseUrl/download/$Tag/$Name" -OutFile $Destination
}

if ($FromSource) {
    Push-Location $PSScriptRoot
    try {
        cargo install --path crates/splice-cli --root $Dir --locked --force
    }
    finally {
        Pop-Location
    }
}
else {
    if ($PSVersionTable.PSVersion.Major -lt 5) { throw "PowerShell 5+ required" }
    if ($Version -eq "latest") {
        if (Test-Path $BaseUrl -PathType Container) {
            throw "-Version is required when -BaseUrl is a local directory"
        }
        $release = Invoke-RestMethod -Headers $headers -Uri "https://api.github.com/repos/$repo/releases/latest"
        $Tag = $release.tag_name
    }
    else {
        $Tag = $Version
    }

    $asset = "splice-$Tag-$target.zip"
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("splice-" + [guid]::NewGuid().ToString("n"))
    New-Item -ItemType Directory -Path $tmp | Out-Null
    try {
        Write-Host "downloading $asset"
        Get-ReleaseFile $asset (Join-Path $tmp $asset)
        Get-ReleaseFile "checksums.txt" (Join-Path $tmp "checksums.txt")

        $line = Get-Content (Join-Path $tmp "checksums.txt") |
            Where-Object { $_ -match [regex]::Escape($asset) } |
            Select-Object -First 1
        if (-not $line) { throw "checksums.txt has no entry for $asset" }
        $expected = ($line -split '\s+')[0]
        $actual = (Get-FileHash (Join-Path $tmp $asset) -Algorithm SHA256).Hash
        if ($actual.ToLower() -ne $expected.ToLower()) { throw "checksum mismatch for $asset" }

        Expand-Archive (Join-Path $tmp $asset) -DestinationPath (Join-Path $tmp "x") -Force
        $exe = Get-ChildItem (Join-Path $tmp "x") -Recurse -Filter splice.exe | Select-Object -First 1
        if (-not $exe) { throw "archive does not contain splice.exe" }

        $bin = Join-Path $Dir "bin"
        New-Item -ItemType Directory -Force -Path $bin | Out-Null
        Copy-Item $exe.FullName (Join-Path $bin "splice.exe") -Force
    }
    finally {
        Remove-Item $tmp -Recurse -Force -ErrorAction SilentlyContinue
    }
}

$splice = Join-Path $Dir "bin\splice.exe"
if (-not (Test-Path $splice)) { throw "install finished but $splice is missing" }

Write-Host "installed $(& $splice --version) at $splice"
& $splice doctor
if (-not $NoSetup) { & $splice setup --client auto }

$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($userPath -notlike "*$(Join-Path $Dir 'bin')*") {
    Write-Host ""
    Write-Host "add to PATH: $(Join-Path $Dir 'bin')"
}
