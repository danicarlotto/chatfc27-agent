# Builds the clean, single-executable Windows agent: dist/ChatFC27.exe and dist/ChatFC27-Windows-x64-Portable.zip
# Zero PowerShell runtime, zero C# launcher, zero NSIS installer, dynamic UCRT linking.
param(
    [switch]$SkipTests
)

$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$dist = Join-Path $root 'dist'
if (!(Test-Path -LiteralPath $dist)) { [void](New-Item -ItemType Directory -Path $dist) }

$manifest = Join-Path $root 'agent/Cargo.toml'
if (!$SkipTests) {
    Write-Host "Running Rust unit tests..." -ForegroundColor Cyan
    & cargo test --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw 'Rust tests failed.' }
}

Write-Host "Building native ChatFC27.exe (dynamic UCRT, no +crt-static)..." -ForegroundColor Cyan
$target = 'x86_64-pc-windows-msvc'
$prevFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
try {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = ''
    & cargo build --release --target $target --manifest-path $manifest
    if ($LASTEXITCODE -ne 0) { throw 'Cargo release build failed.' }
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $prevFlags
}

$builtExe = Join-Path $root "agent/target/$target/release/ChatFC27.exe"
$distExe = Join-Path $dist 'ChatFC27.exe'
Copy-Item -LiteralPath $builtExe -Destination $distExe -Force

$version = (Get-Item -LiteralPath $distExe).VersionInfo.FileVersion
$exeHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $distExe).Hash.ToLowerInvariant()

$stage = Join-Path $dist ('_stage_portable_' + [guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $stage)
try {
    Copy-Item -LiteralPath $distExe -Destination $stage -Force
    $readme = @(
        "ChatFC27 $version - Portable Windows Companion for EA SPORTS FC 27",
        '',
        '1. Extract ChatFC27.exe anywhere (no installation or administrator rights needed).',
        '2. Open ChatFC27.exe and click "Conectar minha conta" to confirm the code in your browser.',
        '3. Select your Manager Career save and click "Salvar e sincronizar".',
        '',
        'The app connects only to https://chatfc27.com/api.php over HTTPS (WinHTTP).',
        'It never sends your save file or personal data and never modifies your save unless you keep',
        'the opt-in checkbox enabled (always saving a .bak backup first).',
        '',
        "SHA-256 ChatFC27.exe: $exeHash"
    ) -join "`r`n"
    [IO.File]::WriteAllText((Join-Path $stage 'README.txt'), $readme + "`r`n", [Text.UTF8Encoding]::new($false))

    $portableZip = Join-Path $dist 'ChatFC27-Windows-x64-Portable.zip'
    if (Test-Path -LiteralPath $portableZip) { Remove-Item -LiteralPath $portableZip -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [System.IO.Compression.ZipFile]::CreateFromDirectory($stage, $portableZip, [System.IO.Compression.CompressionLevel]::Optimal, $false)
    $zipHash = (Get-FileHash -Algorithm SHA256 -LiteralPath $portableZip).Hash.ToLowerInvariant()
    Write-Host "Created $distExe ($exeHash)" -ForegroundColor Green
    Write-Host "Created $portableZip ($zipHash)" -ForegroundColor Green
    return $portableZip
} finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue }
}
