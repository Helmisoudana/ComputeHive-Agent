# Correctifs apportés

## Bloquants (le projet ne compilait pas / l'agent ne pouvait pas fonctionner)
1. **Compilation** : `grpc::connect` et `artifacts::publish` n'existaient plus après la réorganisation → adaptateurs `GrpcServer` / `FsArtifacts` branchés via les ports.
2. **`application/use_cases/*` étaient des stubs vides** (144 octets, 1 commentaire) : toute la logique restait dans `agent_runtime.rs`/`python_runner.rs`, qui dépendait de `Ctx`. Les 10 use cases sont implémentés, plus `run_job` (superviseur) et `session`. Les adaptateurs ne contiennent plus de logique métier.
3. Ports déclarés mais jamais implémentés ni utilisés (`ProcessRunnerPort`, `CheckpointPort`, `ArtifactPort`, `ServerPort`) → redéfinis si besoin, implémentés par des adaptateurs et injectés via `Ports`. Nouveau `WorkspacePort` pour le système de fichiers.

## Bugs critiques de logique
4. **Relance immédiate rejetée** : `Finished` était envoyé *avant* la libération du slot → la tentative suivante recevait `other_attempt_running`/`busy`. Slot libéré avant l'annonce (test de non-régression par mutation).
5. **Quota du cache jamais appliqué aux téléchargements** (seul le PUT évinçait) → le disque se remplissait sans limite. `fetch` évince puis refuse si le quota reste dépassé.
6. **Corruption du cache par hard link** : un job modifiant un fichier lié au cache corrompait l'artefact partagé (et un cache hit n'est jamais re-haché). Cache en lecture seule, scripts copiés (modifiables), datasets liés en lecture seule.
7. **Checkpoint de reprise non revérifié** lors d'un cache hit → `resume_job` revérifie le sha256 (`CheckpointPort::verify`) avant de reprendre.
8. **Superviseur qui panique** : le slot restait occupé à vie et `Finished` n'était jamais envoyé → supervision dans une tâche surveillée.
9. **Processus orphelin** si le superviseur disparaît : `PythonRunner` tue l'arbre quand le canal d'événements est fermé.
10. **Heartbeat** : la boucle finissait de dormir l'ancien intervalle (5 s) après `Registered` ; intervalle relu à chaque tick.
11. **P2P** : l'échec du `bind` était seulement journalisé (agent « vivant » mais injoignable) → désormais fatal. `AGENT_TICKET_SECRET` vide refusé, valeur par défaut signalée.
12. **Arrêt** : SIGTERM (systemd/docker) non géré ; attente fixe de 3 s → attente que les jobs aient annoncé leur fin (10 s max).
13. `job_id` invalide détecté trop tard (après admission) → rejet immédiat `bad_job_id`.
14. Répertoires de travail jamais nettoyés → supprimés (sauf jobs `failed`, gardés pour diagnostic ; interrompus nettoyés au redémarrage).
15. CLI `jobs`/`artifacts`/`publish` plantaient si `data_dir` n'existait pas encore.

## Limites connues (non modifiées)
- gRPC en clair (`http://`) : pas de TLS sur la session serveur (à ajouter si le serveur n'est pas en réseau privé).
- Le lease suppose que le serveur répond (`Ack`) régulièrement ; sinon l'agent se fence lui-même.
- Extraction `tar` des datasets : un archive hostile avec liens symboliques n'est pas filtrée (sources supposées de confiance, tickets signés).
- Pas de GPU testé ici (pas de `nvidia-smi` dans l'environnement de test).
