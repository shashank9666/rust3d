[CmdletBinding()]
param(
    [Parameter(Position = 0)][string]$Project,
    [switch]$Release,
    [string]$MingwBin
)

$ErrorActionPreference = 'Stop'
$repo = Split-Path -Parent $PSScriptRoot
$cargo = (Get-Command cargo.exe -CommandType Application).Source
$rustc = (Get-Command rustc.exe -CommandType Application).Source
$rustInfo = & $rustc -vV
if ($LASTEXITCODE -ne 0) { throw 'Could not detect the active Rust toolchain.' }
$originalPath = $env:Path
$projectPath = if ($Project) { (Resolve-Path -LiteralPath $Project).Path }

Push-Location -LiteralPath $repo
try {
    if ($rustInfo -contains 'host: x86_64-pc-windows-gnu') {
        $required = @('libstdc++-6.dll', 'libgcc_s_seh-1.dll', 'libwinpthread-1.dll')
        $folders = if ($MingwBin) {
            (Resolve-Path -LiteralPath $MingwBin).Path
        } else {
            Get-Command 'g++.exe' -CommandType Application -All -ErrorAction SilentlyContinue |
                ForEach-Object { Split-Path -Parent $_.Source }
        }
        $runtime = $folders | Where-Object {
            $dir = $_
            @($required | Where-Object { -not (Test-Path -LiteralPath (Join-Path $dir $_) -PathType Leaf) }).Count -eq 0
        } | Select-Object -First 1
        if (-not $runtime) {
            throw 'Could not find the three MinGW runtime DLLs together. Pass -MingwBin with your 64-bit MinGW bin directory.'
        }
        # The GNU Rust install may ship only part of the runtime. Resolve all
        # three DLLs from the same MinGW installation, for this run only.
        $env:Path = "$runtime;$originalPath"
    }
    $argsForCargo = @('run', '--locked')
    if ($Release) { $argsForCargo += '--release' }
    if ($Project) { $argsForCargo += @('--', $projectPath) }
    & $cargo @argsForCargo
    $exitCode = $LASTEXITCODE
} finally {
    $env:Path = $originalPath
    Pop-Location
}
exit $exitCode
