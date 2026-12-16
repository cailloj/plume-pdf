# Publier Lecteur PDF sur le Microsoft Store

Le Store vérifie le paquet puis le **signe lui-même** : pas de certificat à acheter,
pas d'alerte SmartScreen, et les mises à jour arrivent automatiquement chez les
utilisateurs.

## 1. Une seule fois : le compte et le nom

1. Créer un compte développeur **individuel** sur <https://storedeveloper.microsoft.com>
   avec un compte Microsoft. Une vérification d'identité est demandée (pièce
   d'identité et selfie, quelques jours au plus).
2. Dans l'Espace partenaires (<https://partner.microsoft.com/dashboard>), *Applications
   et jeux*, *Nouveau produit*, *Application MSIX ou PWA* : **réserver le nom**.
   « Lecteur PDF » est probablement déjà pris ; essayer par exemple « Lecteur PDF
   Léger » ou un nom propre à vous. Le nom affiché dans le manifeste
   (`DisplayName`) doit être identique au nom réservé.
3. Dans *Gestion du produit*, *Identité du produit*, recopier dans
   [AppxManifest.xml](AppxManifest.xml) les trois valeurs marquées **IDENTITÉ** :
   - `Package/Identity/Name`
   - `Package/Identity/Publisher` (de la forme `CN=XXXXXXXX-XXXX-…`)
   - `Package/Properties/PublisherDisplayName`
4. Rendre le dépôt GitHub **public** : la politique de confidentialité
   ([PRIVACY.md](../PRIVACY.md)) doit avoir une adresse accessible à tous.

## 2. À chaque version : le paquet

Chaque envoi sur GitHub fabrique le paquet. Dans l'onglet *Actions*, ouvrir la
dernière exécution réussie et télécharger l'artefact **lecteur-pdf-msix** (un zip
contenant `lecteur-pdf.msix`).

Le numéro de version vient de `Cargo.toml` (0.4.0 donne 0.4.0.0). Le Store refuse
un paquet dont la version n'augmente pas : monter la version avant chaque nouvelle
soumission.

Le paquet n'est **pas signé** : il ne s'installe pas par double-clic, il se
téléverse dans l'Espace partenaires.

## 3. La soumission

| Rubrique | Quoi mettre |
|---|---|
| Tarification et disponibilité | Gratuit ; marchés : tous, ou France et pays francophones |
| Propriétés | Catégorie *Productivité* ; politique de confidentialité : `https://github.com/cailloj/lecteur-pdf/blob/main/PRIVACY.md` |
| Classification par âge | Questionnaire : aucun contenu sensible, aucun échange entre utilisateurs → 3+ |
| Paquets | Téléverser `lecteur-pdf.msix` |
| Fiche Store (français) | Description et captures ci-dessous |
| Notes pour la certification | Texte *runFullTrust* ci-dessous |

### Description

> Lecteur PDF léger et rapide : il ouvre en moins d'une seconde des documents
> qui font patienter d'autres lecteurs.
>
> - Lire : défilement continu, zoom, recherche (sans tenir compte des majuscules ni
>   des accents), copie du texte, PDF protégés par mot de passe.
> - Signer : signature dessinée, tapée au clavier ou importée d'une photo.
> - Compléter : date du jour, texte libre, mentions comme « Lu et approuvé »,
>   coches et croix, paraphe sur toutes les pages.
> - Imprimer, avec les ajouts.
>
> L'enregistrement crée un nouveau fichier et laisse l'original intact.
> Aucune connexion Internet, aucun compte, aucune publicité.
>
> La signature est visuelle, comme une signature manuscrite scannée ; ce n'est pas
> une signature électronique avec certificat.

**Courte description** : Lire, signer, dater et imprimer vos PDF. Léger, rapide,
sans connexion.

### Captures d'écran

Au moins une, au format 1366 × 768 ou plus grand. Suggestions : un document ouvert,
la fenêtre de signature, une page signée et datée.

### Justification de runFullTrust (notes pour la certification)

> Lecteur PDF est une application de bureau Win32 écrite en Rust, empaquetée en
> MSIX. La capacité runFullTrust est nécessaire au lancement de toute application
> Win32 empaquetée. L'application n'utilise aucune connexion réseau ; elle lit les
> PDF ouverts par l'utilisateur, écrit ceux qu'il enregistre, et imprime par la
> boîte de dialogue standard de Windows.

## 4. Après l'envoi

La certification prend en général de quelques heures à trois jours. En cas de refus,
le rapport indique la règle en cause ; corriger, monter la version, soumettre de
nouveau.
