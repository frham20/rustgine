# Rustgine — Terrain editor

Lire le bloc JSON ci-dessous. Chaque clé de icons est un identifiant stable. rect_px = [x, y, largeur, hauteur]. Origine en haut à gauche, x vers la droite, y vers le bas. Les bornes finales sont exclusives. La taille affichée peut varier indépendamment du rectangle source.

```json
{
  "texture": "Rustgine.png",
  "format": "RGBA8",
  "size_px": [640,384],
  "origin": "top_left",
  "icons": {
    "raise": {
      "label": "Raise",
      "rect_px": [0,0,128,128],
      "uv0": [0,0],
      "uv1": [0.2,0.333333]
    },
    "lower": {
      "label": "Lower",
      "rect_px": [128,0,128,128],
      "uv0": [0.2,0],
      "uv1": [0.4,0.333333]
    },
    "smooth": {
      "label": "Smooth",
      "rect_px": [256,0,128,128],
      "uv0": [0.4,0],
      "uv1": [0.6,0.333333]
    },
    "flatten": {
      "label": "Flatten",
      "rect_px": [384,0,128,128],
      "uv0": [0.6,0],
      "uv1": [0.8,0.333333]
    },
    "noise": {
      "label": "Noise",
      "rect_px": [512,0,128,128],
      "uv0": [0.8,0],
      "uv1": [1,0.333333]
    },
    "plant": {
      "label": "Plant",
      "rect_px": [0,128,128,128],
      "uv0": [0,0.333333],
      "uv1": [0.2,0.666667]
    },
    "erase": {
      "label": "Erase",
      "rect_px": [128,128,128,128],
      "uv0": [0.2,0.333333],
      "uv1": [0.4,0.666667]
    },
    "standard": {
      "label": "Standard",
      "rect_px": [256,128,128,128],
      "uv0": [0.4,0.333333],
      "uv1": [0.6,0.666667]
    },
    "wireframe": {
      "label": "Wireframe",
      "rect_px": [384,128,128,128],
      "uv0": [0.6,0.333333],
      "uv1": [0.8,0.666667]
    },
    "wireframe_only": {
      "label": "Wireframe only",
      "rect_px": [512,128,128,128],
      "uv0": [0.8,0.333333],
      "uv1": [1,0.666667]
    },
    "frame_selection": {
      "label": "Frame the selection",
      "rect_px": [0,256,128,128],
      "uv0": [0,0.666667],
      "uv1": [0.2,1]
    },
    "fly_camera": {
      "label": "Fly camera",
      "rect_px": [128,256,128,128],
      "uv0": [0.2,0.666667],
      "uv1": [0.4,1]
    },
    "orbit_camera": {
      "label": "Orbit camera",
      "rect_px": [256,256,128,128],
      "uv0": [0.4,0.666667],
      "uv1": [0.6,1]
    },
    "paint_ground": {
      "label": "Paint",
      "rect_px": [384,256,128,128],
      "uv0": [0.6,0.666667],
      "uv1": [0.8,1]
    },
    "erase_paint": {
      "label": "Erase paint",
      "rect_px": [512,256,128,128],
      "uv0": [0.8,0.666667],
      "uv1": [1,1]
    }
  }
}
```
