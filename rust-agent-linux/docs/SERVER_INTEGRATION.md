# Vérifications/corrections côté serveur Java

## Contrat gRPC

Le serveur contient déjà `Registered.storage_url = 4` et le renseigne dans `ProtoTranslator.toRegistered(...)`. L'archive agent initiale ne contenait pas ce champ. Le `proto/worker.proto` de l'agent corrigé est maintenant copié à l'identique depuis `contracts/worker-proto/src/main/proto/worker.proto`; régénérer les classes Java/Rust lors du build normal.

Le serveur doit conserver `computehive.grpc.storage-url` (variable `AGENT_STORAGE_URL`) configuré vers l'API HTTP réellement exposée par `app-scheduling`, par exemple `http://app-scheduling:8081` dans le réseau Docker. En local, utiliser l'URL et le port de l'API scheduling réellement exposée. Le serveur ne doit pas annoncer une URL interne Docker à un agent situé hors du réseau Docker : dans ce cas, configurer une URL joignable par le worker.

L'agent corrigé applique `Registered.storage_url` si `AGENT_STORAGE_URL` n'est pas défini localement. Une valeur locale explicite garde la priorité.

## Soumission des dépendances Python

Aucune modification du DTO `SubmitJobRequest.Code` n'est nécessaire pour les requirements : ils voyagent dans l'archive ZIP CODE, comme les autres fichiers. Pour un job CUSTOM, inclure `requirements.txt` à la racine du ZIP CODE ou dans le dossier `code/` extrait. Le champ `entrypoint` reste un chemin relatif dans l'archive, par exemple `train.py` ou `src/train.py`. Le serveur doit continuer à transmettre l'archive CODE sans extraire/filtrer `requirements.txt`.

Pour `MNIST_TRAIN`, le worker doit déployer `scripts/mnist_train.py` et `scripts/requirements.txt` depuis l'archive de l'agent corrigé. Le serveur ne choisit pas les packages et ne lance pas pip.

## Points serveur à vérifier avant déploiement

1. `AGENT_STORAGE_URL` doit être accessible depuis les workers et viser le bon service/port.
2. Les règles de sécurité doivent autoriser le Bearer worker sur `GET /api/files/{sha256}` et les routes checkpoints utilisées par l'agent.
3. La taille maximale des ZIP CODE doit permettre le dataset/code demandé ; les datasets sont transmis séparément comme archives DATASET.
4. Les archives doivent contenir `requirements.txt` comme fichier ordinaire, pas un lien symbolique.
5. Garder le contrôle de taille/nombre de fichiers et l'inspection ZIP côté serveur ; ne pas faire confiance à un requirements provenant d'un utilisateur pour l'exécuter sur le serveur. L'installation a lieu uniquement sur le worker.

## Limite non corrigée dans ce patch

Le protocole Java possède `Finished.result_key/result_sha256/result_size_bytes` et `ResultVerifier`, mais le mapper Rust initial envoie toujours ces champs vides. L'agent actuel conserve un résultat local (`DONE result=...`) mais ne l'upload pas au stockage HTTP du serveur. Il faut ajouter un endpoint worker-authentifié d'upload de résultat (ou une route dédiée) et une méthode `StoragePort::upload_result`, puis remplir ces trois champs dans `Finished`. Ce flux est indépendant de l'installation/destruction du venv et n'est pas prétendu corrigé par cette livraison.
