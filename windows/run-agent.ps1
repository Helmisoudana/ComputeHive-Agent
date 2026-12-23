# Lance l'agent sous Windows. Arret : Ctrl+C.
#   powershell -ExecutionPolicy Bypass -File windows\run-agent.ps1 -Server 192.168.1.20 [-Simulate]
# Jeton : variable COMPUTEHIVE_AGENTS_TOKEN, sinon il est demande.
param(
    [string]$Server = '127.0.0.1',
    [int]$GrpcPort = 9090,
    [int]$StoragePort = 8081,   # 8081 avec docker compose (M/P), 8080 avec app-modulith (M/1)
    [string]$Python = '',
    [string]$DataDir = (Join-Path $HOME '.computehive-agent'),
    [switch]$Simulate           # entrainement factice, sans PyTorch
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\rust-agent.exe'
if (-not (Test-Path $exe)) { throw 'Agent non compile : lancer d''abord windows\install.ps1.' }

if (-not $Python) {
    $venvPython = Join-Path $root '.venv\Scripts\python.exe'
    $Python = if (Test-Path $venvPython) { $venvPython } else { 'python' }
}

if (-not $env:COMPUTEHIVE_AGENTS_TOKEN) {
    $secure = Read-Host 'Jeton des agents (COMPUTEHIVE_AGENTS_TOKEN du serveur)' -AsSecureString
    $env:COMPUTEHIVE_AGENTS_TOKEN = (New-Object System.Net.NetworkCredential('', $secure)).Password
}

$env:AGENT_SERVER_URL = "http://${Server}:$GrpcPort"
$env:AGENT_STORAGE_URL = "http://${Server}:$StoragePort"
$env:AGENT_PYTHON = $Python
$env:AGENT_SCRIPTS_DIR = Join-Path $root 'scripts'
# Hors du depot : chaque PC garde ainsi son propre agent_id.
$env:AGENT_DATA_DIR = $DataDir
# Les jobs n'utilisent plus le P2P : ecoute locale uniquement, avec un secret aleatoire.
if (-not $env:AGENT_P2P_BIND) { $env:AGENT_P2P_BIND = '127.0.0.1:7000' }
if (-not $env:AGENT_TICKET_SECRET) { $env:AGENT_TICKET_SECRET = [guid]::NewGuid().ToString('N') }
$env:AGENT_SIMULATE = if ($Simulate) { '1' } else { '0' }

Write-Host "Serveur : $env:AGENT_SERVER_URL | fichiers : $env:AGENT_STORAGE_URL | Python : $Python"
& $exe run
exit $LASTEXITCODE
