# Journal des modifications

Tout ce qui change pour les utilisateurs d'ArchiBald, du plus récent au plus ancien. Le format suit
[Keep a Changelog](https://keepachangelog.com/fr/1.1.0/) et les numéros de version suivent le
[versionnage sémantique](https://semver.org/lang/fr/). Version anglaise : [CHANGELOG.md](CHANGELOG.md).

## [Non publié]

### Ajouts

- **ArchiBald garde un journal, et vous prévient après un plantage.** Au lancement suivant, une
  fenêtre dit ce qui s'est passé, montre le journal et propose de signaler le problème sur GitHub
  avec la version et l'endroit déjà remplis. Rien n'est envoyé sans vous, et le journal reste sur
  votre ordinateur. « Journaux de l'application », dans le menu « … », ouvre leur dossier.
- **Tous vos modèles de données dans une fenêtre.** Ctrl+Maj+D, ou le bouton « { } » de la barre du
  haut, liste les classes, structures, énumérations, interfaces et traits du projet, rangés par
  système. On y cherche par nom, par attribut ou par genre, et on lit à côté ce que contient chacun
  et qui l'utilise.
- **Interfaces et traits.** Ajoutez-en comme une classe, puis dites dans « Implémente » quelles classes
  les suivent. Une flèche en pointillé le montre sur le graphe, et l'export le précise à l'IA.
- **Une dépendance peut citer ce qu'elle met en jeu.** Dans ses détails, reliez-la aux actions,
  attributs et méthodes concernés. ArchiBald y montre aussi ceux qu'il trouve lui-même dans le contenu
  des deux systèmes.

### Changements

- **Les projets enregistrés changent de format** pour accueillir ces nouveautés. ArchiBald vous le
  demande à l'ouverture et peut garder une copie. Une version plus ancienne n'ouvrira plus un projet
  converti.
- **L'IA décrit mieux ce que fait votre projet.** Elle sait maintenant ce que représente chaque
  genre de nœud. Ce que fait un système devient des actions, avec des entrées et des sorties typées
  par vos structures de données, au lieu d'un texte sur les dépendances. ArchiBald relit son travail
  et lui signale ce qui manque.
- **L'IA ouvre ArchiBald dès qu'elle s'en sert**, même pour seulement lire votre projet, et plus
  seulement avant sa première modification.
- **Les actions créées par une IA se lisent de gauche à droite**, dans l'ordre où elles se déroulent.
- **ArchiBald dessine avec la carte graphique la plus économe.** Sur un portable qui en a deux, il
  réveillait la plus puissante pour rien et prenait plus de mémoire.

### Corrections

- **Une image que le système refuse d'afficher est redemandée aussitôt.** La fenêtre pouvait garder une
  image vide ou ancienne jusqu'au prochain mouvement, surtout quand elle n'était pas au premier plan.
- **Une IA peut de nouveau modifier un très gros projet.** Au-delà d'environ 25 000 nœuds, ouvrir
  une transaction échouait. Les transactions prennent aussi beaucoup moins de place dans le fichier.
- **Un gros projet prend environ deux fois moins de mémoire**, surtout pendant qu'une IA y travaille.
- **L'IA se repère dans un très gros projet.** Elle recevait tout d'un coup, bien plus qu'elle ne peut
  lire. ArchiBald lui en montre maintenant une vue qui tient, et lui dit où regarder ensuite.
- **Un nom en arabe, en chinois ou en emojis ne déborde plus de sa carte** quand aucune police
  installée ne sait le dessiner.
- **Dans une petite fenêtre, les boutons de « Exporter pour l'IA » restent visibles.**
- **Dans une petite fenêtre agrandie, « Nouveau système » ne sort plus de l'écran.** Les boutons qui
  n'ont plus la place sont dans le menu « … ».
- **`archibald-cli` accepte le début d'un identifiant de commit ou de transaction**, comme Git. Il ne
  reconnaissait que la fin de celui qu'il affiche.
- **L'IA lit toutes ses consignes.** Claude Code en coupait la fin, dont la partie sur les
  transactions et l'ouverture de l'application.
- **ArchiBald démarre sur un Windows tout neuf.** Il réclamait un composant de Microsoft,
  `VCRUNTIME140.dll`, que d'autres programmes installent souvent, mais pas Windows lui-même.
- **Sur un projet PostgreSQL, une coupure entre deux actions ne fait plus échouer la suivante.**
  ArchiBald se reconnecte et continue. Il pouvait signaler une erreur de connexion, à vous comme à
  l'IA, alors que le serveur répondait déjà de nouveau.

## [0.4.0] - 2026-12-27

### Ajouts

- **L'IA ouvre ArchiBald pour que vous la voyiez travailler.** Avant sa première modification, elle
  ouvre votre projet dans l'application s'il ne l'est pas déjà, et vous suivez ses changements en
  direct au lieu de les découvrir à la fin. Dites-lui de ne pas le faire si vous préférez : elle ne
  rouvre pas une fenêtre que vous avez fermée.
- **ArchiBald s'ouvre directement sur un projet PostgreSQL** quand on lui donne l'adresse de la base
  au démarrage, comme il le faisait pour un fichier.
- **Sur Mac, un double-clic sur un projet l'ouvre dans ArchiBald**, même si l'application tourne
  déjà : votre projet en cours est enregistré, puis remplacé. Il faut pour cela le lanceur 0.3.0,
  à télécharger à nouveau : la mise à jour automatique du lanceur ne suffit pas.

### Corrections

- **Sur Mac, la fenêtre ouverte par l'IA est reconnue comme ArchiBald**, avec son nom dans la barre
  des menus et dans le Dock. Elle apparaissait comme un programme sans nom.
- **Les étapes d'installation sur Mac marchent avec les versions récentes.** Depuis macOS 15, un clic
  droit sur l'application ne passe plus le premier refus : le README passe par les Réglages Système.
- **L'IA sait qu'elle peut présenter votre projet.** ArchiBald lui disait qu'elle pouvait seulement
  le renommer, et le début des specs restait vide. Il lui demande maintenant d'écrire à quoi sert le
  projet, avec au besoin un commentaire et des liens.
- **L'outil en ligne de commande affiche les dates à votre heure**, dans l'historique et la liste des
  transactions. Elles étaient en temps universel (UTC), sans le dire. Si votre fuseau horaire est
  introuvable, elles restent en UTC et la mention « UTC » les suit.

## [0.3.0] - 2026-12-22

### Ajouts

- **De nouveaux genres de nœuds, reconnaissables au premier coup d'œil.** En plus des systèmes :
  l'**application** (un tout qui tourne en un seul exécutable), le **système externe** (un service
  hors du projet), l'**action** (ce qu'un système sait faire), la **tâche** (prévue, répétée) et
  l'**endpoint HTTP**. Ils se créent depuis le menu du graphe, la touche N ou la barre du haut ;
  l'inspecteur change le genre d'un nœud existant.
- **Des actions dans les systèmes.** Une action a son entrée et sa sortie, en valeurs typées, en
  texte libre ou les deux, et peut avoir ses dépendances. La carte d'un système liste ses premières
  actions.
- **Dire ce qui sort du programme.** Quatre points de sortie s'ajoutent : l'**appel HTTP** (méthode,
  adresse, ce qui est envoyé, la réponse), le **fichier** écrit, le **message** publié pour un autre
  programme (file, événement, webhook) et la **notification** à quelqu'un (e-mail, SMS, push). Leur
  bord gauche en encoche les distingue des points d'entrée, qui pointent vers la droite.
- **Un plan qui répond sous la main.** Un bloc jaillit quand on le crée, se soulève quand on
  l'attrape et se pose avec un « toc » : petit rebond, onde, trame qui s'éclaire, voisins qui
  frémissent. Les flèches se tracent, les blocs supprimés se rétractent. Le menu
  « Effets du graphe » propose aucun, légers ou généreux ; les animations réduites les coupent tous.
- **Des sons discrets pour chaque geste** : créer, déplacer, relier, supprimer, annuler, appliquer
  une transaction, et de petits clics pour les boutons, les cases et les champs. Ils changent selon
  le genre de bloc et varient quand vous répétez une action. ArchiBald demande s'il faut les garder à
  l'ouverture de votre premier projet. Le menu « Sons » règle le volume et le timbre (doux, bois,
  bulle ou verre), et Ctrl+Maj+M coupe ou remet le son. Taper du texte reste silencieux.
- **Voir l'IA composer le projet en direct.** Dès qu'une IA se met à écrire, ArchiBald la suit : le
  graphe se construit bloc par bloc sous vos yeux, et la vue passe d'un système à l'autre avec elle.
  Une barre montre ce qui arrive et où l'on en est : pause (Ctrl+Maj+L), vitesse de ×½ à ×4, liste
  des changements, et « Passer » (Ctrl+Maj+R) pour aller droit au résultat. Les changements d'un
  collègue se rejouent de la même façon. ArchiBald attend que vous ayez fini votre geste ou votre
  saisie, et ne vous sort jamais de votre propre transaction. Tout se règle dans le menu
  « Changements en direct ».
- **Toutes les entrées et les sorties au même endroit.** Ctrl+Maj+E montre les tâches, les endpoints
  HTTP et les points de sortie du projet, rangés par application et par système. Filtrez par sens,
  par nom, par adresse ou par fichier, puis Entrée vous mène au nœud.
- **Renvoyer à un système d'un autre graphe.** « Nouveau renvoi… » pose un nœud qui désigne un
  système décrit ailleurs, sans le recopier. Un double-clic y mène ; « Voir les références », dans
  le menu du système visé, liste tous ses renvois.
- **Structures et énumérations**, à côté des classes. Comme une classe, elles peuvent être
  marquées exhaustives ou laissées à compléter par l'IA.
- **Tableaux et dictionnaires.** Un type peut s'écrire `List<Commande>` ou `Map<String, Prix>`,
  imbriqué au besoin. La dépendance vers le système de la classe s'ajoute aussi toute seule.
- **Des commentaires partout.** Chaque nœud, attribut, méthode, paramètre, retour, entrée et sortie
  accepte des notes libres, transmises à l'IA avec les specs.
- **Des liens de contexte sur chaque nœud** : pages web et, pour un projet enregistré dans un
  fichier, chemins de fichiers relatifs à son dossier.
- **Rafraîchir à la demande.** Le bouton « Rafraîchir » ou F5 relit tout de suite le projet quand
  vous savez qu'un collègue vient de le modifier.
- **Les IA connaissent ces nouveautés.** Par le serveur MCP, elles lisent et créent tous ces nœuds,
  avec la consigne de choisir toujours le plus précis et d'écrire des textes exacts et faciles à
  lire. Elles recensent toutes les entrées et les sorties nécessaires, même celles que vous n'avez
  pas citées, et vous disent ce qu'elles ont supposé.
- **Choisir ce que fait la molette de la souris.** Sur Mac, une souris à défilement fluide (Magic
  Mouse, souris Logitech) passe pour un pavé tactile : sa molette déplaçait le graphe au lieu de
  zoomer. « Réglages > Molette de la souris » la règle sur « Zoome », « Déplace le graphe » ou
  « Automatique », comme avant. Maj déplace toujours, pincer zoome toujours.

### Changements

- **Le format des projets change.** Ouvrir un projet d'une version précédente propose de le mettre
  à jour, en gardant une copie si vous voulez. Sur PostgreSQL, le responsable doit ensuite redonner
  leurs droits aux membres avec `archibald-cli grants <rôle>`.
- **Les exports décrivent tous les nouveaux nœuds**, avec les sections « Points d'entrée » et
  « Points de sortie ». Le JSON passe en version 2 : les champs de la version 1 gardent leur nom et leur sens.

### Sécurité

- **Les liens de contexte n'ouvrent plus n'importe quoi.** Seuls s'ouvrent les pages web, les
  adresses de courriel et les fichiers ; une adresse qui pourrait lancer un programme est refusée,
  et l'inspecteur dit pourquoi. Un lien vers un fichier de votre machine ou hors du dossier du
  projet s'ouvre toujours, mais avec un avertissement qui montre sa vraie cible.
- **Les versions sont désormais signées.** « Versions d'ArchiBald » contrôle qu'une version vient
  bien du projet avant de l'installer. Les fichiers des versions déjà
  publiées ne peuvent plus être remplacés sans que cela se voie.

## [0.2.0] - 2026-12-19

### Ajouts

- **Un projet n'est mis à jour que si vous le décidez.** Ouvrir un projet enregistré par une
  version plus ancienne demande d'abord : le mettre à jour, en gardant si vous voulez une copie à
  l'ancien format, ou seulement le lire. Un projet ainsi lu peut être mis à jour plus tard depuis
  le bandeau en haut de la fenêtre.
- **Lecture seule quand une version plus récente prend la main.** Si un membre de l'équipe met à
  jour un projet partagé avec une version plus récente d'ArchiBald, votre fenêtre passe en lecture
  seule au lieu d'échouer à enregistrer, et indique combien de modifications n'ont pas pu être
  gardées.
- **Proposition de figer un projet partagé.** La première fois que son responsable ouvre un projet
  PostgreSQL, l'application propose de le figer sur la version utilisée, pour que toute l'équipe y
  reste.
- **Les nouvelles versions, annoncées discrètement.** Démarré par le lanceur, ArchiBald cherche une
  nouvelle version une fois par jour et la propose en bas de l'accueil ; elle s'installe en fond.
  « Réglages > Versions d'ArchiBald… » liste les versions installées et publiées, les installe ou
  les retire, choisit celle par défaut et coupe la recherche quotidienne. « Connecter une IA »
  confie désormais à l'IA le serveur du lanceur, qui choisit la bonne version pour chaque projet.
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
- **ArchiBald s'installe désormais avec son lanceur.** Téléchargez une fois `ArchiBald-Launcher-…`
  pour votre système : il installe cette version et les suivantes, et ouvre chaque projet avec la
  version qui lui convient. Les archives `ArchiBald-…` sont les versions qu'installe le lanceur.
- **Des noms plus clairs pour les métadonnées dans l'inspecteur.** Un système affiche désormais
  « Métadonnées héritées » (avec le système d'où vient chacune), « Métadonnées propres » et
  « Métadonnées transmises au contenu », qui remplace « Champs définis ici » et précise que chaque
  système contenu devra les renseigner.
- **Les projets mis à jour par cette version ne s'ouvrent plus dans la 0.1.0.** La mise à jour
  n'est faite que si vous l'acceptez, et peut garder une copie que la 0.1.0 ouvre toujours.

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

[Non publié]: https://github.com/Gretsok/ArchiBald/compare/v0.4.0...HEAD
[0.4.0]: https://github.com/Gretsok/ArchiBald/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Gretsok/ArchiBald/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Gretsok/ArchiBald/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/Gretsok/ArchiBald/releases/tag/v0.1.0
