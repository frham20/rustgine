# Rustgine — Terrain editor

Lire le bloc JSON ci-dessous. Chaque clé de icons est un identifiant stable. rect_px = [x, y, largeur, hauteur]. Origine en haut à gauche, x vers la droite, y vers le bas. Les bornes finales sont exclusives. Pour Dear ImGui, passer uv0 et uv1 tels quels à ImageButton pour une texture chargée sans inversion verticale. La taille affichée peut varier indépendamment du rectangle source.

```json
{
  "texture": "Rustgine.png",
  "format": "RGBA8",
  "size_px": [640,256],
  "origin": "top_left",
  "icons": {
    "raise": {
      "label": "Raise",
      "rect_px": [0,0,128,128],
      "uv0": [0,0],
      "uv1": [0.2,0.5]
    },
    "lower": {
      "label": "Lower",
      "rect_px": [128,0,128,128],
      "uv0": [0.2,0],
      "uv1": [0.4,0.5]
    },
    "smooth": {
      "label": "Smooth",
      "rect_px": [256,0,128,128],
      "uv0": [0.4,0],
      "uv1": [0.6,0.5]
    },
    "flatten": {
      "label": "Flatten",
      "rect_px": [384,0,128,128],
      "uv0": [0.6,0],
      "uv1": [0.8,0.5]
    },
    "noise": {
      "label": "Noise",
      "rect_px": [512,0,128,128],
      "uv0": [0.8,0],
      "uv1": [1,0.5]
    },
    "plant": {
      "label": "Plant",
      "rect_px": [0,128,128,128],
      "uv0": [0,0.5],
      "uv1": [0.2,1]
    },
    "erase": {
      "label": "Erase",
      "rect_px": [128,128,128,128],
      "uv0": [0.2,0.5],
      "uv1": [0.4,1]
    },
    "standard": {
      "label": "Standard",
      "rect_px": [256,128,128,128],
      "uv0": [0.4,0.5],
      "uv1": [0.6,1]
    },
    "wireframe": {
      "label": "Wireframe",
      "rect_px": [384,128,128,128],
      "uv0": [0.6,0.5],
      "uv1": [0.8,1]
    },
    "wireframe_only": {
      "label": "Wireframe only",
      "rect_px": [512,128,128,128],
      "uv0": [0.8,0.5],
      "uv1": [1,1]
    }
  }
}
```
