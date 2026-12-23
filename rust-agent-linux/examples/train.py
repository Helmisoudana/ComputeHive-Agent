"""Exemple minimal du contrat Python <-> agent (sans PyTorch).

python train.py --config job.json [--resume checkpoints/latest.pth]
stdout lu par l'agent : PROGRESS / CHECKPOINT / DONE. Les epochs commencent à 1 ;
un seul checkpoint par epoch.
"""
import argparse, json, os, time

ap = argparse.ArgumentParser()
ap.add_argument("--config", required=True)
ap.add_argument("--resume")
args = ap.parse_args()
cfg = json.load(open(args.config))

start = json.load(open(args.resume))["epoch"] if args.resume else 0
total = cfg.get("total_epochs") or cfg.get("epochs", 10)
os.makedirs("checkpoints", exist_ok=True)

for epoch in range(start + 1, total + 1):
    time.sleep(0.5)
    print(f"PROGRESS epoch={epoch} total={total} loss={1.0 / (1 + epoch):.4f}", flush=True)
    path = f"checkpoints/epoch_{epoch}.pth"
    json.dump({"epoch": epoch}, open(path + ".tmp", "w"))
    os.replace(path + ".tmp", path)
    print(f"CHECKPOINT epoch={epoch} path={path}", flush=True)

print("DONE accuracy=0.95", flush=True)
