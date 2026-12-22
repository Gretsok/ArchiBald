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
  <a href="#travailler-en-équipe">Travailler en équipe</a> ·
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

Seul, dans un simple fichier, ou **en équipe sur une base partagée** : tout le monde travaille sur
le même projet en même temps, assistants IA compris.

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
quand rien d'autre ne doit être ajouté. Les **structures**, les **énumérations** et les
collections (`List<Piste>`, `Map<Devise, Montant>`) se décrivent de la même façon.

### Dire le reste avec vos mots

Tout ne tient pas dans un schéma. Ajoutez un **commentaire** à n'importe quel nœud ou attribut,
et des **liens de contexte** vers une page web ou un fichier du projet. Votre assistant IA les
reçoit avec les specs.

### Montrer ce qui entre et ce qui sort

![Dans le service d'abonnements : à gauche, un endpoint HTTP et une tâche planifiée appellent deux actions ; à droite, ce qui en sort : un message, un appel HTTP vers Paiement, une facture en fichier et un e-mail ; en dessous, une structure et une énumération](docs/images/fr/nodes.png)

Marquez ce qui tourne en un seul exécutable comme une **application**, les services tiers comme
**systèmes externes**, et posez les **tâches** planifiées et les **endpoints HTTP** là où ils vivent.
De l'autre côté, dites ce que le programme produit : **appels HTTP**, **fichiers**, **messages** pour
d'autres programmes, **notifications** aux personnes.
<kbd>Ctrl</kbd>+<kbd>Maj</kbd>+<kbd>E</kbd> liste toutes ces entrées et sorties. Les **actions** disent ce
que chaque système sait faire, avec leur entrée et leur sortie. Chaque genre se reconnaît à sa
forme et à son icône.

Besoin d'un système décrit ailleurs ? Posez un **renvoi** : il le désigne sans le recopier, et un
double-clic y mène.

### Travailler ensemble, en direct

![Plusieurs personnes sur un même projet : l'historique montre une classe ajoutée par Malik, un système modifié par Léa et les podcasts de Claude appliqués par Camille, pendant qu'un bandeau annonce « Projet mis à jour hors de cette fenêtre »](docs/images/fr/team.png)

Placez le projet dans une base PostgreSQL partagée, et toute l'équipe l'ouvre en même temps, où
qu'elle soit. Ce que les autres changent apparaît en deux secondes environ, sans déplacer votre
vue ni interrompre ce que vous tapez ; <kbd>F5</kbd> le demande tout de suite. L'assistant IA de chacun peut s'y connecter aussi.

- **Les modifications se combinent.** Deux personnes qui changent des champs différents d'un même
  système gardent chacune leur travail. Sur le même champ, la dernière modification l'emporte, et
  la valeur précédente reste dans l'historique.
- **Rien n'est écrasé dans votre dos.** Modifiez un élément qu'un collègue vient de supprimer, et
  ArchiBald vous le dit au lieu de le faire revenir.
- **Chaque changement est signé.** L'historique montre qui a fait quoi, et tout changement peut
  être annulé, quel qu'en soit l'auteur.
- **Les gros changements peuvent attendre une relecture.** Travaillez dans une transaction, une
  copie isolée, et appliquez-la quand l'équipe est d'accord.

Voir [Travailler en équipe](#travailler-en-équipe) pour la mise en place.

### Laisser une IA proposer, et garder la main

![Relecture d'une transaction proposée par Claude : un système Podcasts, une classe, deux dépendances et une description complétée](docs/images/fr/review.png)

Les assistants IA se connectent par le serveur MCP fourni. Ils lisent le projet et travaillent
dans leur propre **transaction**, une copie isolée, comme une branche Git. Pendant qu'ils
écrivent, ArchiBald les suit : le graphe se compose bloc par bloc sous vos yeux, à la vitesse que
vous voulez, ou d'un coup avec « Passer ». Ensuite, vous voyez ce qu'ils ont changé, élément par élément, puis vous l'appliquez ou l'abandonnez. Chaque changement, le
vôtre ou le leur, entre dans un historique où l'on peut annuler un commit précis.

### Confier des specs précises à votre assistant

![La fenêtre « Exporter pour l'IA » avec les specs Markdown générées](docs/images/fr/export.png)

Exportez tout le projet ou un seul système, en Markdown ou en JSON, en français ou en anglais.
Copiez-le dans une conversation ou enregistrez-le à côté de votre code. ArchiBald signale aussi ce
qui manque (une description vide, un cycle de dépendances, un champ obligatoire non rempli) sans
jamais vous bloquer.

### Et aussi

- **Thèmes clair et sombre**, taille de l'interface réglable, animations que l'on peut réduire.
- **Agréable sous la main** : les blocs jaillissent, se soulèvent et se posent avec un « poc ». Sons
  et effets se règlent, ou se coupent d'un raccourci.
- **Le clavier d'abord** : tout se fait sans souris. <kbd>F1</kbd> affiche les raccourcis.
- **Lecteurs d'écran** : chaque commande a un nom accessible.
- **Un seul fichier par projet** quand vous travaillez seul, facile à copier et à sauvegarder.
- **Un outil en ligne de commande** pour exporter, contrôler et relire sans ouvrir l'application.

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
laisse appliquer elle-même son travail (l'historique permet toujours de l'annuler). Le serveur lui
demande de choisir toujours le genre de nœud le plus précis et d'écrire des textes faciles à lire. Les options et
les limites du serveur sont décrites dans
[crates/archibald-mcp/README.md](crates/archibald-mcp/README.md).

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
- Cochez **Connexion chiffrée (TLS)** dès que la base est jointe par Internet.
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
