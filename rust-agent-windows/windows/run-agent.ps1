# Lance l'agent sous Windows. Arret : Ctrl+C.
#   powershell -ExecutionPolicy Bypass -File windows\run-agent.ps1 [-Server 192.168.1.20] [-Simulate]
# Les options passees ici sont prioritaires sur le fichier .env ; sans .env, le jeton est demande.
param(
    [string]$Server = '',
    [int]$GrpcPort = 9090,
    [int]$StoragePort = 8081,   # 8081 avec docker compose (M/P), 8080 avec app-modulith (M/1)
    [string]$Python = '',
    [string]$DataDir = '',
    [switch]$Simulate           # entrainement factice, sans PyTorch
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root 'target\release\rust-agent.exe'
if (-not (Test-Path $exe)) { throw 'Agent non compile : lancer d''abord windows\install.ps1.' }

$envFile = Join-Path $root '.env'
$envText = if (Test-Path $envFile) { Get-Content $envFile -Raw -Encoding UTF8 } else { '' }

# Vrai si la variable est deja definie (session ou .env) : ne pas l'ecraser.
function Test-Setting([string]$Name) {
    return [bool][Environment]::GetEnvironmentVariable($Name) -or ($envText -match "(?m)^\s*$Name\s*=\s*\S")
}

if ($Server) { $env:AGENT_SERVER_URL = "http://${Server}:$GrpcPort" }
if ($Server -or $PSBoundParameters.ContainsKey('StoragePort') -or -not (Test-Setting 'AGENT_STORAGE_URL')) {
    $storageHost = if ($Server) { $Server } else { '127.0.0.1' }
    $env:AGENT_STORAGE_URL = "http://${storageHost}:$StoragePort"
}

if ($Python) { $env:AGENT_PYTHON = $Python }
elseif (-not (Test-Setting 'AGENT_PYTHON')) {
    $venvPython = Join-Path $root '.venv\Scripts\python.exe'
    $env:AGENT_PYTHON = if (Test-Path $venvPython) { $venvPython } else { 'python' }
}

# Chemin court et hors du depot : chaque PC garde son agent_id, et les chemins de PyTorch
# restent sous la limite de 260 caracteres de Windows.
if ($DataDir) { $env:AGENT_DATA_DIR = $DataDir }
elseif (-not (Test-Setting 'AGENT_DATA_DIR')) { $env:AGENT_DATA_DIR = Join-Path $HOME '.computehive-agent' }

if (-not (Test-Setting 'COMPUTEHIVE_AGENTS_TOKEN')) {
    $secure = Read-Host 'Jeton des agents (COMPUTEHIVE_AGENTS_TOKEN du serveur)' -AsSecureString
    $env:COMPUTEHIVE_AGENTS_TOKEN = (New-Object System.Net.NetworkCredential('', $secure)).Password
}
# Sans configuration P2P : ecoute locale uniquement, avec un secret aleatoire.
if (-not (Test-Setting 'AGENT_P2P_BIND')) { $env:AGENT_P2P_BIND = '127.0.0.1:7000' }
if (-not (Test-Setting 'AGENT_TICKET_SECRET')) { $env:AGENT_TICKET_SECRET = [guid]::NewGuid().ToString('N') }
if ($Simulate) { $env:AGENT_SIMULATE = '1' }

# L'agent lit .env et ./scripts depuis le repertoire courant.
Push-Location $root
try { & $exe run }
finally { Pop-Location }
exit $LASTEXITCODE
