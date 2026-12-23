# Packages Young TV Box for Windows with a bundled runtime directory.
# Required environment variables (or runtime\windows layout):
#   $env:YOUNGTV_WINDOWS_JRE = C:\path\to\jre (contains bin\java.exe)
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
if (-not $env:OUT) { $Out = Join-Path $Root ".nsh\out" } else { $Out = $env:OUT }
$Out = [System.IO.Path]::GetFullPath($Out)
$Jre = $env:YOUNGTV_WINDOWS_JRE
if (-not $Jre -and (Test-Path (Join-Path $Root "runtime\windows\jre"))) {
    $Jre = Join-Path $Root "runtime\windows\jre"
}
$HostLib = Join-Path $Root "crawler-host-java\build\install\crawler-host\lib"
if (-not (Test-Path $Jre)) { throw "Set YOUNGTV_WINDOWS_JRE to a Windows JRE directory (bin\java.exe)" }
if (-not (Test-Path $HostLib)) {
    & (Join-Path $Root "scripts\build-host.sh")
}
if (-not (Test-Path $HostLib)) { throw "crawler-host lib directory missing: $HostLib" }

Push-Location $Root
try {
    $NshArgs = @("package", "--target", "windows", "--out", $Out)
    if ($env:APP_VERSION) { $NshArgs += @("--app-version", $env:APP_VERSION) }
    & nsh @NshArgs
} finally {
    Pop-Location
}

$AppDir = Get-ChildItem -Path $Out -Directory -Filter "Young TV Box" | Select-Object -First 1
if (-not $AppDir) {
    throw "windows package directory not found under $Out"
}
$AppDir = $AppDir.FullName
foreach ($Sub in @("jre", "host")) {
    $P = Join-Path $AppDir $Sub
    if (Test-Path $P) { Remove-Item -Recurse -Force $P }
}
New-Item -ItemType Directory -Force -Path (Join-Path $AppDir "host\lib") | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $AppDir "licenses") | Out-Null
Copy-Item -Recurse -Force $Jre (Join-Path $AppDir "jre")
Copy-Item -Recurse -Force (Join-Path $HostLib "*") (Join-Path $AppDir "host\lib")
Copy-Item -Force (Join-Path $Root "LICENSE") (Join-Path $AppDir "licenses\LICENSE")
Copy-Item -Force (Join-Path $Root "THIRD_PARTY_NOTICES.md") (Join-Path $AppDir "licenses\THIRD_PARTY_NOTICES.md")
$LicensesDir = Join-Path $AppDir "licenses\LICENSES"
if (Test-Path $LicensesDir) { Remove-Item -Recurse -Force $LicensesDir }
Copy-Item -Recurse -Force (Join-Path $Root "LICENSES") $LicensesDir
@"
Bundled runtime: OpenJDK JRE legal notices, crawler JVM host dependencies
(dex-translator/dex2jar, gson, okhttp, jsoup, android-json, bcprov), and the
native NSH runtime. See LICENSE, THIRD_PARTY_NOTICES.md and LICENSES/.
"@ | Set-Content -Encoding UTF8 (Join-Path $AppDir "licenses\README.txt")

$Lines = @("Young TV Box bundled runtime checksums (SHA-256)", ("generated: " + (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")), "")
foreach ($Sub in @("jre", "host")) {
    $Base = Join-Path $AppDir $Sub
    if (Test-Path $Base) {
        Get-ChildItem -Path $Base -Recurse -File | Sort-Object FullName | ForEach-Object {
            $Rel = $_.FullName.Substring($AppDir.Length + 1).Replace('\', '/')
            $Hash = (Get-FileHash -Algorithm SHA256 $_.FullName).Hash.ToLower()
            $Lines += "$Hash  $Rel"
        }
    }
}
$Lines | Set-Content -Encoding UTF8 (Join-Path $AppDir "checksums.txt")

Write-Host "packaged: $AppDir"

$Iss = Join-Path $Out "Young TV Box.iss"
if (-not (Test-Path $Iss)) {
    throw "Inno Setup script missing: $Iss"
}
$Iscc = $null
$IsccCmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
if ($IsccCmd) { $Iscc = $IsccCmd.Source }
if (-not $Iscc) {
    $Bases = @(${env:ProgramFiles(x86)}, $env:ProgramFiles, $env:LOCALAPPDATA) | Where-Object { $_ }
    foreach ($Base in $Bases) {
        foreach ($Rel in @("Inno Setup 6\ISCC.exe", "Programs\Inno Setup 6\ISCC.exe")) {
            $Candidate = Join-Path $Base $Rel
            if (Test-Path $Candidate) { $Iscc = $Candidate; break }
        }
        if ($Iscc) { break }
    }
}
if (-not $Iscc) { throw "Inno Setup 6 (ISCC.exe) not found; install it to build the Windows installer" }
& $Iscc /Q "/O$Out" $Iss
if ($LASTEXITCODE -ne 0) { throw "Inno Setup failed with exit code $LASTEXITCODE" }
$Installer = Join-Path $Out "Young TV Box-setup.exe"
if (-not (Test-Path $Installer)) { throw "Windows installer missing: $Installer" }
Write-Host "installer: $Installer"
