"""Dessine les logos du paquet MSIX (Microsoft Store) à partir du motif de
l'icône : carré rouge arrondi, page blanche au coin plié, lignes de texte et
paraphe bleu. Dessin vectoriel suréchantillonné, donc net à toutes les tailles.

    python packaging/logos.py

Nécessite Pillow. Écrit les PNG dans packaging/Assets.
"""

import math
from pathlib import Path

from PIL import Image, ImageDraw

ROUGE = (200, 45, 45, 255)
PLI = (236, 172, 176, 255)
BLANC = (255, 255, 255, 255)
GRIS = (187, 191, 200, 255)
ENCRE = (20, 50, 150, 255)
SUR = 8  # suréchantillonnage


def icone(taille: int) -> Image.Image:
    """Icône carrée de `taille` pixels."""
    n = taille * SUR
    k = n / 256  # le motif est mesuré sur une grille de 256
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((3 * k, 3 * k, 253 * k, 253 * k), radius=40 * k, fill=ROUGE)
    x0, y0, x1, y1, pli = 58, 33, 197, 222, 47
    s = (x1 - x0) / 139  # échelle de la page par rapport à l'icône
    # Page dont le coin haut droit est plié.
    d.polygon([(x0 * k, y0 * k), ((x1 - pli) * k, y0 * k), (x1 * k, (y0 + pli) * k),
               (x1 * k, y1 * k), (x0 * k, y1 * k)], fill=BLANC)
    d.polygon([((x1 - pli) * k, y0 * k), (x1 * k, (y0 + pli) * k),
               ((x1 - pli) * k, (y0 + pli) * k)], fill=PLI)
    # Lignes de texte.
    epais = 8 * k * s

    def ligne(ya: float, xa: float, xb: float) -> None:
        y = (y0 + ya * s) * k
        d.line(((x0 + xa * s) * k, y, (x0 + xb * s) * k, y), fill=GRIS, width=round(epais))
        for x in (xa, xb):
            cx = (x0 + x * s) * k
            d.ellipse((cx - epais / 2, y - epais / 2, cx + epais / 2, y + epais / 2), fill=GRIS)

    ligne(59, 23, 81)
    ligne(81, 23, 116)
    ligne(103, 23, 116)
    # Paraphe : sinusoïde tracée en disques successifs (bouts arrondis).
    rayon = 5.5 * k * s
    pas = 0.25
    x = 18.0
    while x <= 124:
        y = 141 - 12 * math.sin(2 * math.pi * (x - 18) / 40)
        cx, cy = (x0 + x * s) * k, (y0 + y * s) * k
        d.ellipse((cx - rayon, cy - rayon, cx + rayon, cy + rayon), fill=ENCRE)
        x += pas
    return im.resize((taille, taille), Image.LANCZOS)


def tuile(largeur: int, hauteur: int, part: float) -> Image.Image:
    """Icône centrée sur fond transparent, occupant `part` de la hauteur."""
    im = Image.new("RGBA", (largeur, hauteur), (0, 0, 0, 0))
    c = round(hauteur * part)
    im.alpha_composite(icone(c), ((largeur - c) // 2, (hauteur - c) // 2))
    return im


def main() -> None:
    dossier = Path(__file__).resolve().parent / "Assets"
    dossier.mkdir(exist_ok=True)
    fichiers = {}
    for echelle in (100, 200, 400):
        f = echelle / 100
        fichiers[f"Square44x44Logo.scale-{echelle}.png"] = icone(round(44 * f))
        fichiers[f"Square150x150Logo.scale-{echelle}.png"] = tuile(*(round(150 * f),) * 2, 0.66)
        fichiers[f"StoreLogo.scale-{echelle}.png"] = icone(round(50 * f))
    for t in (16, 24, 32, 48, 256):
        fichiers[f"Square44x44Logo.targetsize-{t}.png"] = icone(t)
        # « unplated » : sans plaque de couleur derrière, dans la barre des
        # tâches. Le carré rouge de l'icône se voit bien en clair et en sombre.
        fichiers[f"Square44x44Logo.targetsize-{t}_altform-unplated.png"] = icone(t)
    for nom, image in fichiers.items():
        image.save(dossier / nom, optimize=True)
    print(f"{len(fichiers)} logos écrits dans {dossier}")


if __name__ == "__main__":
    main()
