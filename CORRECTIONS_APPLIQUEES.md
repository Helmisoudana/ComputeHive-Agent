# Corrections appliquées – migration Worker v1

## Fichiers remplacés/modifiés
- `proto/worker.proto`: RPC `Connect` renommé `Communicate` pour éviter le conflit avec la méthode de connexion générée par Tonic.
- `src/infrastructure/grpc/grpc_client.rs`: client gRPC utilise `WorkerGatewayClient::communicate`; helper nommé `open_session`.
- `src/infrastructure/grpc/mapper.rs`: mapping des messages v1 (`AgentMessage`, `ServerCommand`, `Outcome`, `StopReason`).
- `src/application/use_cases/launch_job.rs`: vérifie l'absence de sources avant l'entrypoint pour retourner le motif explicite `no_sources`.
- `tests/fakes/mock_server.rs`: implémente `WorkerGateway::communicate` et `CommunicateStream`.
- `tests/fakes/mod.rs`: fournit `agents_token` et le passe à `GrpcServer::new`.
- `tests/integration/e2e.rs`: remplace les tests écrits pour l'ancien protocole par des tests d'intégration du contrat v1.

## Limitation bloquante du contrat v1 fourni
Le `LaunchJob` v1 fourni ne contient pas d'entrypoint, de source d'artefact, d'adresse P2P ni de sink. Or le domaine et le moteur d'exécution de cette version de l'agent ont besoin de ces éléments pour télécharger le script et exécuter un job. En conséquence, le test v1 vérifie que le lancement est refusé avec `no_sources` au lieu de prétendre qu'un entraînement Python fonctionne.

Pour rétablir un vrai test bout-en-bout d'entraînement, le contrat serveur/agent doit définir le mécanisme de résolution/téléchargement du `job_type` et des artefacts, ainsi que la publication des résultats/checkpoints. Ces champs ne sont pas ajoutés ici car ils ne figurent pas dans le proto fourni.

## Vérification
Le conteneur de préparation ne dispose pas de `cargo`; `cargo check --all-targets` et `cargo test --all-targets` n'ont donc pas pu être exécutés ici. Il faut les exécuter localement après extraction.
