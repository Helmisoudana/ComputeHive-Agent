"""Exemple minimal du contrat Python <-> agent (sans PyTorch).

python train.py --config job.json [--resume checkpoints/latest.pth]
Signaux stdout lus par l'agent : PROGRESS / CHECKPOINT / DONE
Checkpoint à la demande : l'agent crée le fichier TRIGGER_CHECKPOINT.
"""
import argparse, json, os, time

ap = argparse.ArgumentParser()
ap.add_argument("--config", required=True)
ap.add_argument("--resume")
args = ap.parse_args()
cfg = json.load(open(args.config))

epoch, step = 0, 0
if args.resume and os.path.exists(args.resume):
    st = json.load(open(args.resume))
    epoch, step = st["epoch"], st["step"]

print("TRAINING_STARTED", flush=True)


def save_checkpoint():
    os.makedirs("checkpoints", exist_ok=True)
    path = f"checkpoints/ckpt_{step}.json"
    tmp = path + ".tmp"
    json.dump({"epoch": epoch, "step": step}, open(tmp, "w"))
    os.replace(tmp, path)  # écriture atomique : l'agent ne voit que des fichiers finalisés
    json.dump({"epoch": epoch, "step": step}, open("checkpoints/latest.pth.tmp", "w"))
    os.replace("checkpoints/latest.pth.tmp", "checkpoints/latest.pth")
    print(f"CHECKPOINT epoch={epoch} step={step} path={path}", flush=True)


total = cfg["total_epochs"]
while epoch < total:
    for _ in range(100):
        step += 1
        time.sleep(0.05)
        if step % 50 == 0:
            print(f"PROGRESS epoch={epoch} step={step} loss={1.0/(1+step):.4f}", flush=True)
        if step % 500 == 0 or os.path.exists("TRIGGER_CHECKPOINT"):
            if os.path.exists("TRIGGER_CHECKPOINT"):
                os.remove("TRIGGER_CHECKPOINT")
            save_checkpoint()
    epoch += 1

os.makedirs("results", exist_ok=True)
json.dump({"epoch": epoch, "step": step}, open("results/result.json", "w"))
print("DONE accuracy=0.95 result=results/result.json", flush=True)
