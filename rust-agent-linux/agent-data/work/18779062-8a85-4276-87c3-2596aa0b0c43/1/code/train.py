#!/usr/bin/env python3
import argparse
import csv
import json
import os
from pathlib import Path

import joblib
import numpy as np
from sklearn.linear_model import LogisticRegression
from sklearn.metrics import accuracy_score
from sklearn.model_selection import train_test_split
from sklearn.preprocessing import StandardScaler
from sklearn.pipeline import make_pipeline

def find_csv():
    candidates = [
        Path("data/train.csv"),
        Path("dataset/train.csv"),
        Path("train.csv"),
    ]
    candidates += list(Path(".").glob("**/train.csv"))
    for path in candidates:
        if path.is_file():
            return path
    raise FileNotFoundError(
        "train.csv introuvable. Le dataset doit être extrait dans le workspace du job."
    )

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--config", default="job.json")
    parser.add_argument("--resume", action="store_true")
    args = parser.parse_args()

    config_path = Path(args.config)
    config = json.loads(config_path.read_text()) if config_path.exists() else {}
    epochs = int(config.get("epochs", 1))
    random_state = int(config.get("random_state", 42))
    output_dir = Path(config.get("output_dir", "checkpoints"))
    output_dir.mkdir(parents=True, exist_ok=True)

    csv_path = find_csv()
    with csv_path.open(newline="", encoding="utf-8") as f:
        rows = list(csv.DictReader(f))

    if not rows:
        raise RuntimeError("Le CSV ne contient aucune ligne.")

    target = config.get("target", "species")
    if target not in rows[0]:
        raise ValueError(f"Colonne cible '{target}' absente. Colonnes: {list(rows[0])}")

    feature_names = [k for k in rows[0].keys() if k != target]
    X = np.asarray([[float(row[k]) for k in feature_names] for row in rows], dtype=float)
    y = np.asarray([row[target] for row in rows])

    X_train, X_test, y_train, y_test = train_test_split(
        X, y, test_size=0.25, random_state=random_state, stratify=y
    )

    model = make_pipeline(
        StandardScaler(),
        LogisticRegression(max_iter=500, random_state=random_state)
    )

    # Le job de démonstration effectue un entraînement réel, puis sauvegarde
    # le modèle à chaque étape afin de tester le mécanisme de checkpoint.
    for epoch in range(1, epochs + 1):
        model.fit(X_train, y_train)
        predictions = model.predict(X_test)
        accuracy = float(accuracy_score(y_test, predictions))
        checkpoint = output_dir / f"epoch_{epoch}.joblib"
        joblib.dump(
            {"model": model, "feature_names": feature_names, "target": target},
            checkpoint
        )
        print(f"PROGRESS epoch={epoch} total={epochs} loss={1.0-accuracy:.6f}", flush=True)
        print(f"CHECKPOINT epoch={epoch} path={checkpoint.as_posix()}", flush=True)

    print(f"DONE accuracy={accuracy:.6f}", flush=True)
    print(f"RESULT path={(output_dir / f'epoch_{epochs}.joblib').as_posix()}", flush=True)

if __name__ == "__main__":
    main()
