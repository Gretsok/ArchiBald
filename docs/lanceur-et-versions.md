# Lanceur, versions et mises à jour

Conception décidée avec l'utilisateur le 19 décembre 2026. Suivi dans `tasks.md`, section 5.

## Pourquoi un lanceur

Une équipe qui partage un projet PostgreSQL doit pouvoir figer sa version d'ArchiBald, alors que
chacun de ses membres travaille aussi sur d'autres projets, figés ailleurs ou à jour. Une seule
installation ne peut pas servir les deux : plusieurs versions vivent donc côte à côte, et un
lanceur choisit, pour chaque projet, celle qui l'ouvre.

Conséquence : la « nouvelle installation pour une version majeure » n'a plus lieu d'être. Une
majeure s'installe à côté des autres, comme une mineure ; elle n'est simplement jamais proposée
d'elle-même (voir « Proposer les versions »).

## Règles de version

Elles valent pour l'application ; le lanceur a les siennes (voir « Deux familles de versions »).

| Changement | Peut modifier le schéma ou le sens des données ? | Proposé sans qu'on le cherche ? |
|---|---|---|
| Correctif `x.y.Z` | **Jamais** | Oui, même sur un projet figé |
| Mineure `x.Y.0` | Oui | Oui, sauf projet figé |
| Majeure `X.0.0` | Oui | Non : réglages ou GitHub |

« Le sens des données » couvre ce que le schéma ne voit pas : une nouvelle valeur dans une colonne
`TEXT` (type de référence, portée…), une règle du domaine qui change l'interprétation d'un champ.
`cargo xtask bump` refuse un correctif si le **format** (ci-dessous) a changé depuis le dernier tag.

## Format des données

Le format est le numéro de schéma (`schema_version`, `archibald_store::FORMAT`) : la table existe
depuis la première version et toutes la savent lire. On ajoute une migration à chaque changement de
schéma **et** à chaque changement de sens sans changement de schéma ; elle ne fait alors que monter
le numéro. Un projet d'un format plus ancien s'ouvre en lecture seule, ou en écriture après mise à
jour acceptée ; d'un format plus récent, il ne s'ouvre pas, mais ses paramètres se lisent
(`Store::read_info_without_opening`) pour dire quelle version l'ouvrira.

## La table des paramètres du projet

```sql
CREATE TABLE archibald_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
```

**Ce format ne changera jamais** : toutes les versions, passées et futures, et le lanceur, la lisent
avant toute migration, en lecture seule. On ajoute des clés, on n'en retire ni n'en renomme aucune.
La lecture contrôle que la table est exactement celle-ci (une table déguisée est refusée).

| Clé | Valeur | Rôle |
|---|---|---|
| `pin` | `0.3`, `1.2`… ou absent | Version figée : majeure et mineure ; les correctifs restent libres |
| `pin_offered` | `1` ou absent | Proposition de figer déjà faite (base non SQLite) |

La 0.1.0 publiée ne connaît pas cette table ; on l'accepte, faute d'utilisateurs à protéger.

## Le lanceur

Un petit exécutable sans fenêtre, sous trois noms, à la façon de `rustup` :

| Nom | Démarre |
|---|---|
| `archibald` | l'application |
| `archibald-cli` | la CLI |
| `archibald-mcp` | le serveur MCP |

Il est compilé en deux exécutables identiques à un détail près : `archibald-launcher` (console),
copié sous les noms `archibald-cli` et `archibald-mcp`, et `archibald-launcher-gui` (sans console
sous Windows), copié sous le nom `archibald`. `archibald-launcher` gère aussi les versions : `list`,
`available`, `install 0.3.2 | 0.3 | latest`, `uninstall`, `default`, `self-update`.

Les vrais binaires (`archibald`, `archibald-cli`, `archibald-mcp`) vivent dans `versions/<X.Y.Z>/`
du dossier de données de l'utilisateur (sans droits d'administrateur) ; la version par défaut est
dans `launcher.toml`, à côté. La version est choisie dans cet ordre :

1. `+0.3.2` en premier argument, ou la variable `ARCHIBALD_VERSION` ;
2. le projet passé en argument : sa clé `pin` (dernier correctif installé de cette mineure) ;
   sinon la version par défaut si son format est au moins celui du projet (elle proposera la mise
   à jour s'il est plus ancien) ; sinon la plus récente qui sait l'ouvrir ;
3. la version par défaut de l'utilisateur (la plus récente installée, sauf choix contraire).

Une préversion n'est jamais choisie d'elle-même : seulement nommée, ou version par défaut. Chaque
version installée a un manifeste `versions/<X.Y.Z>/version.toml` (`version`, `format`,
`min_launcher`), écrit à la publication par `cargo xtask manifest` ; le lanceur refuse de démarrer
une version qui demande un lanceur plus récent que lui, et dit de le mettre à jour.
`ARCHIBALD_HOME` remplace le dossier de données ; `archibald-launcher install-file <archive>`
installe une archive téléchargée à la main, vérifiée par le `SHA256SUMS` (et sa signature) posé à
côté ; sans rien pour la vérifier, il faut ajouter `--unverified`.

Si la version voulue manque : pour l'application, le lanceur propose de l'installer (boîte de
dialogue), puis la démarre ; pour la CLI et le serveur MCP, il écrit ce qui manque et la commande
qui l'installe, et sort avec le code 3. Le projet est le premier argument qui en est un (fichier ou
adresse PostgreSQL, mot de passe dans `ARCHIBALD_PGPASSWORD`) ; s'il est illisible, le lanceur fait
comme sans projet et laisse la version démarrée le dire. La version démarrée reçoit le dossier du
lanceur dans `ARCHIBALD_LAUNCHER`.

Sous Unix, le lanceur remplace son processus (`exec`) ; sous Windows, il démarre l'enfant avec les
mêmes flux d'entrée et de sortie et rend son code de sortie : le serveur MCP parle par stdio et ne
voit pas la différence.

**« Connecter une IA »** donne le chemin du lanceur `archibald-mcp`, plus jamais celui d'un binaire
versionné : quand l'équipe change de version, la configuration du client IA reste juste.

Ouvrir depuis l'application un projet figé sur une autre version relance l'application par le
lanceur avec ce projet.

## Proposer les versions

- Le lanceur vérifie au plus une fois par jour, dans un fil de fond de l'application, la liste des
  versions publiées (API GitHub). Réglage pour le couper.
- La plus récente des propositions (le **dernier correctif** d'une mineure installée, ou une
  nouvelle **mineure** de la même majeure) est annoncée en pied d'accueil, avec « Installer » et
  « Plus tard ». Jamais de majeure ni de préversion : elles se choisissent dans la fenêtre des
  versions. L'annonce est faite hors de tout projet ; un projet figé reste ouvert par le lanceur
  dans la version de son équipe, quelle que soit la version installée.
- **Réglages → Versions d'ArchiBald** : versions installées (retirer, choisir celle par défaut),
  versions publiées pas encore installées (installer, notes de version), recherche quotidienne.
  La version qui tourne ne se retire pas ; retirer celle par défaut rend la main à la plus récente.
  Plus tard : pour chacune, ce qu'elle ouvre encore parmi les projets récents.
- Installer : télécharger l'archive de la plateforme, la vérifier par `SHA256SUMS`, lui-même
  signé (`SHA256SUMS.sig`, voir `CONTRIBUTING.md`), l'extraire dans
  un dossier temporaire, puis la renommer en `versions/<X.Y.Z>/`. Une installation interrompue ne
  laisse jamais de version à moitié installée.
- On peut aussi télécharger une archive sur GitHub et la donner au lanceur (« Installer depuis un
  fichier »).

## Mettre un projet à jour (migration)

Toujours demandé (choix de l'utilisateur) :

> Ce projet est au format 4 ; cette version l'écrit au format 5. Après la mise à jour, les versions
> antérieures à 0.5 ne pourront plus l'ouvrir. [Garder une copie] [Mettre à jour] [Ouvrir en lecture seule]

- **Garder une copie** : SQLite, copie du fichier ; PostgreSQL, export du projet entier vers un
  fichier SQLite choisi par l'utilisateur (le store connaît les deux moteurs).
- PostgreSQL : le message ajoute que tous les membres de l'équipe devront passer à cette version.
- La migration tient le verrou de `sync_state` : deux postes ne migrent jamais ensemble, et le
  second n'a plus rien à faire.
- Un poste resté ouvert sur l'ancienne version relit le format à chaque synchronisation et avant
  chaque écriture ; s'il a augmenté, il passe en lecture seule avec un bandeau « Ce projet a été
  mis à jour pour la 0.5 » et un bouton qui le rouvre par le lanceur. Il ne plante jamais.

## Qui a le droit

L'application ne peut rien interdire : tout client qui peut écrire dans une table peut la modifier.
La seule vraie barrière est la base.

- **PostgreSQL** : le propriétaire du schéma est le *responsable* ; lui seul migre, fige ou
  défige. Les membres n'ont que les droits sur les données (`SELECT`, `INSERT`, `UPDATE`,
  `DELETE`) et la lecture de `archibald_meta`. `archibald-cli grants <rôle>` écrit les `GRANT` à
  exécuter.
- L'application interroge ses droits et ne propose ni migration ni changement de figeage à qui ne
  les a pas ; elle explique à qui s'adresser.
- **SQLite** : celui qui a le fichier en est le responsable.

À la première ouverture d'une base non SQLite par un responsable (`pin_offered` absent), une
fenêtre propose de figer le projet sur la version actuelle.

## Deux familles de versions dans le même dépôt

Le lanceur est une crate de ce workspace (`archibald-launcher`) : il lit `archibald_meta` avec le
code du store, partage la CI et `xtask`. Mais il est **publié à part**, avec son propre numéro.

| | Application | Lanceur |
|---|---|---|
| Tag | `v0.3.0` | `launcher-v1.2.0` |
| Numéro | `version` du workspace | `version` propre, dans `crates/archibald-launcher/Cargo.toml` |
| Contenu de l'archive | `archibald-app`, `archibald-cli`, `archibald-mcp` | Le lanceur sous ses trois noms |
| Marquée « Latest » sur GitHub | Non (`--latest=false`) | **Oui** : c'est ce qu'on télécharge |
| Notes | Rubriques habituelles des deux `CHANGELOG` | Rubrique « Lanceur » / « Launcher » des deux `CHANGELOG` |

- **Première installation** : l'utilisateur télécharge le lanceur (lien du README). Au premier
  démarrage, le lanceur installe la dernière version de l'application, avec son accord. Sans
  réseau, il accepte une archive d'application donnée à la main (« Installer depuis un fichier »).
- **Le lanceur ne se fie jamais à `/releases/latest`** : il lit la liste des versions publiées et
  les trie par préfixe de tag (`v` pour l'application, `launcher-v` pour lui-même).
- **Mise à jour du lanceur** : il cherche ses propres versions comme celles de l'application,
  vérifie l'archive par `SHA256SUMS`, et se remplace (sous Windows, en renommant d'abord
  l'exécutable en cours d'usage). Ses correctifs et mineures sont proposés au démarrage ; une
  majeure seulement dans les réglages.
- **Contrat entre les deux** : le lanceur doit savoir démarrer toutes les versions de l'application
  publiées depuis lui. Ce contrat (disposition de `versions/<X.Y.Z>/`, `archibald_meta`, arguments
  `+X.Y.Z`, variable `ARCHIBALD_VERSION`) ne s'élargit qu'en ajoutant ; le retirer ou le changer
  demande une majeure du lanceur. Chaque version de l'application déclare la version minimale du
  lanceur qu'elle attend ; un lanceur trop ancien propose d'abord de se mettre à jour.
- **Publication** : une fusion dans `main` publie chaque famille dont le tag n'existe pas encore
  (l'application, le lanceur, ou les deux). `cargo xtask bump app|launcher` monte l'une ou l'autre ;
  `cargo xtask notes app|launcher` en tire les notes.
- **macOS** : `ArchiBald.app` contient le lanceur ; les versions de l'application vont dans
  `~/Library/Application Support/ArchiBald/versions/`. Son contenu (icône, type de fichier
  `.archibald`) est dans `crates/archibald-launcher/macos/`. Le système n'associe une fenêtre à
  `ArchiBald.app` que s'il l'a lui-même démarrée : le serveur MCP passe donc par `open`. Un
  double-clic n'arrive pas en argument mais par un événement, après que le lanceur a cédé la place :
  il démarre la version par défaut, et c'est elle qui ouvre le fichier (`archibald-opened-files`).

## Découpage

| Étape | Crate | Contenu |
|---|---|---|
| 1 | `store` | `archibald_meta`, `FORMAT`, lecture figée, verrou de migration, relecture du format à la synchronisation, droits |
| 2 | `archibald-versions` (nouvelle) | Choix de version, propositions, liste GitHub, téléchargement vérifié, installation atomique, manifeste |
| 3 | `archibald-launcher` (nouvelle) | Les trois noms, `exec` / enfant, erreurs, premier démarrage, mise à jour de lui-même |
| 4 | `app` | Réglages → Versions, bandeaux, fenêtre de migration, proposition de figer, relance, « Connecter une IA » |
| 5 | `cli` | `grants`, `pin`, `upgrade` (les versions installées : `archibald-launcher`) |
| 6 | `xtask`, CI | Règle du correctif, deux numéros (`bump` ou `bump launcher`), `version.toml` des archives (`cargo xtask manifest`), deux familles d'archives, « Latest » au lanceur, liens du README |
