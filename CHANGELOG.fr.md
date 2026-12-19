# Journal des modifications

Tout ce qui change pour les utilisateurs d'ArchiBald, du plus récent au plus ancien. Le format suit
[Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros de version suivent le
[versionnage sémantique](https://semver.org/lang/fr/). Version anglaise : [CHANGELOG.md](CHANGELOG.md).

## [Non publié]

### Ajouts

- **Figer un projet sur une version d'ArchiBald.** `archibald-cli pin mon-projet.archibald 0.3`
  garde toute l'équipe sur la même version : les versions plus récentes ne sont plus proposées à
  qui l'ouvre, les correctifs le restent. Seul le responsable du projet peut changer ce réglage.
- **Mettre un projet à jour sur demande.** Un projet enregistré par une version plus ancienne est
  désormais lu tel quel, et mis à jour seulement sur demande : `archibald-cli upgrade
  mon-projet.archibald --backup copie.archibald` garde une copie à l'ancien format, pour les
  membres restés sur l'ancienne version.
- **Droits d'équipe sur PostgreSQL.** `archibald-cli grants <rôle>` écrit les droits qui
  permettent à un membre de lire et modifier le projet sans pouvoir le mettre à jour ni le figer.
- **Des métadonnées propres.** Un système, projet compris, peut maintenant avoir ses propres
  métadonnées : des champs qu'il renseigne pour lui seul, sans les transmettre aux systèmes qu'il
  contient. Elles figurent dans l'inspecteur, sur la carte du système et dans les exports, et les
  IA peuvent aussi en créer.
- **Copier-coller d'un système à l'autre.** Sélectionnez des éléments du graphe, faites Ctrl+C (ou
  « Copier » dans leur menu), ouvrez un autre système et faites Ctrl+V (ou « Coller ici » sur le
  fond). Un système copié emporte tout ce qu'il contient : systèmes, classes, dépendances et
  métadonnées. Le collage marche aussi d'un projet à l'autre.
- **Couper pour déplacer.** Ctrl+X (ou « Couper ») estompe les éléments jusqu'au collage : ils
  partent alors là où vous collez, avec leurs liens. Échap annule.
- **Glisser des éléments dans un système.** Déposez-les sur un système du graphe, ou sur un système
  du chemin en haut de la fenêtre, pour les y ranger.

### Changements

- **« Déplacer vers… » pose les éléments à côté de ce que contient déjà la destination**, et non
  plus à la place qu'ils avaient dans leur ancien système : ils ne recouvrent plus d'autres
  éléments.

- **Des noms plus clairs pour les métadonnées dans l'inspecteur.** Un système affiche désormais
  « Métadonnées héritées » (avec le système d'où vient chacune), « Métadonnées propres » et
  « Métadonnées transmises au contenu », qui remplace « Champs définis ici » et précise que chaque
  système contenu devra les renseigner.
- **Les projets enregistrés par cette version ne s'ouvrent plus dans la 0.1.0.** Ils sont mis à
  jour automatiquement à leur première ouverture ; gardez-en une copie si vous pourriez revenir à
  la 0.1.0.

## [0.1.0] - 2026-12-18

Première version publique.

### Ajouts

- **Votre architecture en graphe.** Des systèmes dans des systèmes, les dépendances entre eux, des
  classes avec leurs attributs et leurs méthodes, sur un plan qu'on zoome et qu'on déplace. On ouvre
  un système pour travailler à l'intérieur.
- **Des métadonnées en cascade.** Un système définit des champs (couche, responsable,
  criticité…) que remplissent tous les systèmes et classes qu'il contient.
- **Des diagnostics qui informent sans bloquer.** Descriptions manquantes, cycles, classe typée
  par un système dont on ne dépend pas : ArchiBald les signale et vous laisse décider.
- **Des specs pour une IA.** Exportez tout le projet ou un seul système en Markdown ou en JSON, en
  français ou en anglais, prêt à confier à un assistant de code.
- **Les IA peuvent travailler sur votre projet.** Le serveur MCP fourni (`archibald-mcp`) permet à
  Claude et à d'autres assistants de lire le projet et de proposer des changements dans leur propre
  transaction. Vous relisez la proposition dans ArchiBald, puis l'appliquez ou l'abandonnez.
- **Un historique façon Git.** Chaque changement est un commit signé. Les transactions sont des
  copies isolées, fusionnées champ par champ, et les conflits se règlent un élément à la fois. Tout
  commit peut être annulé par un nouveau.
- **Un outil en ligne de commande.** `archibald-cli` crée, exporte, contrôle, relit et applique
  sans ouvrir l'application.
- **Stockage local ou partagé.** Chaque projet tient dans un fichier SQLite, ou dans une base
  PostgreSQL partagée par une équipe.
- **Agréable à utiliser.** Thèmes clair et sombre, français et anglais, taille de l'interface
  réglable, animations courtes que l'on peut réduire.
- **Clavier et lecteurs d'écran.** Tout se fait au clavier (F1 liste les raccourcis) et chaque
  commande a un nom accessible.

[Non publié]: https://github.com/Gretsok/ArchiBald/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/v0.1.0
