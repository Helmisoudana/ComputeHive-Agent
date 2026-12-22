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

Les use cases n'importent **aucun** adaptateur : `grep -r "infrastructure" src/application` ne renvoie rien.

## Contrat serveur

`proto/worker.proto` est la copie du contrat serveur, avec la méthode `Communicate` (le serveur doit utiliser le même nom).
`Register` est le premier message. `CommandAck`, `CheckpointSaved` et `Finished` restent dans l'outbox SQLite jusqu'à
`Ack(message_id)`. Sans message du serveur pendant le bail, les entraînements sont arrêtés (`FENCED`). Fencing par `attempt_id`.

HTTP (jeton `Authorization: Bearer`) : `PUT`/`GET /api/checkpoints/{job}/attempts/{n}/epochs/{n}`, `GET /api/files/{key}`.

| Variable | Rôle | Défaut |
|---|---|---|
| `AGENT_SERVER_URL` | gRPC | `http://127.0.0.1:9090` |
| `AGENT_STORAGE_URL` | API HTTP | même hôte, port 8080 (8081 avec le docker-compose M/P) |
| `AGENT_SCRIPTS_DIR` | scripts des types prédéfinis | `./scripts` |
| `COMPUTEHIVE_AGENTS_TOKEN` | jeton partagé | vide |

## Contrat Python (voir `examples/train.py`)

`python <script> --config job.json [--resume checkpoints/latest.pth]` ; stdout : `PROGRESS epoch= total= loss=`,
`CHECKPOINT epoch= path=` (un par epoch, à partir de 1), `DONE accuracy=`.
Job utilisateur : répertoire courant du job, code dans `code/`, datasets dans `data/<name>/`.
`scripts/mnist_train.py` demande PyTorch et torchvision.

## Compilation et tests

Prérequis : Rust ≥ 1.85 (les crates récentes utilisent l'édition 2024) et `protoc`.

```bash
cargo build --release
cargo test        # unitaires + bout en bout (faux serveur gRPC + P2P + vrai python3)
```

Configuration : variables `AGENT_*` (voir `src/config/settings.rs`). **Changer `AGENT_TICKET_SECRET`** (secret HMAC des tickets P2P).
