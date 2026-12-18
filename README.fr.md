<h1 align="center">ArchiBald</h1>

<p align="center">
  <strong>Dessinez l'architecture de votre projet. Confiez-la à votre IA.</strong>
</p>

<p align="center">
  <a href="https://github.com/Gretsok/ArchiBald/releases/latest"><img alt="Dernière version" src="https://img.shields.io/github/v/release/Gretsok/ArchiBald?label=version&color=f26b3a"></a>
  <a href="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/Gretsok/ArchiBald/actions/workflows/ci.yml/badge.svg?branch=develop"></a>
  <a href="LICENSE"><img alt="Licence MIT" src="https://img.shields.io/badge/licence-MIT-blue"></a>
</p>

<p align="center">
  <a href="#installation">Télécharger</a> ·
  <a href="#premiers-pas">Premiers pas</a> ·
  <a href="#connecter-un-assistant-ia">Connecter une IA</a> ·
  <a href="CHANGELOG.fr.md">Nouveautés</a> ·
  <a href="README.md">English</a>
</p>

![La fenêtre d'ArchiBald : les systèmes d'un service de streaming musical reliés par leurs dépendances, l'inspecteur ouvert sur le système Lecture](docs/images/fr/overview.png)

ArchiBald est une application de bureau pour esquisser l'architecture d'un logiciel sous forme de
graphe : les systèmes qui le composent, la responsabilité de chacun, qui dépend de qui, et les
classes qu'ils contiennent. De ce graphe, il tire des specs précises, prêtes à confier à un
assistant de code.

Il ne lit pas votre code. Il fixe vos **intentions**, la direction que doit prendre le code, pour
que vous et votre IA soyez d'accord avant la première ligne.

Windows, macOS et Linux · français et anglais · libre et gratuit.

## Ce que vous pouvez faire

### Esquisser vos systèmes à toutes les profondeurs

Un système peut en contenir d'autres. Donnez à chacun sa responsabilité, reliez-le aux systèmes
dont il a besoin, et dites pourquoi. Ouvrez un système pour travailler à l'intérieur. Les champs
définis une fois (couche, équipe, criticité…) se remplissent dans tout ce qu'il contient.

### Décrire les classes qui comptent

![Dans le système Lecture, en thème sombre : les classes Lecteur, FileDAttente et Telechargement avec leurs attributs et méthodes](docs/images/fr/classes.png)

Attributs, méthodes, paramètres et types de retour. Donnez à un attribut le type d'une classe
d'un autre système : ArchiBald ajoute la dépendance qui manquait. Cochez « Liste exhaustive »
quand rien d'autre ne doit être ajouté.

### Laisser une IA proposer, et garder la main

![Relecture d'une transaction proposée par Claude : un système Podcasts, une classe, deux dépendances et une description complétée](docs/images/fr/review.png)

Les assistants IA se connectent par le serveur MCP fourni. Ils lisent le projet et travaillent
dans leur propre **transaction**, une copie isolée, comme une branche Git. Vous voyez ce qu'ils
ont changé, élément par élément, puis vous l'appliquez ou l'abandonnez. Chaque changement, le
vôtre ou le leur, entre dans un historique où l'on peut annuler un commit précis.

### Confier des specs précises à votre assistant

![La fenêtre « Exporter pour l'IA » avec les specs Markdown générées](docs/images/fr/export.png)

Exportez tout le projet ou un seul système, en Markdown ou en JSON, en français ou en anglais.
Copiez-le dans une conversation ou enregistrez-le à côté de votre code. ArchiBald signale aussi ce
qui manque (une description vide, un cycle de dépendances, un champ obligatoire non rempli) sans
jamais vous bloquer.

### Et aussi

- **Thèmes clair et sombre**, taille de l'interface réglable, animations que l'on peut réduire.
- **Le clavier d'abord** : tout se fait sans souris. <kbd>F1</kbd> affiche les raccourcis.
- **Lecteurs d'écran** : chaque commande a un nom accessible.
- **Un fichier par projet** (SQLite), ou une base **PostgreSQL** à partager en équipe.
- **Un outil en ligne de commande** pour exporter, contrôler et relire sans ouvrir l'application.

## Installation

Téléchargez l'archive de votre système depuis la
[dernière version](https://github.com/Gretsok/ArchiBald/releases/latest) :

| Système | Téléchargement |
|---|---|
| Windows 10 et 11 (64 bits) | [ArchiBald-windows-x86_64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-windows-x86_64.zip) |
| macOS 11 ou plus récent (puce Apple) | [ArchiBald-macos-arm64.zip](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-macos-arm64.zip) |
| Linux (64 bits) | [ArchiBald-linux-x86_64.tar.gz](https://github.com/Gretsok/ArchiBald/releases/latest/download/ArchiBald-linux-x86_64.tar.gz) |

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

Chaque archive contient aussi `archibald-cli` et `archibald-mcp`, l'outil en ligne de commande et
le serveur pour les IA. Le fichier `SHA256SUMS`, joint à chaque version, permet de vérifier ce que
vous avez téléchargé.

## Premiers pas

1. Cliquez sur **Nouveau projet**, donnez-lui un nom et choisissez où l'enregistrer.
2. Ajoutez des systèmes avec **Nouveau système** (<kbd>Ctrl</kbd>+<kbd>N</kbd>) et décrivez la
   responsabilité de chacun.
3. Sélectionnez un système et appuyez sur <kbd>D</kbd> pour le relier à un système dont il
   dépend, puis dites pourquoi dans le panneau de droite.
4. <kbd>Entrée</kbd> ouvre un système ; ajoutez-y des classes avec **Nouvelle classe**
   (<kbd>Ctrl</kbd>+<kbd>Maj</kbd>+<kbd>N</kbd>). <kbd>Retour arrière</kbd> remonte d'un niveau.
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
laisse appliquer elle-même son travail (l'historique permet toujours de l'annuler). Les options et
les limites du serveur sont décrites dans
[crates/archibald-mcp/README.md](crates/archibald-mcp/README.md).

## En ligne de commande

```sh
archibald-cli export mon-projet.archibald -o specs.md   # specs en Markdown (ou --format json)
archibald-cli check mon-projet.archibald                # ce qui manque
archibald-cli transaction list mon-projet.archibald     # transactions à relire
archibald-cli --help                                    # toutes les commandes
```

## Où vit un projet

Un projet tient dans un seul fichier `.archibald` (SQLite) que l'on peut copier, sauvegarder ou
placer dans un dossier partagé. Pour travailler à plusieurs sur le même projet, choisissez **Base
distante…** sur l'écran d'accueil et connectez-vous à PostgreSQL. L'application demande le mot de
passe sans jamais l'enregistrer ; l'outil en ligne de commande et le serveur pour les IA le lisent
dans la variable d'environnement `ARCHIBALD_PGPASSWORD`.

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
