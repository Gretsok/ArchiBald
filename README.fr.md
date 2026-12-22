<h1 align="center">ArchiBald</h1>

<p align="center">
  <strong>Dessinez l'architecture de votre projet. Confiez-la à votre IA.</strong>
</p>

<p align="center">
  <a href="https://github.com/Gretsok/ArchiBald/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/Gretsok/ArchiBald?filter=v*&label=version&color=f26b3a"></a>
  <a href="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml/badge.svg?branch=develop"></a>
  <a href="LICENSE"><img alt="Licence MIT" src="https://img.shields.io/badge/licence-MIT-blue"></a>
</p>

<p align="center">
  <a href="#installation">Télécharger</a> ·
  <a href="#premiers-pas">Premiers pas</a> ·
  <a href="#connecter-un-assistant-ia">Connecter une IA</a> ·
  <a href="#travailler-en-équipe">Travailler en équipe</a> ·
  <a href="CHANGELOG.fr.md">Nouveautés</a> ·
  <a href="README.md">English</a>
</p>

![La fenêtre d'ArchiBald : les systèmes d'un service de streaming musical reliés par leurs dépendances, l'inspecteur ouvert sur le système Lecture](docs/images/fr/overview.png)

Les assistants IA écrivent du code vite, mais devinent tout ce que vous ne leur avez pas dit.
ArchiBald est une application de bureau où l'architecture se décide d'abord : quels systèmes
existent, de quoi chacun est responsable, qui dépend de qui, ce qui entre et ce qui sort. De ce
graphe, il tire des specs précises pour votre assistant de code.

Il ne lit pas votre code. Il fixe vos **intentions**, pour que vous, votre équipe et votre IA soyez
d'accord avant la première ligne.

- **Des specs qui ne laissent rien deviner.** Elles disent ce qui est exigé, ce qui reste libre, et
  ce que vous n'avez pas encore tranché.
- **L'IA propose, vous décidez.** Elle travaille sur une copie isolée, sous vos yeux. Rien n'entre
  dans votre projet avant votre relecture.
- **Un seul projet pour toute l'équipe.** Chacun le modifie en même temps que les autres, et chaque
  changement est signé et peut être annulé.
- **Vos données restent chez vous.** Un fichier sur votre ordinateur, ou votre propre base
  PostgreSQL. Ni compte, ni télémétrie.

Windows, macOS et Linux · français et anglais · libre et gratuit (MIT).

## Du graphe aux specs

Vous dessinez le service d'abonnements d'une application musicale :

![Dans le service d'abonnements : à gauche, un endpoint HTTP et une tâche planifiée appellent deux actions ; à droite, ce qui en sort : un message, un appel HTTP vers Paiement, une facture en fichier et un e-mail ; en dessous, une structure et une énumération](docs/images/fr/nodes.png)

ArchiBald écrit ceci pour votre assistant (extraits) :

```markdown
## Points d'entrée
- `Streaming musical / Abonnements` (application)
  - `Souscrire` (endpoint HTTP) — `POST /abonnements`
  - `Renouveler` (tâche)

### Action `Ouvrir un abonnement`
> Crée l'essai d'un compte.

**Notes de l'auteur**
> Un seul essai gratuit par compte.

**Entrée**
- `formule: Formule`

**Dépend de** (liste ouverte)
- `Streaming musical / Abonnements / Annoncer l'essai`
- `Streaming musical / Comptes` — Rattacher au compte

### Énumération `Statut`
> Où en est un abonnement.

**Variantes** (liste exhaustive)
- `Essai(Date)`
- `Actif`
- `Resilie`
```

Chaque export commence par un court guide qui explique à l'IA comment le lire : « liste exhaustive »
veut dire ne rien ajouter, et ce qui est marqué comme manquant se demande, ne s'invente pas. Exportez
tout le projet ou un seul système, en Markdown ou en JSON.

## Ce que vous pouvez faire

### Décrire un système aussi précisément qu'il le faut

- **Des systèmes dans des systèmes.** Donnez à chacun sa responsabilité, reliez-le à ce dont il a
  besoin, et dites pourquoi. Les champs définis une fois (couche, équipe, criticité…) se remplissent
  dans tout ce qu'il contient.
- **Ce qui entre, ce qui sort.** Applications, services externes, endpoints HTTP, tâches planifiées,
  appels HTTP, fichiers, messages et notifications ont chacun leur forme et leur icône.
  <kbd>Ctrl</kbd>+<kbd>Maj</kbd>+<kbd>E</kbd> liste toutes les entrées et sorties du projet.
- **Les classes qui comptent.** Classes, structures et énumérations, avec leurs attributs, leurs
  méthodes et leurs types. Utilisez un type d'un autre système : ArchiBald ajoute la dépendance qui
  manquait.
- **Le reste avec vos mots.** Les commentaires, et les liens vers une page web ou un fichier du
  projet, sont transmis à l'IA avec les specs.

ArchiBald signale aussi ce qui manque, comme une description vide, un cycle de dépendances ou un
champ obligatoire non rempli, sans jamais vous bloquer.

![Dans le système Lecture, en thème sombre : les classes Lecteur, FileDAttente et Telechargement avec leurs attributs et méthodes](docs/images/fr/classes.png)

### Laisser une IA proposer, et garder la main

![Claude compose un système Podcasts : les nouveaux blocs apparaissent un à un dans le graphe, avec une barre pour mettre en pause, changer de vitesse ou passer](docs/images/fr/live.png)

Claude Code, Claude Desktop et les autres assistants [MCP](https://modelcontextprotocol.io) se
connectent à votre projet par le serveur fourni.

1. **Ils travaillent à part.** Chaque travail va dans une **transaction**, une copie isolée, comme
   une branche Git.
2. **Vous regardez.** Le graphe se compose bloc par bloc pendant qu'ils écrivent. Mettez en pause,
   accélérez ou passez au résultat.
3. **Vous relisez.** Voyez ce qui a changé, élément par élément, puis appliquez ou abandonnez.
4. **Vous pouvez revenir en arrière.** Une fois appliqué, ce travail est une entrée de l'historique,
   que vous pouvez annuler.

![Relecture d'une transaction proposée par Claude : un système Podcasts, une classe, deux dépendances et une description complétée](docs/images/fr/review.png)

### Travailler ensemble, en direct

![Plusieurs personnes sur un même projet : l'historique montre une classe ajoutée par Malik, un système modifié par Léa et les podcasts de Claude appliqués par Camille, pendant qu'un bandeau annonce « Projet mis à jour hors de cette fenêtre »](docs/images/fr/team.png)

Placez le projet dans une base PostgreSQL partagée, et toute l'équipe l'ouvre en même temps. Ce que
les autres changent apparaît en deux secondes environ, sans déplacer votre vue ni interrompre ce que
vous tapez.

- **Les modifications se combinent.** Deux personnes qui changent des champs différents d'un même
  système gardent chacune leur travail. Sur le même champ, la dernière modification l'emporte, et la
  valeur précédente reste dans l'historique.
- **Rien n'est écrasé dans votre dos.** Modifiez un élément qu'un collègue vient de supprimer, et
  ArchiBald vous le dit au lieu de le faire revenir.
- **Les gros changements peuvent attendre une relecture.** Travaillez dans une transaction, et
  appliquez-la quand l'équipe est d'accord.

## Conçu pour qu'on puisse compter dessus

- **Rien ne se perd.** Tout est enregistré au fur et à mesure, et chaque changement entre dans un
  historique qui n'est jamais réécrit : annuler un ancien changement y ajoute une entrée.
- **Discret.** ArchiBald contacte GitHub pour chercher et télécharger ses nouvelles versions, et la
  recherche quotidienne se désactive. Pour le reste, il ne parle qu'à la base que vous choisissez. La
  connexion à une base partagée est chiffrée par défaut, et son mot de passe n'est jamais enregistré.
- **Vous n'êtes pas enfermé.** Les projets sont de simples bases SQLite ou PostgreSQL, exportables en
  Markdown ou en JSON quand vous voulez, depuis l'application ou en ligne de commande.
- **Pas de mise à jour surprise.** Le lanceur garde plusieurs versions côte à côte, et une équipe
  peut figer son projet sur l'une d'elles.
- **Utilisable par tous.** Tout se fait au clavier, chaque commande a un nom pour les lecteurs
  d'écran, et rien ne repose sur la seule couleur. Thèmes clair et sombre, taille de l'interface
  réglable ; animations et sons se réduisent ou se coupent.
- **Testé à chaque changement.** Un millier de tests automatiques passent sous Windows, macOS et
  Linux, et sur un vrai serveur PostgreSQL. Les failles connues et les licences incompatibles sont
  recherchées dans les dépendances. ArchiBald est écrit en Rust, sans code `unsafe` à lui.

ArchiBald est encore jeune : son numéro de version commence par 0, et il avance vite. Cette page suit
le développement : ce que les [nouveautés](CHANGELOG.fr.md) rangent sous « Non publié » arrive avec la
prochaine version.

## Installation

Téléchargez le **lanceur d'ArchiBald** de votre système depuis la
[dernière version](https://github.com/Gretsok/ArchiBald/releases/latest). Au premier démarrage, il
installe ArchiBald, puis garde plusieurs versions côte à côte : chaque projet s'ouvre dans la
version qui lui convient, et une équipe peut figer son projet sur une version.

| Système | Téléchargement |
|---|---|
| Windows 10 et 11 (64 bits) | [ArchiBald-Launcher-windows-x86_64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-windows-x86_64.zip) |
| macOS 11 ou plus récent (puce Apple) | [ArchiBald-Launcher-macos-arm64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-macos-arm64.zip) |
| Linux (64 bits) | [ArchiBald-Launcher-linux-x86_64.tar.gz](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-Launcher-linux-x86_64.tar.gz) |

ArchiBald n'est pas encore signé par Apple ni par Microsoft : le premier lancement demande une
étape de plus.

- **Windows** : décompressez, puis lancez `archibald.exe`. Si SmartScreen affiche « Windows a
  protégé votre ordinateur », cliquez sur **Informations complémentaires**, puis **Exécuter quand
  même**.
- **macOS** : décompressez et placez `ArchiBald.app` dans Applications. La première fois,
  faites un clic droit dessus et choisissez **Ouvrir**. Si macOS refuse encore, allez dans
  **Réglages Système › Confidentialité et sécurité** et cliquez sur **Ouvrir quand même**.
- **Linux** : décompressez, puis lancez `./archibald`. Il faut un pilote graphique avec Vulkan ou
  OpenGL.

À côté, `archibald-cli` et `archibald-mcp` démarrent l'outil en ligne de commande et le serveur
pour les IA de la bonne version, et `archibald-launcher` gère les versions installées
(`archibald-launcher help`). Le fichier `SHA256SUMS`, joint à chaque version, permet de vérifier ce
que vous avez téléchargé ; le lanceur vérifie ce qu'il installe.

## Premiers pas

1. Cliquez sur **Nouveau projet**, donnez-lui un nom et choisissez où l'enregistrer.
2. Ajoutez des systèmes avec **Nouveau système** (<kbd>Ctrl</kbd>+<kbd>N</kbd>) et décrivez la
   responsabilité de chacun.
3. Sélectionnez un système et appuyez sur <kbd>D</kbd> pour le relier à un système dont il
   dépend, puis dites pourquoi dans le panneau de droite.
4. <kbd>Entrée</kbd> ouvre un système ; ajoutez-y des classes avec **Nouvelle classe**
   (<kbd>Ctrl</kbd>+<kbd>Maj</kbd>+<kbd>N</kbd>), ou un autre genre de nœud avec <kbd>N</kbd>.
   <kbd>Retour arrière</kbd> remonte d'un niveau.
5. Cliquez sur **Exporter pour l'IA** (<kbd>Ctrl</kbd>+<kbd>E</kbd>) et copiez les specs dans
   votre assistant.

Tout est enregistré au fur et à mesure. <kbd>Ctrl</kbd>+<kbd>Z</kbd> annule,
<kbd>Ctrl</kbd>+<kbd>P</kbd> retrouve n'importe quoi par son nom, et **⋯ › Historique…** montre
chaque changement et qui l'a fait.

## Connecter un assistant IA

`archibald-mcp` permet à un assistant qui parle [MCP](https://modelcontextprotocol.io) (Claude
Code, Claude Desktop et d'autres) de lire et de modifier un projet, même ouvert dans ArchiBald.

Le plus simple : ouvrez votre projet, cliquez sur **⋯ › Connecter une IA…** et copiez la
configuration proposée pour Claude Code ou Claude Desktop. Avec Claude Code, cela ressemble à :

```sh
claude mcp add archibald -- /chemin/vers/archibald-mcp /chemin/vers/mon-projet.archibald
```

Par défaut, l'IA n'écrit que dans sa propre transaction : rien n'entre dans votre projet tant que
vous ne l'avez pas relu et appliqué. `--read-only` la limite à la lecture, `--allow-apply` la
laisse appliquer elle-même son travail (l'historique permet toujours de l'annuler).

Ces options limitent le serveur, pas l'assistant : une IA qui dispose aussi d'un terminal pourrait
modifier le fichier du projet sans passer par lui. La
[documentation du serveur](crates/archibald-mcp/README.md) explique comment garantir la relecture.

## En ligne de commande

```sh
archibald-cli export mon-projet.archibald -o specs.md   # specs en Markdown (ou --format json)
archibald-cli check mon-projet.archibald                # ce qui manque
archibald-cli transaction list mon-projet.archibald     # transactions à relire
archibald-cli --help                                    # toutes les commandes
```

## Travailler en équipe

Seul, un projet tient dans un fichier `.archibald`. Pour y travailler à plusieurs, placez-le sur
un serveur PostgreSQL que tout le monde peut joindre :

1. Créez une base vide sur le serveur, et un compte pour chaque personne.
2. Une personne clique sur **Base distante…** sur l'écran d'accueil, choisit **Créer un projet
   dans cette base**, donne un nom au projet, remplit le serveur, le port, la base, l'utilisateur
   et le mot de passe, puis clique sur **Créer le projet**.
3. Les autres cliquent sur **Base distante…**, choisissent **Ouvrir le projet de cette base**,
   saisissent les mêmes informations avec leur propre compte, puis cliquent sur **Se connecter**.

Ensuite, travaillez comme d'habitude : les changements des autres arrivent d'eux-mêmes, et
**⋯ › Historique…** montre qui a fait quoi.

- Le mot de passe n'est jamais enregistré : l'application le demande à chaque ouverture.
- Gardez **Connexion chiffrée (TLS)** cochée, comme au départ, dès que la base est jointe par
  Internet.
- Quiconque peut se connecter à la base peut modifier le projet : les accès se gèrent avec les
  comptes PostgreSQL.
- L'outil en ligne de commande et le serveur pour les IA prennent une adresse comme
  `postgres://lea@db.example.com/musique` et lisent le mot de passe dans la variable
  d'environnement `ARCHIBALD_PGPASSWORD`.

Partager un fichier `.archibald` par un dossier synchronisé (Dropbox, OneDrive…) pour le modifier
à plusieurs en même temps n'est pas sûr : utilisez pour cela une base partagée.

## Compiler soi-même

Il faut [Rust](https://rustup.rs) (stable). Sous Linux, installez aussi les paquets listés dans
[CONTRIBUTING.md](CONTRIBUTING.md#compiler).

```sh
git clone https://github.com/Gretsok/ArchiBald.git
cd ArchiBald
cargo run --release -p archibald-app
```

## Contribuer

Signalements et idées sont les bienvenus dans les
[issues](https://github.com/Gretsok/ArchiBald/issues), en français ou en anglais. Pour modifier le
code, lisez [CONTRIBUTING.md](CONTRIBUTING.md). Pour signaler une faille de sécurité, voyez
[SECURITY.md](SECURITY.md).

## Licence

ArchiBald est distribué sous [licence MIT](LICENSE). Les polices fournies, Inter, Plus Jakarta
Sans et IBM Plex Mono, sont sous SIL Open Font License 1.1
(voir `crates/archibald-canvas/assets/fonts/`).
