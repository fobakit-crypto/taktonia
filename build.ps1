# Builds Taktonia.exe with the sounds inside: .\build.ps1
# Needs only Rust (rustup.rs). Visual Studio is not required.
param(
    [string]$Bank = "$PSScriptRoot\bank\taktonia.bank",
    [string]$Out = "$PSScriptRoot\dist\Taktonia.exe",
    [switch]$Offline
)
$ErrorActionPreference = 'Stop'

function Find-Tool([string]$name) {
    $c = Get-Command $name -ErrorAction SilentlyContinue
    if ($c) { return $c.Source }
    $p = Join-Path $env:USERPROFILE ".cargo\bin\$name.exe"
    if (Test-Path $p) { return $p }
    throw "$name not found. Install Rust from https://rustup.rs and open a new terminal."
}

$cargo = Find-Tool 'cargo'
$rustc = Find-Tool 'rustc'
$triple = ((& $rustc -vV) -match '^host: ')[0].Substring(6)
$sysroot = (& $rustc --print sysroot).Trim()
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }
New-Item -ItemType Directory -Force $target | Out-Null

# Panic messages keep source paths. Shorten them, so the program does not carry your user name.
$flags = @('-C', 'target-cpu=x86-64-v2', "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$PSScriptRoot=taktonia")

if ($triple -like '*-windows-gnu') {
    # The GNU toolchain can link with the tools that come with Rust itself.
    $bin = "$sysroot\lib\rustlib\$triple\bin"
    if (-not (Test-Path "$bin\llvm-ar.exe")) { & (Find-Tool 'rustup') component add llvm-tools }
    # llvm-ar works as dlltool when it has that name.
    $dlltool = Join-Path $target 'dlltool.exe'
    Copy-Item "$bin\llvm-ar.exe" $dlltool -Force
    $env:CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "$bin\gcc-ld\ld.lld.exe"
    $flags += '-C', 'linker-flavor=ld', '-C', 'link-self-contained=yes', '-C', "dlltool=$dlltool"
}
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f

$run = @('build', '--release', '--locked', '--manifest-path', "$PSScriptRoot\Cargo.toml")
if ($Offline) { $run += '--offline' }
# Cargo writes its progress to stderr, and PowerShell 5 would take that for an error.
$ErrorActionPreference = 'Continue'
& $cargo $run
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$ErrorActionPreference = 'Stop'

New-Item -ItemType Directory -Force (Split-Path $Out) | Out-Null
Copy-Item (Join-Path $target 'release\taktonia.exe') $Out -Force
& "$PSScriptRoot\tools\pack.ps1" -Exe $Out -Bank $Bank -Temp $target
