# Lecteur PDF

Lecteur PDF léger écrit en Rust : un seul exécutable, sans DLL ni connexion Internet.

## Fonctions

- Lecture en défilement continu, zoom, saut de page, PDF protégés par mot de passe.
- **Signer** : signature dessinée, tapée au clavier ou importée (photo ou scan, fond blanc retiré).
- **Date** du jour en trois formats, **texte** libre ou mentions (« Lu et approuvé »…), **coches** et **croix**.
- Déplacement, redimensionnement, couleur, copie sur toutes les pages (paraphe), annuler / rétablir.
- **Impression** avec la boîte de dialogue de Windows, ajouts non enregistrés compris.
- L'enregistrement propose un nouveau fichier `…-signé.pdf` ; le contenu d'origine est conservé à l'identique.

La signature est **visuelle** (comme une signature manuscrite scannée). Ce n'est pas une
signature électronique avec certificat.

## Compiler

```
cargo build --release
```

L'exécutable se trouve dans `target/release/lecteur-pdf.exe`. Si la mémoire manque
pendant la compilation, ajouter `-j2`. Les tests se lancent avec `cargo test`.

## Raccourcis

| Touche | Action |
| --- | --- |
| Ctrl+O | Ouvrir |
| Ctrl+S / Ctrl+Maj+S | Enregistrer / Enregistrer sous |
| Ctrl+P | Imprimer |
| Ctrl+Z / Ctrl+Y | Annuler / Rétablir |
| Ctrl+molette, Ctrl + et − | Zoom |
| Ctrl+0 | Ajuster à la largeur |
| Page préc. / suiv., Début, Fin | Changer de page |
| Flèches | Déplacer finement l'élément sélectionné, ou défiler |
| Suppr | Supprimer l'élément sélectionné |
| Échap | Abandonner l'outil ou la sélection |

## Organisation du code

| Fichier | Rôle |
| --- | --- |
| `src/app.rs` | Interface |
| `src/document.rs` | Ouverture et rendu des pages (fil séparé) |
| `src/annotation.rs` | Éléments ajoutés et leurs tracés |
| `src/signature.rs` | Création et mémorisation de la signature |
| `src/export.rs` | Écriture dans le PDF |
| `src/print.rs` | Impression (Windows) |

La signature mémorisée est dans `%APPDATA%\LecteurPDF`, non chiffrée.
