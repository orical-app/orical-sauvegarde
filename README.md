# Orical Sauvegarde

Sauvegarde offline des dossiers Windows vers un disque externe ou une clé USB. Windows 10 et 11.

La copie est incrémentale : une nouvelle sauvegarde sur le même disque ne réécrit que les fichiers nouveaux ou modifiés. Les fichiers déjà présents sur le disque ne sont jamais supprimés.

Version actuelle : **0.1.0 bêta**.

## Téléchargement

Les binaires sont sur les [releases](https://github.com/ludovicspina/orical-sauvegarde/releases).

| Fichier | Rôle |
|---|---|
| `OricalSauvegarde.exe` | Version portable. Aucune installation. |
| `OricalSauvegarde-Setup.exe` | Installeur pour l’utilisateur courant, sans droits administrateur. Raccourci dans le menu Démarrer. |

## Utilisation

1. Les six dossiers sont cochés : Bureau, Documents, Images, Vidéos, Téléchargements, Musique. Décochez ceux que vous ne voulez pas.
2. **Ajouter un disque**, puis choisissez la clé, le disque externe ou un dossier.
3. Sur la carte du disque, à droite, **Mettre à jour**. La barre de progression s’affiche sur cette carte.

Les sauvegardes suivantes se font au même endroit, avec le même bouton. Seuls les fichiers nouveaux ou modifiés sont copiés.

La comparaison par défaut utilise la taille et la date de modification. Le mode BLAKE3, plus strict, se règle dans **Réglages**.

Attendez quelques secondes après la fin avant de retirer la clé : Windows peut encore vider son cache d’écriture.

## Où vont les fichiers

Un dossier `OricalSauvegarde_<utilisateur>` est créé dans l’emplacement choisi :

```text
E:\OricalSauvegarde_ludovic\
    Bureau\
    Documents\
    Images\
    Vidéos\
    Téléchargements\
    Musique\
```

Si le volume a un identifiant Windows (`\\?\Volume{...}\`), il est mémorisé. La lettre peut changer (`E:` puis `F:`) : l’application retrouve le disque.

La configuration est enregistrée à côté de l’exécutable (`orical-sauvegarde.json`) si le dossier est inscriptible, sinon dans `%APPDATA%\OricalSauvegarde`.

## Compilation

Prérequis : [Rust](https://rustup.rs/) stable (édition 2024) et les Build Tools Visual Studio C++, cible `x86_64-pc-windows-msvc`.

```powershell
cargo build --release
cargo test
```

L’exécutable est `target\release\OricalSauvegarde.exe`. En release, la console n’apparaît pas.

L’installeur se reconstruit avec [Inno Setup 6](https://jrsoftware.org/isinfo.php) :

```powershell
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\setup.iss
```

Le fichier produit est `OricalSauvegarde-Setup.exe` à la racine du dépôt.

## Copie

- **Taille et date** (défaut) : rapide. Une tolérance de 2 secondes absorbe l’arrondi de FAT32 et exFAT.
- **BLAKE3** : si la taille est identique, le contenu est vérifié.
- La copie est parallèle (1 à 8 fils, 4 par défaut). Au plus deux gros fichiers avancent en même temps.
- Un remplacement est d’abord écrit dans `nom.orical-tmp`, puis renommé. Une erreur ne détruit pas la copie précédente.
- Les chemins longs passent par le préfixe `\\?\`.
- Les liens et les jonctions ne sont pas suivis.
- Fichier verrouillé, accès refusé, chemin trop long ou disque plein : l’erreur est affichée et la copie continue, sauf si le disque est plein.
