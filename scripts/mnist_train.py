"""Job prédéfini MNIST_TRAIN.

python mnist_train.py --config job.json [--resume checkpoints/latest.pth]
Sortie : PROGRESS epoch= total= loss= / CHECKPOINT epoch= path= / DONE accuracy=
AGENT_SIMULATE=1 : entraînement factice sans PyTorch (tests uniquement).
"""
import argparse
import json
import math
import os
import time

ap = argparse.ArgumentParser()
ap.add_argument("--config", required=True)
ap.add_argument("--resume")
args = ap.parse_args()
with open(args.config) as f:
    cfg = json.load(f)
total = int(cfg["total_epochs"])
os.makedirs("checkpoints", exist_ok=True)


def announce(epoch, write):
    path = f"checkpoints/epoch_{epoch}.pth"
    write(path + ".tmp")
    os.replace(path + ".tmp", path)  # l'agent ne voit que des fichiers finalisés
    print(f"CHECKPOINT epoch={epoch} path={path}", flush=True)


def simulate():
    start = 0
    if args.resume:
        with open(args.resume) as f:
            start = json.load(f)["epoch"]
    print(f"RESUMED_FROM {start}", flush=True)
    for epoch in range(start + 1, total + 1):
        time.sleep(float(os.environ.get("AGENT_SIMULATE_EPOCH_S", "0.5")))
        print(f"PROGRESS epoch={epoch} total={total} loss={math.exp(-epoch):.4f}", flush=True)

        def write(p, e=epoch):
            with open(p, "w") as f:
                json.dump({"epoch": e}, f)

        announce(epoch, write)
    print("DONE accuracy=0.95", flush=True)


def train():
    import torch
    from torch import nn
    from torch.utils.data import DataLoader
    from torchvision import datasets, transforms

    device = "cuda" if torch.cuda.is_available() else "cpu"
    root = os.environ.get("MNIST_DIR", os.path.expanduser("~/.cache/computehive/mnist"))
    tf = transforms.ToTensor()
    batch = int(cfg["batch_size"])
    train_data = DataLoader(datasets.MNIST(root, train=True, download=True, transform=tf), batch, shuffle=True)
    test_data = DataLoader(datasets.MNIST(root, train=False, download=True, transform=tf), 1000)

    model = nn.Sequential(nn.Flatten(), nn.Linear(784, 128), nn.ReLU(), nn.Linear(128, 10)).to(device)
    opt = torch.optim.Adam(model.parameters(), lr=float(cfg["learning_rate"]))
    loss_fn = nn.CrossEntropyLoss()
    start = 0
    if args.resume:
        state = torch.load(args.resume, map_location=device, weights_only=True)
        model.load_state_dict(state["model"])
        opt.load_state_dict(state["opt"])
        start = state["epoch"]

    for epoch in range(start + 1, total + 1):
        model.train()
        acc_loss = 0.0
        for x, y in train_data:
            opt.zero_grad()
            loss = loss_fn(model(x.to(device)), y.to(device))
            loss.backward()
            opt.step()
            acc_loss += loss.item()
        print(f"PROGRESS epoch={epoch} total={total} loss={acc_loss / len(train_data):.4f}", flush=True)
        state = {"epoch": epoch, "model": model.state_dict(), "opt": opt.state_dict()}
        announce(epoch, lambda p: torch.save(state, p))

    model.eval()
    good = 0
    with torch.no_grad():
        for x, y in test_data:
            good += (model(x.to(device)).argmax(1).cpu() == y).sum().item()
    print(f"DONE accuracy={good / len(test_data.dataset):.4f}", flush=True)


if os.environ.get("AGENT_SIMULATE") == "1":
    simulate()
else:
    train()
    # Sous Windows, PyTorch CUDA peut planter (0xC0000005) pendant la fermeture de Python, alors que tout est
    # terminé : on sort sans cette étape. Une erreur dans train() garde, elle, son code d'échec.
    os._exit(0)
