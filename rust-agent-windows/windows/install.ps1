# Installe ce qu'il faut pour compiler l'agent sous Windows, puis le compile.
#   powershell -ExecutionPolicy Bypass -File windows\install.ps1 [-WithGpu]
# -WithGpu : cree aussi .venv avec PyTorch CUDA (GPU NVIDIA, environ 3 Go).
# Texte sans accents : PowerShell 5.1 lit mal l'UTF-8 sans BOM.
param([switch]$WithGpu)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Update-SessionPath {
    $env:Path = @(
        [Environment]::GetEnvironmentVariable('Path', 'Machine'),
        [Environment]::GetEnvironmentVariable('Path', 'User'),
        "$HOME\.cargo\bin",
        "$env:LOCALAPPDATA\Microsoft\WinGet\Links"
    ) -join ';'
}

function Test-Tool([string]$Name) {
    return [bool](Get-Command $Name -ErrorAction SilentlyContinue)
}

function Test-CppTools {
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (-not (Test-Path $vswhere)) { return $false }
    $found = & $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    return [bool]$found
}

function Install-Package([string]$Id, [string[]]$Extra = @()) {
    Write-Host "Installation de $Id ..."
    & winget install --id $Id -e --accept-source-agreements --accept-package-agreements @Extra
}

Update-SessionPath
if (-not (Test-Tool 'winget')) { throw 'winget est introuvable : installer "App Installer" depuis le Microsoft Store.' }

if (-not (Test-CppTools)) {
    # Editeur de liens MSVC et SDK Windows : requis par Rust et par SQLite.
    Install-Package 'Microsoft.VisualStudio.2022.BuildTools' @('--override',
        '--passive --wait --norestart --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended')
}
if (-not (Test-Tool 'cargo')) { Install-Package 'Rustlang.Rustup' }
if (-not (Test-Tool 'protoc')) { Install-Package 'Google.Protobuf' }
Update-SessionPath

if (-not (Test-CppTools)) { throw 'Outils C++ absents : relancer le script, ou redemarrer le PC si Windows le demande.' }
foreach ($tool in 'cargo', 'protoc') {
    if (-not (Test-Tool $tool)) { throw "$tool est introuvable : ouvrir un nouveau terminal et relancer le script." }
}
if (-not (Test-Tool 'python')) { throw 'Python est introuvable : installer Python 3 (python.org) et cocher "Add to PATH".' }

Push-Location $root
try {
    & cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'La compilation a echoue.' }

    if ($WithGpu) {
        if (-not (Test-Path '.venv')) { & python -m venv .venv }
        $venvPython = Join-Path $root '.venv\Scripts\python.exe'
        & $venvPython -m pip install torch torchvision --index-url https://download.pytorch.org/whl/cu126
        if ($LASTEXITCODE -ne 0) { throw "L'installation de PyTorch a echoue." }
        & $venvPython -c "import torch; print('PyTorch', torch.__version__, '- CUDA disponible :', torch.cuda.is_available())"
    }
}
finally { Pop-Location }

Write-Host 'Agent pret : target\release\rust-agent.exe' -ForegroundColor Green
