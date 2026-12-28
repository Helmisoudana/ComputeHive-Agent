# ComputeHive Rust Agent — correction du téléchargement des résultats

## Cause corrigée

L'agent interprétait `DONE result=...`, mais ne déposait jamais le fichier final sur le serveur. Le mapper gRPC envoyait donc systématiquement `result_key`, `result_sha256` et `result_size_bytes` vides.

## Nouveau flux

1. Le script Python écrit son artefact final dans le répertoire du job.
2. Il annonce `DONE accuracy=0.95 result=model-final.pth`.
3. L'agent résout le chemin relatif dans le workspace (protection contre traversal et liens symboliques), vérifie que le fichier existe et n'est pas vide.
4. L'agent calcule le SHA-256 puis envoie le fichier en streaming via `PUT /api/files/{sha256}` avec `Authorization: Bearer <COMPUTEHIVE_AGENTS_TOKEN>`.
5. L'agent vérifie le reçu JSON `key`, `sha256`, `sizeBytes`.
6. Seulement après l'upload réussi, l'agent envoie `Finished` avec les métadonnées du résultat.
7. Le backend existant `ResultVerifier` associe le résultat au job. Le propriétaire ou un administrateur peut le récupérer via `GET /api/jobs/{id}/result`.

## Fichiers modifiés

- `src/application/ports/storage_port.rs` : ajout de `upload_result`.
- `src/infrastructure/storage/http_storage.rs` : upload HTTP en flux, retries, vérification du reçu.
- `src/application/use_cases/run_job.rs` : résolution sûre, hash, upload avant `Finished`.
- `src/domain/job/job.rs` et `src/domain/agent/agent.rs` : métadonnées du résultat dans les objets de domaine/outbox.
- `src/infrastructure/grpc/mapper.rs` : propagation des champs dans le message Protobuf `Finished`.
- `src/application/use_cases/recover_jobs.rs`, `launch_job.rs` : valeurs vides pour les fins sans résultat.
- `scripts/mnist_train.py` : sauvegarde `model-final.pth` en mode réel et simulation, puis annonce `result=model-final.pth`.
- `examples/train.py` : exemple de contrat `DONE ... result=...`.
- `tests/integration/flow.rs` : faux serveur HTTP accepte `PUT /api/files/{sha256}` et vérifie le reçu; le test MNIST vérifie la présence du résultat.
- `README.md` : documentation du contrat.

## Contrat obligatoire des scripts

Pour rendre un fichier téléchargeable, un script doit produire le fichier et imprimer une seule ligne de fin telle que :

```text
DONE accuracy=0.95 result=model-final.pth
```

Le chemin est relatif au répertoire de travail du job. Le fichier doit exister et être non vide avant cette ligne. Si le script imprime seulement `DONE accuracy=...`, le job peut être terminé, mais aucun résultat n'est attaché.

## Compilation et tests

Le test Python du script `scripts/mnist_train.py` en mode simulation a été exécuté avec succès et a produit `model-final.pth`.

La suite Rust `cargo test` n'a pas pu être exécutée dans l'environnement de préparation car l'exécutable `cargo` n'y est pas installé. À exécuter sur la machine de développement :

```bash
cargo fmt
cargo test
cargo build --release
```

## Déploiement

Après remplacement du dossier de l'agent, reconstruire et redémarrer l'agent Rust. Les anciens jobs `DONE` sans résultat ne peuvent pas être réparés rétroactivement : il faut relancer l'entraînement avec le nouvel agent pour produire et envoyer le modèle.
