# ComputeHive Rust Agent

Agent worker Rust pour ComputeHive : inscription gRPC, heartbeat/lease, admission des jobs,
exécution Python, transfert des artefacts, checkpoints vérifiés, reprise, arrêt/fencing,
outbox durable et rôle de source P2P.

## 1. Prérequis

- Rust stable et Cargo.
- `protoc` (compilateur Protocol Buffers, requis par `build.rs`).
- Python 3.

Sur openSUSE, installer les dépendances système avec :

```bash
sudo zypper install protobuf-devel protobuf-compiler python3
```
- Accès réseau au serveur ComputeHive.
- `COMPUTEHIVE_AGENTS_TOKEN` identique à celui configuré côté serveur.
- `AGENT_TICKET_SECRET` non vide pour le vérificateur local des tickets P2P.
- Pour `MNIST_TRAIN` réel : PyTorch et torchvision dans l'environnement Python choisi.
  Sur NVIDIA, installer une version PyTorch compatible avec le pilote CUDA local.

## 2. Configuration

```bash
cp .env.example .env
$EDITOR .env
```

| Déploiement | gRPC | API HTTP de stockage |
|---|---|---|
| Modulith | `HOTE:9090` | `http://HOTE:8080` |
| Docker Compose séparé | `HOTE:9090` | `http://HOTE:8081` |

`AGENT_STORAGE_URL` doit être explicite pour le mode séparé. `AGENT_VALIDATE_STORAGE=true`
vérifie au démarrage l'endpoint Checkpoint et le Bearer. L'agent s'arrête si l'URL pointe
vers la mauvaise application ou si le jeton est refusé.

`AGENT_P2P_BIND` est l'interface locale d'écoute. `AGENT_P2P_HOST` doit être l'adresse IP/DNS
du worker joignable par les autres agents et par le serveur ; ne pas laisser `127.0.0.1`
sur un réseau multi-machines. Ouvrir le port TCP choisi dans le pare-feu.

## 3. Compilation et lancement

```bash
cargo fmt --check
cargo check
cargo test
cargo run -- run
```

Commandes locales :

```bash
cargo run -- status
cargo run -- jobs
cargo run -- artifacts
cargo run -- publish ./mon-artefact.zip --kind dataset
```

## 4. Exécution des jobs

### Job prédéfini MNIST

Le serveur envoie `job_type=MNIST_TRAIN` et les paramètres `epochs`, `learning_rate` et
`batch_size`. `scripts/mnist_train.py` (fourni dans cette archive) émet :

- `PROGRESS epoch=... total=... loss=...`
- `CHECKPOINT epoch=... path=...`
- `DONE accuracy=...`

Pour tester le pipeline sans PyTorch/MNIST :

```bash
AGENT_SIMULATE=1 cargo run -- run
```

`AGENT_SIMULATE=1` est destiné aux tests/démonstrations, pas à un entraînement réel.

### Jobs utilisateur

Le serveur transmet un ZIP `CODE`, zéro ou plusieurs ZIP `DATASET`, un `entrypoint` relatif
dans `code/` et un `config_json`. L'agent vérifie les SHA-256, refuse les chemins ZIP dangereux,
extrait le code dans le workspace et les datasets en lecture seule sous `data/`.

Le script doit accepter `--config job.json` et émettre les lignes stdout du protocole.
Pour la reprise, il reçoit aussi `--resume checkpoints/latest.pth`.

## 5. Fiabilité des checkpoints

Un checkpoint n'est annoncé au serveur qu'après :
1. résolution sûre du chemin dans le workspace ;
2. calcul du SHA-256 et de la taille ;
3. dépôt HTTP réussi ;
4. persistance de `CheckpointSaved` dans l'outbox SQLite.

Les deux derniers checkpoints confirmés sont conservés localement. En cas d'échec, le processus
est arrêté, les réplications en vol sont terminées, puis les checkpoints échoués encore nécessaires
sont retentés une fois. Le job est déclaré `FAILED` si aucun checkpoint plus récent n'a été confirmé.
Le workspace n'est pas nettoyé si `Finished` n'a pas été persisté dans l'outbox.

## 6. Résultats

Le Protobuf contient `result_key`, `result_sha256` et `result_size_bytes`, mais le serveur Java
fourni dans l'archive de référence n'expose pas de route de dépôt des résultats ni de configuration
visible d'émission des tickets P2P. L'agent conserve donc localement le workspace lorsqu'un script
émet `DONE result=...`. La publication centralisée des modèles et l'orchestration P2P complète
nécessitent des endpoints/services complémentaires côté serveur ; aucun endpoint non existant
n'est inventé par cet agent.

## 7. Données locales

`agent-data/` contient l'identité, la base SQLite, l'outbox, le cache et les workspaces. Ne pas
supprimer ce dossier pendant une exécution ou avant d'avoir récupéré les données locales utiles.

## Dépendances Python par job

Pour un job personnalisé, placez `requirements.txt` à la racine de l'archive CODE ou dans `code/` (à côté du code). L'agent crée alors `work/<job>/<attempt>/.venv`, installe les paquets avec `pip`, puis exécute le script avec le Python de cet environnement. Pour les jobs prédéfinis, un `requirements.txt` placé à côté du script dans `AGENT_SCRIPTS_DIR` est également pris en charge.

Le venv est supprimé à la fin de chaque tentative, y compris si l'installation échoue, si le job est arrêté ou si Python échoue. Les checkpoints, logs et fichiers de résultat ne sont pas supprimés par ce nettoyage ciblé. Sans `requirements.txt`, l'agent utilise `AGENT_PYTHON` comme avant. L'installation pip est limitée à 30 minutes.

Exemple d'archive CODE :

```text
code.zip
├── requirements.txt
├── train.py
└── src/
    └── model.py
```

Le worker doit disposer d'un Python compatible et du module `venv` (sur openSUSE, vérifier que le paquet fournissant `venv` pour cette version de Python est installé). Le fichier `scripts/requirements.txt` fourni installe PyTorch et torchvision pour MNIST ; pour une machine GPU, adapter les versions et l'index PyTorch au pilote/runtime CUDA installés. Le worker doit avoir accès à l'index pip configuré.


## Publication du résultat final vers ComputeHive

À la fin d'un entraînement, le script Python doit écrire une ligne de protocole, par exemple :

```text
DONE accuracy=0.95 result=checkpoints/model_final.pth
```

L'agent résout le chemin dans le workspace du job, calcule le SHA-256, puis envoie le fichier au serveur avec `PUT /api/files/{sha256}` et le jeton Bearer des agents. Il attend et vérifie le reçu (`sha256`, `sizeBytes`) avant d'envoyer le message gRPC `Finished` avec `result_key`, `result_sha256` et `result_size_bytes`. Le backend vérifie ensuite que le fichier existe dans FileStore avant de marquer le job comme réussi.

Si `DONE` ne contient pas `result=...`, le dernier checkpoint confirmé est utilisé comme résultat final lorsqu'il existe. Sans résultat ni checkpoint, le job peut réussir mais ne disposera pas de fichier téléchargeable.

Le téléchargement côté utilisateur est exposé par le backend sur `GET /api/jobs/{jobId}/result` (authentification utilisateur et contrôle du propriétaire du job).
