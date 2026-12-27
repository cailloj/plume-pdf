# Plume PDF

Lecteur PDF léger écrit en Rust : un seul exécutable, sans DLL ni connexion Internet.

## Fonctions

- Lecture en défilement continu, zoom, saut de page, PDF protégés par mot de passe.
- **Recherche** dans le document (sans tenir compte des majuscules ni des accents),
  **sélection et copie** du texte.
- **Formulaires** : champs de texte, cases à cocher, boutons et listes se remplissent sur la
  page ; les valeurs sont écrites dans les vrais champs du PDF.
- **Signer** : signature dessinée, tapée au clavier ou importée (photo ou scan, fond blanc retiré).
- **Date** du jour en trois formats, **texte** libre ou mentions (« Lu et approuvé »…), **coches** et **croix**.
- Déplacement, redimensionnement, couleur, copie sur toutes les pages (paraphe), annuler / rétablir.
- **Impression** avec la boîte de dialogue de Windows, ajouts non enregistrés compris.
- L'enregistrement propose un nouveau fichier (`…-signé.pdf` ou `…-rempli.pdf`) ; le contenu d'origine est conservé à l'identique.

La signature est **visuelle** (comme une signature manuscrite scannée). Ce n'est pas une
signature électronique avec certificat.

## Installer

Le plus simple : [Plume PDF sur le Microsoft Store](https://apps.microsoft.com/detail/9MZMTCHZS0ST)
(gratuit, signé par Microsoft, mises à jour automatiques). Le Store installe
aussi l'association aux fichiers PDF : il suffit ensuite de choisir Plume PDF
comme application par défaut.

Sinon, chaque version publiée sur GitHub (onglet *Releases*) contient `plume-pdf.exe`.
Copiez-le dans un dossier qui ne bougera pas, par exemple `%USERPROFILE%\PlumePDF`,
puis, pour en faire le lecteur par défaut : clic droit sur un PDF, *Ouvrir avec*,
*Choisir une autre application*, *Rechercher une application sur ce PC*, et cochez
*Toujours utiliser cette application*.

La publication sur le Microsoft Store (paquet signé par Microsoft, sans alerte de
Windows) est décrite dans [packaging/STORE.md](packaging/STORE.md).

## Compiler

```
cargo build --release
```

L'exécutable se trouve dans `target/release/plume-pdf.exe`. Si la mémoire manque
pendant la compilation (machine de 8 Go), ajouter `-j1`.

Avant d'envoyer une modification :

```
cargo fmt
cargo clippy --release --all-targets -- -D warnings
cargo test --release
```

GitHub refait ces trois vérifications à chaque envoi. Pour publier une version :
augmenter `version` dans `Cargo.toml`, compléter `CHANGELOG.md`, puis
`git tag v0.2.0 && git push --tags` : l'exécutable est joint automatiquement.

Un essai réel d'impression vers « Microsoft Print to PDF » existe aussi, à lancer à la main :
`PDF_SOURCE=entree.pdf PDF_SORTIE=C:\chemin\sortie.pdf cargo test --release -- --ignored impression`.

## Raccourcis

| Touche | Action |
| --- | --- |
| Ctrl+O | Ouvrir |
| Ctrl+S / Ctrl+Maj+S | Enregistrer / Enregistrer sous |
| Ctrl+P | Imprimer |
| Ctrl+F | Rechercher |
| Entrée / Maj+Entrée, F3 / Maj+F3 | Résultat suivant / précédent |
| Glisser sur le texte, puis Ctrl+C | Copier du texte |
| Ctrl+Z / Ctrl+Y | Annuler / Rétablir |
| Ctrl+molette, Ctrl + et − | Zoom |
| Ctrl+0 | Ajuster à la largeur |
| Page préc. / suiv., Début, Fin | Changer de page |
| Flèches | Déplacer finement l'élément sélectionné, ou défiler |
| Suppr | Supprimer l'élément sélectionné |
| Tab / Maj+Tab | Champ de texte suivant / précédent (formulaire) |
| Échap | Abandonner l'outil ou la sélection |

## Organisation du code

| Fichier | Rôle |
| --- | --- |
| `src/app.rs` | Interface |
| `src/document.rs` | Ouverture et rendu des pages (fil séparé) |
| `src/annotation.rs` | Éléments ajoutés et leurs tracés |
| `src/history.rs` | Annuler / rétablir |
| `src/text.rs` | Texte des pages : recherche et sélection |
| `src/form.rs` | Champs de formulaire : lecture et écriture des valeurs |
| `src/signature.rs` | Création et mémorisation de la signature |
| `src/export.rs` | Écriture dans le PDF |
| `src/print.rs` | Impression (Windows) |

## Limites connues

- La sélection de texte se fait sur une seule page à la fois.
- Une page numérisée sans reconnaissance de caractères (OCR) n'a pas de texte à chercher.
- Formulaires : les calculs automatiques ne sont pas exécutés (total à saisir soi-même) ; les listes
  à choix multiples, les mots de passe et les formulaires purement XFA ne se remplissent pas.
- Les pages sont imprimées en images à 300 points par pouce au plus.
- La signature mémorisée est dans `%APPDATA%\LecteurPDF`, non chiffrée : toute
  personne ayant accès à votre session Windows peut la copier. Décochez
  « Mémoriser sur cet ordinateur » sur un poste partagé.

## Licence

[MIT](LICENSE). [Politique de confidentialité](PRIVACY.md) : aucune donnée ne quitte
votre ordinateur.
