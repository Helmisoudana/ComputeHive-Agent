

# ====================================================================import numpy as np
import matplotlib.pyplot as plt
import tensorflow as tf
from tensorflow.keras import Sequential
from tensorflow.keras.layers import Dense, Flatten, Dropout, BatchNormalization
from tensorflow.keras.callbacks import EarlyStopping

(X_train, y_train), (X_test, y_test) = tf.keras.datasets.mnist.load_data()

import matplotlib.pyplot as plt
plt.imshow(X_train[7])

X_train = X_train / 255.0
X_test = X_test / 255.0

model = Sequential()

model.add(Flatten(input_shape=(28,28)))

model.add(Dense(256,activation='relu'))
model.add(BatchNormalization())
model.add(Dropout(0.3))

model.add(Dense(128,activation='relu'))
model.add(BatchNormalization())
model.add(Dropout(0.3))

model.add(Dense(64,activation='relu'))

model.add(Dense(10,activation='softmax'))

model.summary()

print(X_train.shape)
print(y_train.shape)
print(X_test.shape)
print(y_test.shape)

model.compile(
    optimizer='adam',
    loss='sparse_categorical_crossentropy',
    metrics=['accuracy']
)

from tensorflow.keras.callbacks import EarlyStopping

early_stop = EarlyStopping(
    monitor='val_loss',
    patience=3,
    restore_best_weights=True
)

history=model.fit(
    X_train,
    y_train,
    epochs=30,
    validation_split=0.2,
    callbacks=[early_stop]
)

y_prob=model.predict(X_test)

y_prep=y_prob.argmax(axis=1)

from sklearn.metrics import accuracy_score
accuracy_score(y_test,y_prep)

model.save("mnist_modelle.keras")

plt.figure()
plt.plot(history.history['loss'])
plt.plot(history.history['val_loss'])
plt.title("Training vs Validation Loss")
plt.xlabel("Epoch")
plt.ylabel("Loss")
plt.legend(["Train", "Validation"])
plt.show()

plt.figure()
plt.plot(history.history['accuracy'])
plt.plot(history.history['val_accuracy'])
plt.title("Training vs Validation Accuracy")
plt.xlabel("Epoch")
plt.ylabel("Accuracy")
plt.legend(["Train", "Validation"])
plt.show()

plt.imshow(X_test[0])

from sklearn.metrics import confusion_matrix
import numpy as np

y_pred = model.predict(X_test)
y_pred_labels = np.argmax(y_pred, axis=1)

 
if len(y_test.shape) > 1:
    y_test = np.argmax(y_test, axis=1)

cm = confusion_matrix(y_test, y_pred_labels)

from sklearn.metrics import ConfusionMatrixDisplay
import matplotlib.pyplot as plt

disp = ConfusionMatrixDisplay(confusion_matrix=cm)
disp.plot(cmap=None)   

plt.title("Confusion Matrix (MNIST)")
plt.show()

import numpy as np
import matplotlib.pyplot as plt

from sklearn.metrics import (
    confusion_matrix,
    ConfusionMatrixDisplay,
    f1_score,
    accuracy_score,
    classification_report
)

# Chuyển xác suất dự đoán thành nhãn
y_pred_label = np.argmax(y_pred, axis=1)

# Tính Confusion Matrix
cm = confusion_matrix(y_test, y_pred_label, labels=range(10))

# Tính các chỉ số đánh giá
accuracy = accuracy_score(y_test, y_pred_label)

f1_macro = f1_score(y_test, y_pred_label, average='macro')
f1_micro = f1_score(y_test, y_pred_label, average='micro')
f1_weighted = f1_score(y_test, y_pred_label, average='weighted')

# In kết quả
print(f"Accuracy    : {accuracy:.4f}")
print(f"Macro F1    : {f1_macro:.4f}")
print(f"Micro F1    : {f1_micro:.4f}")
print(f"Weighted F1 : {f1_weighted:.4f}")

# Báo cáo chi tiết từng lớp
print(classification_report(
    y_test, y_pred_label,
    labels=range(10),
    digits=4,
    zero_division=0
))

# Vẽ Confusion Matrix
disp = ConfusionMatrixDisplay(confusion_matrix=cm)
disp.plot(cmap='Blues')

plt.title(f"MNIST - Macro F1 = {f1_macro:.4f}")
plt.show()

# ============================================================
# TRANSFER LEARNING - OPTION 1: FREEZE MOBILENETV2
# Dataset: MNIST
# ============================================================

import numpy as np
import tensorflow as tf
import matplotlib.pyplot as plt

from tensorflow.keras import layers, models
from tensorflow.keras.applications import MobileNetV2
from tensorflow.keras.callbacks import EarlyStopping

from sklearn.metrics import (
    confusion_matrix,
    ConfusionMatrixDisplay,
    accuracy_score,
    f1_score,
    classification_report
)

# ============================================================
# 1. PREPARE DATA
# ============================================================

# Không chuẩn hóa lại vì X_train, X_test đã chia cho 255

X_train_tl = X_train.reshape(-1, 28, 28, 1)
X_test_tl = X_test.reshape(-1, 28, 28, 1)

print("X_train shape:", X_train_tl.shape)
print("X_test shape :", X_test_tl.shape)

# ============================================================
# 2. LOAD PRETRAINED MODEL AND FREEZE
# ============================================================

base_model = MobileNetV2(
    input_shape=(96, 96, 3),
    include_top=False,
    weights='imagenet'
)

# Freeze toàn bộ pretrained model
base_model.trainable = False

# ============================================================
# 3. BUILD TRANSFER LEARNING MODEL
# ============================================================

inputs = layers.Input(shape=(28, 28, 1))

# Resize: 28x28 -> 96x96
x = layers.Resizing(96, 96)(inputs)

# Grayscale -> RGB
x = layers.Concatenate(axis=-1)([x, x, x])

# Normalize: [0, 1] -> [-1, 1]
x = layers.Rescaling(scale=2.0, offset=-1.0)(x)

# Frozen feature extractor
x = base_model(x, training=False)

# Feature map -> Feature vector
x = layers.GlobalAveragePooling2D()(x)

# New classifier
outputs = layers.Dense(10, activation='softmax')(x)

model_tl = models.Model(
    inputs=inputs,
    outputs=outputs,
    name="MobileNetV2_Frozen_MNIST"
)

# ============================================================
# 4. COMPILE MODEL
# ============================================================

model_tl.compile(
    optimizer=tf.keras.optimizers.Adam(
        learning_rate=0.001
    ),
    loss='sparse_categorical_crossentropy',
    metrics=['accuracy']
)

model_tl.summary()

# ============================================================
# 5. COUNT PARAMETERS
# ============================================================

trainable_params = sum(
    np.prod(w.shape) for w in model_tl.trainable_weights
)

non_trainable_params = sum(
    np.prod(w.shape) for w in model_tl.non_trainable_weights
)

total_params = trainable_params + non_trainable_params

print("\n========== MODEL PARAMETERS ==========")
print(f"Total parameters         : {total_params:,}")
print(f"Trainable parameters     : {trainable_params:,}")
print(f"Non-trainable parameters : {non_trainable_params:,}")
print(f"Trainable ratio          : "
      f"{100 * trainable_params / total_params:.4f}%")

# ============================================================
# 6. TRAIN MODEL
# ============================================================

early_stop_tl = EarlyStopping(
    monitor='val_loss',
    patience=5,
    restore_best_weights=True
)

history_tl = model_tl.fit(
    X_train_tl,
    y_train,
    epochs=30,
    batch_size=64,
    validation_split=0.2,
    callbacks=[early_stop_tl],
    verbose=1
)

# ============================================================
# 7. PLOT TRAINING HISTORY
# ============================================================

plt.figure(figsize=(12, 4))

# Accuracy
plt.subplot(1, 2, 1)

plt.plot(
    history_tl.history['accuracy'],
    label='Training Accuracy'
)

plt.plot(
    history_tl.history['val_accuracy'],
    label='Validation Accuracy'
)

plt.xlabel('Epoch')
plt.ylabel('Accuracy')
plt.title('MobileNetV2 Frozen - Accuracy')
plt.legend()
plt.grid(alpha=0.3)

# Loss
plt.subplot(1, 2, 2)

plt.plot(
    history_tl.history['loss'],
    label='Training Loss'
)

plt.plot(
    history_tl.history['val_loss'],
    label='Validation Loss'
)

plt.xlabel('Epoch')
plt.ylabel('Loss')
plt.title('MobileNetV2 Frozen - Loss')
plt.legend()
plt.grid(alpha=0.3)

plt.tight_layout()
plt.show()

# ============================================================
# 8. EVALUATE MODEL
# ============================================================

test_loss_tl, test_acc_tl = model_tl.evaluate(
    X_test_tl,
    y_test,
    verbose=0
)

# Predict probabilities
y_pred_tl = model_tl.predict(
    X_test_tl,
    batch_size=64
)

# Convert probabilities to class labels
y_pred_tl_label = np.argmax(y_pred_tl, axis=1)

# Calculate metrics
acc_tl = accuracy_score(y_test, y_pred_tl_label)

f1_macro_tl = f1_score(
    y_test, y_pred_tl_label,
    average='macro'
)

f1_micro_tl = f1_score(
    y_test, y_pred_tl_label,
    average='micro'
)

f1_weighted_tl = f1_score(
    y_test, y_pred_tl_label,
    average='weighted'
)

print("\n========== TEST RESULTS ==========")
print(f"Test Loss   : {test_loss_tl:.4f}")
print(f"Accuracy    : {acc_tl:.4f}")
print(f"Macro F1    : {f1_macro_tl:.4f}")
print(f"Micro F1    : {f1_micro_tl:.4f}")
print(f"Weighted F1 : {f1_weighted_tl:.4f}")

print("\n========== CLASSIFICATION REPORT ==========")

print(classification_report(
    y_test,
    y_pred_tl_label,
    labels=range(10),
    digits=4,
    zero_division=0
))

# ============================================================
# 9. CONFUSION MATRIX
# ============================================================

cm_tl = confusion_matrix(
    y_test,
    y_pred_tl_label,
    labels=range(10)
)

fig, ax = plt.subplots(figsize=(8, 8))

disp = ConfusionMatrixDisplay(
    confusion_matrix=cm_tl,
    display_labels=range(10)
)

disp.plot(cmap='Blues', ax=ax)

plt.title(
    f"MobileNetV2 Frozen - MNIST\n"
    f"Accuracy = {acc_tl:.4f} | "
    f"Macro F1 = {f1_macro_tl:.4f}"
)

plt.show()

# ============================================================
# 10. F1-SCORE PER CLASS
# ============================================================

f1_per_class_tl = f1_score(
    y_test,
    y_pred_tl_label,
    labels=range(10),
    average=None,
    zero_division=0
)

plt.figure(figsize=(10, 4))

plt.bar(range(10), f1_per_class_tl)

plt.axhline(
    f1_macro_tl,
    color='red',
    linestyle='--',
    label=f'Macro F1 = {f1_macro_tl:.4f}'
)

plt.xticks(range(10))
plt.xlabel('Digit')
plt.ylabel('F1-score')
plt.title('MobileNetV2 Frozen - F1-score per class')
plt.ylim(0, 1.1)
plt.legend()
plt.grid(axis='y', alpha=0.3)

for i, score in enumerate(f1_per_class_tl):
    plt.text(i, score + 0.01, f'{score:.3f}', ha='center')

plt.show()

# ============================================================
# TRANSFER LEARNING - OPTION 2: FULL FINE-TUNING MOBILENETV2
# Dataset: MNIST
# ============================================================

import numpy as np
import tensorflow as tf
import matplotlib.pyplot as plt

from tensorflow.keras import layers, models
from tensorflow.keras.callbacks import EarlyStopping

from sklearn.metrics import (
    confusion_matrix,
    ConfusionMatrixDisplay,
    accuracy_score,
    f1_score,
    classification_report
)

# ============================================================
# 1. PREPARE DATA
# ============================================================

# Dữ liệu đã được chuẩn hóa về [0, 1]
X_train_ft = X_train.reshape(-1, 28, 28, 1)
X_test_ft = X_test.reshape(-1, 28, 28, 1)

print("X_train shape:", X_train_ft.shape)
print("X_test shape :", X_test_ft.shape)

# ============================================================
# 2. CLONE MODEL FROM OPTION 1
# ============================================================

# Sao chép kiến trúc mô hình Option 1
model_ft = models.clone_model(model_tl)

# Sao chép toàn bộ trọng số đã huấn luyện
model_ft.set_weights(model_tl.get_weights())

# ============================================================
# 3. UNFREEZE ALL LAYERS
# ============================================================

# Cho phép huấn luyện toàn bộ mô hình
model_ft.trainable = True

for layer in model_ft.layers:
    layer.trainable = True

# Tìm MobileNetV2 backbone
base_model_ft = next(
    layer for layer in model_ft.layers
    if isinstance(layer, tf.keras.Model)
)

base_model_ft.trainable = True

# Unfreeze tất cả các lớp trong MobileNetV2
for layer in base_model_ft.layers:
    layer.trainable = True

# ============================================================
# 4. COMPILE MODEL
# ============================================================

# Learning rate nhỏ để bảo toàn pretrained weights
model_ft.compile(
    optimizer=tf.keras.optimizers.Adam(
        learning_rate=1e-5
    ),
    loss='sparse_categorical_crossentropy',
    metrics=['accuracy']
)

model_ft.summary()

# ============================================================
# 5. COUNT PARAMETERS
# ============================================================

trainable_params_ft = sum(
    np.prod(w.shape) for w in model_ft.trainable_weights
)

non_trainable_params_ft = sum(
    np.prod(w.shape) for w in model_ft.non_trainable_weights
)

total_params_ft = (
    trainable_params_ft + non_trainable_params_ft
)

print("\n========== MODEL PARAMETERS ==========")

print(f"Total parameters         : {total_params_ft:,}")
print(f"Trainable parameters     : {trainable_params_ft:,}")
print(f"Non-trainable parameters : {non_trainable_params_ft:,}")

print(f"Trainable ratio          : "
      f"{100 * trainable_params_ft / total_params_ft:.4f}%")

# ============================================================
# 6. TRAIN MODEL
# ============================================================

early_stop_ft = EarlyStopping(
    monitor='val_loss',
    patience=5,
    restore_best_weights=True
)

history_ft = model_ft.fit(
    X_train_ft,
    y_train,
    epochs=30,
    batch_size=64,
    validation_split=0.2,
    callbacks=[early_stop_ft],
    verbose=1
)

# ============================================================
# 7. PLOT TRAINING HISTORY
# ============================================================

plt.figure(figsize=(12, 4))

# Accuracy
plt.subplot(1, 2, 1)

plt.plot(
    history_ft.history['accuracy'],
    label='Training Accuracy'
)

plt.plot(
    history_ft.history['val_accuracy'],
    label='Validation Accuracy'
)

plt.xlabel('Epoch')
plt.ylabel('Accuracy')
plt.title('MobileNetV2 Full Fine-tuning - Accuracy')
plt.legend()
plt.grid(alpha=0.3)

# Loss
plt.subplot(1, 2, 2)

plt.plot(
    history_ft.history['loss'],
    label='Training Loss'
)

plt.plot(
    history_ft.history['val_loss'],
    label='Validation Loss'
)

plt.xlabel('Epoch')
plt.ylabel('Loss')
plt.title('MobileNetV2 Full Fine-tuning - Loss')
plt.legend()
plt.grid(alpha=0.3)

plt.tight_layout()
plt.show()

# ============================================================
# 8. EVALUATE MODEL
# ============================================================

test_loss_ft, test_acc_ft = model_ft.evaluate(
    X_test_ft,
    y_test,
    verbose=0
)

# Predict probabilities
y_pred_ft = model_ft.predict(
    X_test_ft,
    batch_size=64
)

# Convert probabilities to class labels
y_pred_ft_label = np.argmax(y_pred_ft, axis=1)

# Calculate metrics
acc_ft = accuracy_score(y_test, y_pred_ft_label)

f1_macro_ft = f1_score(
    y_test, y_pred_ft_label,
    average='macro'
)

f1_micro_ft = f1_score(
    y_test, y_pred_ft_label,
    average='micro'
)

f1_weighted_ft = f1_score(
    y_test, y_pred_ft_label,
    average='weighted'
)

print("\n========== TEST RESULTS ==========")

print(f"Test Loss   : {test_loss_ft:.4f}")
print(f"Accuracy    : {acc_ft:.4f}")
print(f"Macro F1    : {f1_macro_ft:.4f}")
print(f"Micro F1    : {f1_micro_ft:.4f}")
print(f"Weighted F1 : {f1_weighted_ft:.4f}")

print("\n========== CLASSIFICATION REPORT ==========")

print(classification_report(
    y_test,
    y_pred_ft_label,
    labels=range(10),
    digits=4,
    zero_division=0
))

# ============================================================
# 9. CONFUSION MATRIX
# ============================================================

cm_ft = confusion_matrix(
    y_test,
    y_pred_ft_label,
    labels=range(10)
)

fig, ax = plt.subplots(figsize=(8, 8))

disp = ConfusionMatrixDisplay(
    confusion_matrix=cm_ft,
    display_labels=range(10)
)

disp.plot(cmap='Blues', ax=ax)

plt.title(
    f"MobileNetV2 Full Fine-tuning - MNIST\n"
    f"Accuracy = {acc_ft:.4f} | "
    f"Macro F1 = {f1_macro_ft:.4f}"
)

plt.show()

# ============================================================
# 10. F1-SCORE PER CLASS
# ============================================================

f1_per_class_ft = f1_score(
    y_test,
    y_pred_ft_label,
    labels=range(10),
    average=None,
    zero_division=0
)

plt.figure(figsize=(10, 4))

plt.bar(range(10), f1_per_class_ft)

plt.axhline(
    f1_macro_ft,
    color='red',
    linestyle='--',
    label=f'Macro F1 = {f1_macro_ft:.4f}'
)

plt.xticks(range(10))
plt.xlabel('Digit')
plt.ylabel('F1-score')
plt.title('MobileNetV2 Full Fine-tuning - F1 per class')
plt.ylim(0, 1.1)
plt.legend()
plt.grid(axis='y', alpha=0.3)

for i, score in enumerate(f1_per_class_ft):
    plt.text(i, score + 0.01, f'{score:.3f}', ha='center')

plt.show()

# ============================================================
# 11. COMPARE OPTION 1 AND OPTION 2
# ============================================================

import pandas as pd

results = pd.DataFrame({
    'Model': [
        'Option 1 - Frozen',
        'Option 2 - Full Fine-tuning'
    ],
    'Accuracy': [
        acc_tl,
        acc_ft
    ],
    'Macro F1': [
        f1_macro_tl,
        f1_macro_ft
    ],
    'Micro F1': [
        f1_micro_tl,
        f1_micro_ft
    ],
    'Weighted F1': [
        f1_weighted_tl,
        f1_weighted_ft
    ],
    'Trainable Params': [
        trainable_params,
        trainable_params_ft
    ],
    'Total Params': [
        total_params,
        total_params_ft
    ]
})

print("\n========== MODEL COMPARISON ==========")
print(results.to_string(index=False))

# Compare performance
results.set_index('Model')[
    ['Accuracy', 'Macro F1', 'Weighted F1']
].plot(
    kind='bar',
    figsize=(10, 5),
    rot=0
)

plt.ylabel('Score')
plt.title('Frozen vs Full Fine-tuning')
plt.ylim(0, 1.05)
plt.grid(axis='y', alpha=0.3)
plt.tight_layout()
plt.show()

# ============================================================
# 12. COMPARE F1-SCORE PER CLASS
# ============================================================

digits = np.arange(10)
width = 0.35

plt.figure(figsize=(12, 5))

plt.bar(
    digits - width/2,
    f1_per_class_tl,
    width,
    label='Option 1 - Frozen'
)

plt.bar(
    digits + width/2,
    f1_per_class_ft,
    width,
    label='Option 2 - Full Fine-tuning'
)

plt.xticks(digits)
plt.xlabel('Digit')
plt.ylabel('F1-score')
plt.title('F1-score per class comparison')
plt.ylim(0, 1.05)
plt.legend()
plt.grid(axis='y', alpha=0.3)
plt.tight_layout()
plt.show()
