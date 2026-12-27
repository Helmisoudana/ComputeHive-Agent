# ComputeHive Agent — corrections apportées à Archive(9)

## Corrections

1. **Configuration stockage** — `AGENT_STORAGE_URL` reste prioritaire. À défaut, l'agent dérive le port 8080 du modulith à partir de l'URL gRPC. Le mode Docker Compose doit configurer explicitement `http://HOTE:8081`.
2. **Prévalidation stockage** — `AGENT_VALIDATE_STORAGE=true` vérifie au démarrage la route Checkpoint et le Bearer. Le test utilise une clé invalide (tentative/epoch à zéro) que le contrôleur Java rejette en HTTP 400. HTTP 401/403 signale un jeton incorrect ; HTTP 404 signale une mauvaise application/URL.
3. **Classification des erreurs de préparation** — les erreurs réseau, timeout, HTTP 408/429 et 5xx sont `INTERRUPTED` (réattribuables). Les erreurs définitives telles que 400/401/403/404, un script absent ou un ZIP invalide sont `FAILED`.
4. **Checkpoint P1** — les échecs de réplication gardent le chemin local, arrêtent le processus si nécessaire, attendent les réplications en vol et retentent les checkpoints encore nécessaires une fois. Un checkpoint plus récent confirmé rend une epoch antérieure inutile.
5. **Outbox durable** — un message durable n'est plus envoyé si son écriture SQLite échoue. Un checkpoint n'avance pas l'epoch locale et ne déclenche pas la suppression d'anciens fichiers si `CheckpointSaved` n'a pas pu être persisté.
6. **Nettoyage sûr** — `Finished` est écrit dans l'outbox avant le nettoyage du workspace. Si cette écriture échoue, le répertoire du job est conservé.
7. **Validation des jobs** — validation des paramètres d'entraînement, du runtime, du JSON utilisateur, de l'unicité de l'archive CODE, des clés/SHA/taille des fichiers et des noms de datasets.
8. **Résultat MNIST local** — le script émet `DONE ... result=checkpoints/epoch_N.pth`; l'agent conserve le workspace pour ne pas effacer le modèle final.
9. **Secrets** — le fichier `.env` reçu n'est pas redistribué. Un `.env.example` sans secret réel est fourni.

## Limites qui nécessitent le serveur Java

- Le `worker.proto` de l'agent est identique au contrat Java, mais le Java fourni ignore encore `Finished.result_key`, `result_sha256` et `result_size_bytes`.
- Le serveur Java de l'archive ne possède pas de route d'upload/téléchargement des résultats. Le modèle final est donc conservé localement sur le worker, pas encore téléchargeable depuis le dashboard.
- Le code Java fourni ne présente pas de service d'émission des tickets P2P. Le composant P2P Rust ne peut pas être considéré comme une chaîne complète sans cette partie serveur.
- Le serveur n'annonce pas `storage_url` dans `Registered`; le choix de port reste configuré dans l'environnement de l'agent.

## Vérifications effectuées ici

- `Cargo.toml` analysé comme TOML valide.
- `proto/worker.proto` comparé au contrat de `Archive(6)` : identique.
- `scripts/mnist_train.py` compilé avec `py_compile` : syntaxe Python valide.
- Archive de livraison : `.env` exclu, sources/tests/contrat inclus.
- **Non exécuté** : `cargo fmt`, `cargo check`, `cargo test` et tests d'intégration Rust, car `cargo`, `rustc` et `rustfmt` ne sont pas installés dans l'environnement de préparation. Il faudra les exécuter sur openSUSE avant déploiement.


### Mode de simulation des tests

Quand `AGENT_SIMULATE=1`, le script MNIST exécute un entraînement factice et n'importe
pas PyTorch/torchvision. L'agent ignore donc `requirements.txt` dans ce mode afin
que les tests d'intégration ne téléchargent pas les dépendances GPU/CPU volumineuses.
En mode normal (variable absente ou différente de `1`), les requirements sont
installés dans le venv propre au job, puis `.venv` est supprimé à la fin.
