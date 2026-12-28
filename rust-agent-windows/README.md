# rust-agent — architecture hexagonale

Agent distribué (Worker + Source) : il se connecte au serveur en gRPC (flux bidirectionnel),
exécute des entraînements Python, échange les artefacts en P2P et réplique les checkpoints.

## Couches

| Couche | Contenu | Dépend de |
|---|---|---|
| `domain/` | modèles, messages, validation pure des chemins/identifiants | rien |
| `application/ports/` | contrats : `ServerPort`, `TransferPort`, `ProcessRunnerPort`, `WorkspacePort`, `PersistencePort`, `MonitorPort`, `CheckpointPort`, `ArtifactPort` | domain |
| `application/context.rs` | `AppContext` (ports + état partagé : jobs, session, lease) | ports |
| `application/use_cases/` | **toute la logique** : `register_agent`, `send_heartbeat`, `collect_telemetry`, `handle_command`, `launch_job`, `run_job` (superviseur), `stop_job`, `save_checkpoint`, `resume_job`, `transfer_artifact`, `recover_jobs` | ports, domain |
| `application/session.rs` | reconnexion gRPC (backoff) + rejeu de l'outbox | use cases |
| `infrastructure/` | adaptateurs : gRPC (tonic), P2P TCP signé HMAC, SQLite, système de fichiers, `PythonRunner`, `sysinfo`/`nvidia-smi` | application |
| `infrastructure/agent_runtime.rs` | racine de composition (câblage + CLI) | tout |

Les use cases passent par les ports, sauf `run_job`, qui appelle directement `python_env` et `http_storage::is_retryable_error`
(comme dans l'agent Linux).

## Contrat serveur

`proto/worker.proto` est la copie du contrat serveur, avec la méthode `Communicate` (le serveur doit utiliser le même nom).
`Register` est le premier message. `CommandAck`, `CheckpointSaved` et `Finished` restent dans l'outbox SQLite jusqu'à
`Ack(message_id)`. Sans message du serveur pendant le bail, les entraînements sont arrêtés (`FENCED`). Fencing par `attempt_id`.

HTTP (jeton `Authorization: Bearer`) : `PUT`/`GET /api/checkpoints/{job}/attempts/{n}/epochs/{n}`, `GET /api/files/{key}`, `PUT /api/files/{sha256}`.

| Variable | Rôle | Défaut |
|---|---|---|
| `AGENT_SERVER_URL` | gRPC | `http://127.0.0.1:9090` |
| `AGENT_STORAGE_URL` | API HTTP | URL annoncée par le serveur, sinon même hôte, port 8080 |
| `AGENT_VALIDATE_STORAGE` | vérifie l'API de stockage après `Register` | `true` |
| `AGENT_SCRIPTS_DIR` | scripts des types prédéfinis | `./scripts` |
| `COMPUTEHIVE_AGENTS_TOKEN` | jeton partagé | vide |

## Contrat Python (voir `examples/train.py`)

`python <script> --config job.json [--resume checkpoints/latest.pth]` ; stdout : `PROGRESS epoch= total= loss=`,
`CHECKPOINT epoch= path=` (un par epoch, à partir de 1), `DONE accuracy= [result=]` (sans `result`, le dernier checkpoint est le résultat).
Job utilisateur : répertoire courant du job, code dans `code/`, datasets dans `data/<name>/`.
`scripts/mnist_train.py` demande PyTorch et torchvision.

## Installer et lancer sous Windows

Prérequis : Windows 10/11, `winget`, Python 3 dans le `PATH`, pilote NVIDIA pour utiliser le GPU.
Commandes à lancer depuis `rust-agent-windows\` :

```powershell
powershell -ExecutionPolicy Bypass -File windows\install.ps1
powershell -ExecutionPolicy Bypass -File windows\run-agent.ps1 -Server 192.168.1.20
```

`install.ps1` installe ce qui manque (Rust, `protoc`, outils C++) et compile. `run-agent.ps1` accepte aussi `-StoragePort`
(8081 avec docker compose, 8080 avec le modulith), `-Python`, `-DataDir` et `-Simulate` (entraînement factice).
La configuration peut aussi être mise dans `.env` (copier `.env.example`) ; les options du script sont prioritaires.

## Fonctionnement identique à l'agent Linux

Le code métier est le même que dans `rust-agent-linux/` : checkpoints envoyés dans l'ordre puis retentés, résultat final
déposé sur `/api/files/{sha256}`, fin des logs jointe aux échecs (secrets masqués), venv par job si un `requirements.txt`
est fourni, URL de stockage annoncée par le serveur, validation des jobs, configuration par `.env`, icône système.

| Point | Adaptation Windows |
|---|---|
| Icône système | zone de notification (`tray_windows.rs`) au lieu de D-Bus ; mêmes entrées de menu |
| PyTorch d'un `requirements.txt` | PyPI n'a que la version CPU : avec un GPU NVIDIA, l'agent installe d'abord `torch`, `torchvision` et `torchaudio` depuis l'index CUDA `cu126`, sauf si le fichier choisit son propre index |
| Arrêt pendant `pip install` | tout l'arbre de processus est tué, puis `.venv` est supprimé |
| Arrêt de l'agent | Ctrl+C, Ctrl+Break, fermeture de la console, arrêt du PC |
| Fichiers en lecture seule | attribut retiré avant suppression |
| Longueur des chemins | garder un `AGENT_DATA_DIR` court : PyTorch approche la limite de 260 caractères |

## Compilation et tests

Prérequis : Rust ≥ 1.85 (les crates récentes utilisent l'édition 2024) et `protoc`.

```bash
cargo build --release
cargo test        # unitaires + bout en bout (faux serveur gRPC + P2P + vrai python3)
```

Configuration : variables `AGENT_*` (voir `src/config/settings.rs`). **Changer `AGENT_TICKET_SECRET`** (secret HMAC des tickets P2P).
