# CamTracker6D

Suivi de la tête par webcam, sur 6 axes (3 rotations et 3 déplacements), envoyé aux jeux.

## Utilisation (Windows 64 bits)

1. Télécharger et lancer `CamTracker6D-Setup` depuis les [Releases](https://github.com/SeguierJonathan/CamTracker6D/releases) (sans droits administrateur).
2. Lancer CamTracker6D depuis le menu Démarrer, **avant** le jeu.
3. Regarder l'écran normalement et appuyer sur F9 pour centrer la vue.

La désinstallation se fait depuis les paramètres de Windows. Les réglages restent dans
`%APPDATA%\CamTracker6D`.

## Sorties

| Sortie | Pour | Systèmes |
|---|---|---|
| TrackIR et FreeTrack | Simulateurs compatibles, jeux 64 bits | Windows |
| UDP | Tes propres jeux, opentrack | Tous |

CamTracker6D déclare ses DLL dans le registre de l'utilisateur
(`HKCU\Software\NaturalPoint` et `HKCU\Software\Freetrack`) et rétablit les valeurs
précédentes en quittant.

### Format UDP

Un paquet de 48 octets environ toutes les 4 ms, vers `127.0.0.1:4242` par défaut :
6 nombres `f64` petit-boutistes.

| Octets | Valeur | Unité | Sens positif |
|---|---|---|---|
| 0 | X | cm | vers la gauche |
| 8 | Y | cm | vers le haut |
| 16 | Z | cm | en reculant |
| 24 | lacet | degrés | tourner à droite |
| 32 | tangage | degrés | lever la tête |
| 40 | roulis | degrés | pencher à gauche |

## Diagnostic

- `camtracker6d-cli cameras` : liste des caméras
- `camtracker6d-cli camera 10` : mesures en direct pendant 10 s, sans rien envoyer aux jeux
- `camtracker6d-cli simulate 30` : mouvement artificiel envoyé aux jeux, sans caméra
- `camtracker6d-cli image photo.png sortie.png` : analyse d'une photo

## Compiler et tester

`cargo build --release --workspace` puis `cargo test --release --workspace`, CamTracker6D fermé.

## Organisation

- `app` : application, suivi, outil de diagnostic
- `npclient`, `ftclient` : DLL chargées par les jeux
- `trackir` : processus factice que certains jeux recherchent
- `ftshm` : mémoire partagée FreeTrack
- `installer` : script de l'installateur Windows (Inno Setup)

## Crédits

- Modèles de visage et modèle canonique : MediaPipe (Google), licence Apache 2.0, convertis en ONNX.
- Protocoles et table des jeux (`games.csv`) : opentrack, FaceTrackNoIR, linuxtrack, FreeTrack.
- Photo de test : Eileen Collins, NASA, domaine public.

Détails et licences : dossier `licenses`.

## Publier une version

Changer `version` dans `Cargo.toml`, compiler (pour mettre à jour `Cargo.lock`), puis envoyer un tag `v` identique,
par exemple `v0.2.0` : GitHub compile, teste et publie l'installateur.

## Licence

MIT, voir `LICENSE`. Éléments tiers : dossier `licenses`.
