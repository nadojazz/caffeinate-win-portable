CAFFEINATE pour Windows — paquet portable
=========================================

Version : 1.0 (port Rust de caffeinate.c, Apple, 2010)
Cible   : Windows 10 / 11 et equivalents Serveur (x86_64, UCRT fourni par le systeme)
Licence : APSL 2.0 pour le binaire (APSL-2.0.txt) ; MIT pour le script
          d'installation et la documentation (LICENSE-MIT.txt).


QU'EST-CE QUE C'EST ?
---------------------
"caffeinate" empeche Windows de mettre la machine en veille pendant une
operation donnee. C'est le port Windows de l'utilitaire caffeinate (Apple, 2010).
Il utilise les "power requests" Win32 (PowerCreateRequest / PowerSetRequest),
le meme modele que les assertions de l'original : un objet possede par le
process, avec une raison lisible, libere a la mort du process.


INSTALLATION
------------
Aucune. Copiez le dossier ou le fichier caffeinate.exe ou vous voulez
(disque dur, cle USB, etc.) et lancez-le. Aucun droits d'administrateur
ne sont necessaires, aucune entree de registre n'est ecrite, aucun service
n'est installe.

Pour l'utiliser depuis n'importe quel terminal, ajoutez simplement le dossier
a votre PATH, ou placez caffeinate.exe dans un dossier deja dans le PATH.


UTILISATION
-----------
    caffeinate.exe [-mdisu] [-h] [-t secondes] [-w PID] [commande ...]

Sans argument : empeche la veille inactive jusqu'a la fermeture du programme.

Exemples :
    caffeinate.exe -t 10
        Empeche la veille pendant 10 secondes.

    caffeinate.exe -d -t 5
        Garde l'ecran allume et le systeme eveille pendant 5 secondes.

    caffeinate.exe -i -w 4242
        Empeche la veille jusqu'a la fin du processus PID 4242.

    caffeinate.exe -i notepad.exe
        Lance notepad et maintient le systeme eveille pendant sa duree.

    caffeinate.exe -h
        Affiche l'aide.

Options :
    -i  SystemRequired   - empeche la veille systeme inactive
    -d  DisplayRequired  - garde l'ecran allume (ajoute automatiquement
                           SystemRequired, comme l'exige Microsoft)
    -s  SystemRequired   - uniquement sur secteur (AC)
    -u  ExecutionRequired - declare une activite utilisateur (5 secondes)
    -m  ignored          - pas d'equivalence Windows pour PreventDiskIdle
    -t  secondes         - duree ; avec une commande, la protection dure
                           jusqu'a la derniere des deux echeances (-t ou
                           fin de la commande)
    -w  PID              - attend la fin du PID ; ignore avec une commande


OBSERVER LES REQUETES
---------------------
    1. Lancez caffeinate.exe dans un terminal normal.
    2. Dans un terminal ADMINISTRATEUR : powercfg /requests

Vous verrez par exemple :
    DISPLAY:
        [PROCESS] ...\caffeinate.exe
            caffeinate asserting for 5 secs
    SYSTEM:
        [PROCESS] ...\caffeinate.exe
            caffeinate asserting for 5 secs

Le terminal doit rester ouvert pendant la duree indiquee par -t.


LIMITES (propres a Windows, pas au programme)
---------------------------------------------
* Le sommeil explicite (bouton marche/veille, fermeture du couvercle, menu
  Demarrer > Veille) annule les requetes : aucun logiciel ne peut l'empecher.
* En Modern Standby sur batterie, les requetes System/Execution sont supprimees
  5 minutes apres l'expiration du timeout de veille.
* -s n'est applique que sur secteur, faute d'equivalent Windows natif.
* -m n'a pas d'equivalent : l'option est acceptee mais ignoree avec un message.
* Un administrateur peut neutraliser une requete avec powercfg /requestsoverride.


CODE SOURCE ET LICENCE
----------------------
Ce binaire est un travail derive de caffeinate.c (Apple) et reste soumis a
l'Apple Public Source License 2.0 (APSL-2.0.txt), conformement a sa section 2.2.
Le code source Rust est fourni dans le projet : caffeinate_win.rs.
Le script d'installation et la documentation sont sous licence MIT
(LICENSE-MIT.txt) : il s'agit d'un "Larger Work" au sens de la section 4 APSL.

Recompilation (Rust 1.100+, toolchain windows-gnu, gcc/WinLibs) :
    cargo build --release --bin caffeinate
