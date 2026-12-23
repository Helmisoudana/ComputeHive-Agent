# L'agent sous Windows

Prérequis : Windows 10/11, `winget`, Python 3 dans le `PATH`, pilote NVIDIA pour utiliser le GPU.
Commandes à lancer depuis la racine du dépôt.

## 1. Installer et compiler (une fois par PC)

```powershell
powershell -ExecutionPolicy Bypass -File windows\install.ps1 -WithGpu
```

Installe ce qui manque (Rust, `protoc`, outils C++ de Visual Studio), puis compile l'agent. Windows demande une
autorisation administrateur pour les outils C++. Sans `-WithGpu`, PyTorch CUDA n'est pas installé.

## 2. Lancer

```powershell
powershell -ExecutionPolicy Bypass -File windows\run-agent.ps1 -Server 192.168.1.20 -Simulate
```

| Option | Rôle | Défaut |
|---|---|---|
| `-Server` | adresse du PC serveur | `127.0.0.1` |
| `-StoragePort` | API des fichiers : 8081 (docker compose) ou 8080 (`app-modulith`) | `8081` |
| `-Simulate` | `MNIST_TRAIN` factice, sans PyTorch | non |
| `-Python` | autre Python | `.venv`, sinon `python` |
| `-DataDir` | identité, base et cache de l'agent | `~\.computehive-agent` |

Le jeton est lu dans `COMPUTEHIVE_AGENTS_TOKEN`, sinon il est demandé. Le pare-feu du **serveur** doit accepter les
ports 9090 et 8081 ; aucun port n'est à ouvrir sur les PC des agents.

## Différences avec Linux

- Pas d'icône système (D-Bus, Linux uniquement) : l'état se lit dans les logs et le tableau de bord du serveur.
- Python est lancé en UTF-8 (`PYTHONUTF8=1`).
- Ne pas réutiliser le `agent-data/` du dépôt : deux PC avec le même `agent_id` se déconnectent l'un l'autre.
