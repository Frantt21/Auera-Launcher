<#
.SYNOPSIS
    Lanza Auera en modo desarrollo (Vite + Tauri) con el entorno MSVC listo.

USO
    .\dev.ps1                 -> npm run tauri dev
    .\dev.ps1 --no-watch      -> npm run tauri dev -- --no-watch

    Desde cmd.exe:
        powershell -NoProfile -ExecutionPolicy Bypass -File .\dev.ps1

NOTA
    Tauri compila Rust, así que hace falta el entorno de MSVC. Se prefiere
    Build Tools 2026 porque Community tiene el toolset 14.52 incompleto.
#>
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$TauriArgs = @()
)

$ErrorActionPreference = 'Stop'

# Ejecutar siempre desde la raíz del repositorio, se invoque desde donde se invoque.
Set-Location -LiteralPath $PSScriptRoot

$vcvarsCandidates = @(
    'C:\Program Files (x86)\Microsoft Visual Studio\18\BuildTools\VC\Auxiliary\Build\vcvars64.bat',
    'C:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat'
)

$vcvars = $vcvarsCandidates | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $vcvars) {
    throw 'No se encontro vcvars64.bat de Visual Studio 2026 (x64).'
}

Write-Host "Inicializando entorno MSVC: $vcvars" -ForegroundColor Cyan

# vcvars64.bat es un .bat: se ejecuta en cmd.exe y se importa el entorno resultante.
$lines = & cmd.exe /d /c ('call "' + $vcvars + '" && set')
if ($LASTEXITCODE -ne 0) {
    throw "vcvars64.bat fallo con codigo de salida $LASTEXITCODE."
}

foreach ($line in $lines) {
    if ($line -notmatch '^([^=]+)=(.*)$') { continue }
    $name = $Matches[1]
    if ($name.StartsWith('=')) { continue } # variables internas de cmd (=C:, =ExitCode, ...)
    Set-Item -Path "Env:$name" -Value $Matches[2]
}

# Primer arranque o dependencias borradas: instalar antes de lanzar Vite/Tauri.
if (-not (Test-Path -LiteralPath 'node_modules')) {
    Write-Host 'Instalando dependencias (npm install)...' -ForegroundColor Cyan
    & npm install
    if ($LASTEXITCODE -ne 0) {
        Write-Error "npm install fallo con codigo de salida $LASTEXITCODE."
        exit $LASTEXITCODE
    }
}

$npm = Get-Command npm.cmd -ErrorAction SilentlyContinue
if (-not $npm) {
    $npm = Get-Command npm -ErrorAction SilentlyContinue
}
if (-not $npm) {
    throw 'npm no esta en PATH.'
}

$argumentos = @('run', 'tauri', 'dev')
if ($TauriArgs.Count) {
    $argumentos += @('--') + $TauriArgs
}

Write-Host ("npm " + ($argumentos -join ' ')) -ForegroundColor Cyan

& $npm.Source @argumentos
if ($LASTEXITCODE -ne 0) {
    Write-Error "npm run tauri dev fallo con codigo de salida $LASTEXITCODE."
    exit $LASTEXITCODE
}
