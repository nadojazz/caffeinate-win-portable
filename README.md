# caffeinate-win-portable

Port Windows de `caffeinate.c` (Apple, 2010), écrit en Rust. Empêche la mise en veille de Windows pendant une opération, **sans droits administrateur**.

## Principe

Le programme utilise les *power requests* Win32 (`PowerCreateRequest` / `PowerSetRequest` / `PowerClearRequest`) plutôt que `SetThreadExecutionState` : c'est le même modèle que les assertions IOKit de l'original — un objet possédé par le process, avec une raison lisible par `powercfg /requests`, libéré à la mort du process.

L'attente est assurée par un seul `WaitForMultipleObjects` sur le thread principal, avec des timers waitable : aucun thread d'attente n'est créé.

## Utilisation

```
caffeinate.exe [-mdisu] [-h] [-t secondes] [-w PID] [commande ...]
```

Sans argument, empêche la veille inactive jusqu'à la fermeture du programme.

| Option | Effet |
|---|---|
| `-i` | `SystemRequired` — empêche la veille système inactive |
| `-d` | `DisplayRequired` — garde l'écran allumé (ajoute automatiquement `SystemRequired`, exigence de Microsoft) |
| `-s` | `SystemRequired` uniquement sur secteur |
| `-u` | `ExecutionRequired` — activité utilisateur, limitée à 5 s si `-t` n'est pas donné |
| `-m` | Acceptée mais ignorée : pas d'équivalent Windows pour `PreventDiskIdle` |
| `-t N` | Durée en secondes |
| `-w PID` | Attend la fin du PID (ignorée si une commande est fournie) |

Avec une commande, la protection dure jusqu'à la **dernière** des deux échéances : la fin de `-t` ou la fin de la commande. Par exemple `caffeinate -t 2 cmd /c ping -n 6 127.0.0.1` protège pendant ~5 s, et `caffeinate -t 7 ... ping -n 4 ...` pendant ~7 s.

## Installation

- **Portable** : copier `caffeinate.exe` où l'on veut.
- **Installeur utilisateur** : `installer/caffeinate-setup.exe` (généré par Inno Setup). Installe dans `%LOCALAPPDATA%\Programs\Caffeinate` et ajoute ce dossier au PATH de l'utilisateur (`HKCU\Environment`). Aucun droit administrateur, aucune clé `HKLM`, aucun service.

## Construction

```powershell
cargo build --release
```

Nécessite Rust avec la cible `windows-gnu` et un GCC MinGW (par exemple WinLibs). Le profil release active LTO, `codegen-units = 1`, `strip` et `panic = "abort"`.

Pour reconstruire l'installeur :

```powershell
Copy-Item target\release\caffeinate.exe installer\caffeinate.exe
& "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe" installer\caffeinate.iss
Compress-Archive installer\caffeinate.exe,installer\README.txt,installer\APSL-2.0.txt,installer\LICENSE-MIT.txt -DestinationPath caffeinate-portable.zip
```

Les tests unitaires se lancent avec `cargo test`.

## Observer les requêtes

Lancer `caffeinate` dans un terminal normal, puis dans un terminal **administrateur** :

```
powercfg /requests
```

## Limites propres à Windows

- La veille explicite (bouton, couvercle, menu Démarrer) annule les requêtes : aucun logiciel ne peut l'empêcher.
- En Modern Standby sur batterie, les requêtes `System`/`Execution` sont supprimées après le timeout de veille.
- `-m` n'a pas d'équivalent ; `-s` ne s'applique que sur secteur.
- Un administrateur peut neutraliser une requête avec `powercfg /requestsoverride`.

## Licence

`caffeinate_win.rs` et le binaire sont des œuvres dérivées de `caffeinate.c` (Apple) et restent sous **APSL 2.0** (`installer/APSL-2.0.txt`), conformément à la section 2.2. Le script d'installation et la documentation sont sous **MIT** (`LICENSE-MIT.txt`), en tant que « Larger Work » au sens de la section 4 APSL.
