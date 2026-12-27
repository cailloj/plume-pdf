# Historique des versions

## Non publié

- **Remplissage des formulaires** : cliquez dans un champ bleuté pour écrire,
  cocher ou choisir dans une liste ; Tab passe au champ de texte suivant. Les
  valeurs sont enregistrées dans les champs du PDF, donc relues par les autres
  logiciels, et sont prises en compte à l'impression.

## 0.5.0

- L'application s'appelle désormais **Plume PDF**, nom réservé sur le
  Microsoft Store. L'exécutable devient `plume-pdf.exe` ; la signature
  mémorisée est conservée.
- Paquet MSIX pour le Microsoft Store, fabriqué par GitHub à chaque envoi,
  avec ses logos et l'association aux fichiers PDF.
- Licence MIT et politique de confidentialité.
- Intégration continue sur les versions récentes des actions GitHub (Node 24).
- L'exécutable indique son éditeur, sa description et son copyright
  (Propriétés, onglet Détails).

## 0.4.0

- Nouvelle apparence, plus sobre : police du système (Segoe UI), gris
  neutres et un seul bleu, boutons de barre d'outils sans cadre, navigation
  et zoom à droite, annuler et rétablir en pictogrammes.
- La page flotte sur le fond avec une ombre douce.
- Écran d'accueil épuré, sans barre d'outils, avec un bouton « Ouvrir un PDF… ».
- Les messages s'affichent dans une bulle qui s'efface d'elle-même ; les
  erreurs restent jusqu'à ce qu'on les ferme.
- Fenêtres de dialogue aérées, bouton principal en bleu à droite.
- Suit le mode clair ou sombre de Windows.

## 0.3.0

- Recherche dans tout le document (Ctrl+F, loupe), sans tenir compte des
  majuscules ni des accents : résultats surlignés, Entrée / Maj+Entrée ou F3
  pour passer de l'un à l'autre.
- Sélection du texte en glissant sur la page, copie avec Ctrl+C.
- « Copier le texte de la page ».
- Le texte des PDF numérisés avec reconnaissance de caractères (OCR) est
  aussi trouvé.
- Vérifications sur GitHub avec une version de Rust fixée (1.100.0).

## 0.2.0

- Impression par la boîte de dialogue de Windows (bouton Imprimer, Ctrl+P),
  ajouts non enregistrés compris.
- Icône dans la fenêtre et dans l'exécutable.
- Correction : renoncer au choix d'un fichier après « Ne pas enregistrer » ne fait
  plus perdre la protection des ajouts en cours.
- Correction : les images des éléments supprimés sont libérées de la mémoire.
- « Copier sur toutes les pages » prévient quand le document n'a qu'une page.
- Vérifié : les PDF à modification restreinte (sans mot de passe d'ouverture)
  s'enregistrent correctement.
- Vérification automatique sur GitHub (mise en forme, Clippy, tests) et
  publication de l'exécutable à chaque version.

## 0.1.0

- Lecture, zoom, PDF protégés par mot de passe.
- Signature dessinée, tapée ou importée ; date, texte, coches et croix.
- Enregistrement incrémental qui conserve le contenu d'origine.
