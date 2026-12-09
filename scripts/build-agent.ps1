# Builds the Windows agent installer: dist/ChatFC27-Agente-Windows-x64.exe and its SHA-256.
param([string]$NsisCompiler)

$ErrorActionPreference = 'Stop'
$root = Resolve-Path (Join-Path $PSScriptRoot '..')
$dist = Join-Path $root 'dist'
if (!(Test-Path -LiteralPath $dist)) { [void](New-Item -ItemType Directory -Path $dist) }

if (!$NsisCompiler) { $NsisCompiler = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source }
if (!$NsisCompiler) {
    $NsisCompiler = Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
}
if (!(Test-Path -LiteralPath $NsisCompiler -PathType Leaf)) {
    throw 'NSIS is required to build the installer. Use -NsisCompiler to specify makensis.exe.'
}

Write-Host "Building release binary..." -ForegroundColor Cyan
$target = 'x86_64-pc-windows-msvc'
$previousRustFlags = $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS
try {
    # The installed codec also has to run on PCs without the Visual C++ Redistributable.
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = ($previousRustFlags + ' -C target-feature=+crt-static').Trim()
    & cargo build --release --locked --target $target --manifest-path (Join-Path $root 'agent/Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed" }
} finally {
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = $previousRustFlags
}

$releaseExe = Join-Path $root "agent/target/$target/release/chatfc27-codec.exe"
Copy-Item $releaseExe (Join-Path $root 'agent/chatfc27-codec.exe') -Force

$csc = Join-Path $env:WINDIR 'Microsoft.NET/Framework64/v4.0.30319/csc.exe'
$launcher = Join-Path $dist 'ChatFC27.exe'
$icon = Join-Path $root 'agent/ChatFC27.ico'
$automation = Join-Path $env:WINDIR 'Microsoft.NET/assembly/GAC_MSIL/System.Management.Automation/v4.0_3.0.0.0__31bf3856ad364e35/System.Management.Automation.dll'
& $csc /nologo /target:winexe /platform:x64 /optimize+ /reference:System.Windows.Forms.dll "/reference:$automation" "/win32icon:$icon" "/out:$launcher" (Join-Path $PSScriptRoot 'AgentLauncher.cs')
if ($LASTEXITCODE -ne 0) { throw 'Windows launcher build failed' }

Write-Host "Building Windows installer..." -ForegroundColor Cyan
& $NsisCompiler /WX /INPUTCHARSET UTF8 (Join-Path $PSScriptRoot 'agent-installer.nsi')
if ($LASTEXITCODE -ne 0) { throw 'NSIS installer build failed' }
Remove-Item -LiteralPath $launcher
$agentInstaller = Join-Path $dist 'ChatFC27-Agente-Windows-x64.exe'
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $agentInstaller).Hash.ToLowerInvariant()
Write-Host "Created $agentInstaller" -ForegroundColor Green
Write-Host "SHA-256 $hash"
return $agentInstaller
