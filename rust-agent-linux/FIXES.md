# Correctifs appliqués à l'agent ComputeHive

## 1. Réplication des checkpoints strictement ordonnée

`run_job.rs` utilisait une tâche Tokio par checkpoint et un `Semaphore(1)`. Un sémaphore limite
la concurrence, mais ne garantit pas que les tâches acquièrent le permis dans l'ordre des epochs.
Un checkpoint récent pouvait donc être traité avant un checkpoint plus ancien, puis rendre
celui-ci obsolète au regard de `last_epoch`.

La réplication passe maintenant par un worker unique alimenté par une file `mpsc` FIFO. Les
événements stdout sont ainsi déposés dans leur ordre d'arrivée et le worker les traite un par un.
Le mécanisme de retry final des checkpoints échoués est conservé.

## 2. Mock HTTP d'intégration

`tests/integration/flow.rs` ne recherche plus `content-length: ` avec un espacement strict.
Il analyse les champs HTTP en séparant le nom et la valeur à `:`, puis compare la longueur
réellement reçue avec la longueur annoncée.

La vérification `X-Checkpoint-Sha256` est limitée aux PUT de `/api/checkpoints/`. Les PUT
vers `/api/files/` conservent leur propre vérification du hash dans le chemin. Les erreurs du
mock affichent maintenant une assertion plus explicite.

## 3. Validation requise sur la machine de développement

L'environnement de génération de cette archive ne contient pas Cargo/Rust ; la compilation et
les tests Rust n'ont donc pas pu être exécutés ici. Après extraction, lancer :

```bash
cargo fmt --check
cargo check
cargo test --test flow -- --nocapture
cargo test
```

Si un test échoue encore, conserver la sortie complète : ne pas désactiver les assertions de hash.

## 4. Sécurité et données locales

Cette archive source ne contient volontairement ni `.env`, ni `agent-data/`, ni `target/`.
Recréer la configuration locale avec :

```bash
cp .env.example .env
```

Renseigner les secrets localement. Si le `.env` de l'archive initiale contenait de vrais secrets,
les renouveler côté serveur et agent.
