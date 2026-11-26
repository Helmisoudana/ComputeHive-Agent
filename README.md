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

`job_id: String`, `attempt_id: i64`, `fencing_token: i64`. `Register` est toujours le premier message de la
session. Les messages durables (`CommandAck`, `CheckpointSaved`, `Finished`) passent par l'outbox SQLite et
sont rejoués jusqu'au `Ack` du serveur. Auto-fencing : si le serveur n'envoie plus aucun message pendant
`lease_ms`, les entraînements locaux sont tués (le serveur doit donc `Ack` les messages, heartbeats inclus).

## Contrat Python (voir `examples/train.py`)

`python <entrypoint> --config job.json [--resume checkpoints/latest.pth]` ; stdout : `PROGRESS epoch= step= loss=`,
`CHECKPOINT epoch= step= path=`, `DONE result=<chemin relatif>` ; checkpoint à la demande : fichier `TRIGGER_CHECKPOINT`.

## Compilation et tests

Prérequis : Rust ≥ 1.85 (les crates récentes utilisent l'édition 2024) et `protoc`.

```bash
cargo build --release
cargo test        # unitaires + bout en bout (faux serveur gRPC + P2P + vrai python3)
```

Configuration : variables `AGENT_*` (voir `src/config/settings.rs`). **Changer `AGENT_TICKET_SECRET`** (secret HMAC des tickets P2P).
