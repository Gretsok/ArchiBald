# Suivi d'ArchiBald

Légende : `[ ]` à faire · `[~]` en cours · `[x]` fait et vérifié

## 0 · Socle
- [x] Workspace, profils, lints
- [x] Modèle de données, requêtes, contrats entre crates
- [x] i18n : mécanisme et test de parité des langues
- [x] Thème clair / foncé, contrastes AA testés

## 1 · Modules (en parallèle, un agent par ligne)
- [x] **A** `core` : commandes, annulation, dépendances automatiques, diagnostics
- [x] **B** `store` : SQLite, PostgreSQL, migrations, révision
- [x] **C** `export` + `cli` : Markdown, JSON, ligne de commande
- [x] **D** `canvas` : graphe nodal, clavier, accessibilité, performance
- [x] **E** `app` : écrans, inspecteur, recherche, réglages, fil de persistance
- [x] **F** CI GitHub Actions, README
- [x] **G** `mcp` : serveur MCP pour qu'une IA lise et modifie le projet

## 1 bis · Transactions façon Git
- [x] **H** `core` : fusion à trois voies, effet net d'une suite de changements
- [x] **I** `store` : historique signé, transactions isolées, application atomique
- [x] **J** `mcp` : l'IA travaille dans sa propre transaction
- [x] **K** `cli` : lister, montrer, appliquer, abandonner, historique
- [x] **L** `app` : revue d'une transaction, conflits, historique, annulation d'un commit

## 1 ter · Revue de sécurité (17 décembre)
- [x] Commande « Connecter une IA » : plus d’exécution par le nom du fichier (`app`)
- [x] Projets piégés : cycles, profondeur, positions infinies, schéma SQLite hostile (`core`, `store`)
- [x] Textes du projet présentés à l’IA comme des données, part de l’IA toujours visible (`mcp`, `app`, `cli`)
- [x] Lecture seule réelle, TLS exigé par défaut (`store`)
- [x] Publication : actions épinglées, droits séparés, sommes SHA-256, contrôle des dépendances en CI

## 2 · Intégration
- [x] Tous les tests (519, PostgreSQL compris), clippy et fmt passent sur l'ensemble
- [x] Parcours vérifié : vraie fenêtre (vue d'ensemble, menu des versions, clair, français) ; clair/foncé × français/anglais par les captures de référence, regardées
- [x] Arbre d'accessibilité réel (UI Automation) contrôlé : chaque élément nommé ; champs répétés distingués (« Nom du champ Couche », « Passage de total »)
- [x] Une IA travaille sur un projet ouvert : sa transaction apparaît aussitôt dans l'application (bandeau, compteur) ; application, annulation et conflit vérifiés avec les vrais binaires
- [x] Store PostgreSQL exécuté contre un vrai serveur (PostgreSQL 17) : suite complète, CLI et serveur MCP de bout en bout, messages d’erreur du serveur lisibles
- [x] Performance mesurée : 1 000 nœuds visibles, 3 ms par image, 15 ms en glissant un nœud vu de loin (à améliorer : cache par groupe de flèches)
- [x] Relecture critique de core, store, export, cli, mcp et corrections
- [x] Relecture critique de canvas et corrections
- [x] Relecture critique de app et corrections
- [x] Texte des dépendances sur deux lignes quand il ne tient pas sur une
- [x] Export, relecture et historique calculés hors du fil d'interface (pire image < 50 ms sur 2 000 systèmes)
- [ ] Non vérifiable ici : vrai lecteur d'écran (Narrateur, NVDA), vrai client Claude sur le serveur MCP
- [ ] Plus tard : choisir un conflit dans la relecture refait la fusion dans le fil d'interface (non mesuré)

## 3 · Direction artistique « Atelier clair » (18 décembre)
- [x] Trois directions maquettées et animées (Plan de nuit, Atelier clair, Maquette) ; choisie par l'utilisateur : Atelier clair
- [x] Thème : palettes claire et sombre (contrastes AA vérifiés), rayons, ombres douces, courbes de mouvement communes
- [x] Graphe : cartes à ombre douce, sélection soulevée en ressort, coudes arrondis, libellés en pastilles, trame fine, apparition en cascade, pointillé qui avance sur les ajouts ; allégé selon le zoom (1 000 nœuds : < 4,3 ms par image, 19,7 ms en glissant de loin)
- [x] Interface : composants communs animés, logo, accueil en carte, barre d'état, inspecteur, toutes les fenêtres, notification en pilule ; réglage « Animations : activées / réduites »
- [x] Graphe recadré quand sa place change avant qu'on y touche (bandeau, panneau) ; captures stables sur machine chargée (horloge des tests figée, attente des calculs de fond, tolérance d'anticrénelage)
- [x] 547 tests, clippy et fmt ; captures regardées en clair et en sombre ; vraie fenêtre vérifiée
- [x] Polices de la maquette, téléchargées depuis leurs dépôts officiels (empreintes vérifiées, OFL 1.1) : Inter variable (graisses 400, 500, 600) pour le texte, Plus Jakarta Sans Bold pour les titres ; IBM Plex Mono gardée pour les types

## 4 · Publication sur GitHub (18 décembre)
- [x] Commits signés de l'adresse noreply de GitHub (choix de l'utilisateur)
- [x] `cargo xtask` : numéro de version, journaux anglais et français, notes de version (testé)
- [x] Branches `main` (versions publiées) et `develop` (prochaine version), règles décrites dans CONTRIBUTING.md
- [x] README anglais et français orientés utilisateurs ; images générées par l'application (`tests/readme.rs`)
- [x] Modèles d'issues et de pull request, Dependabot, SECURITY.md, skill `archibald-publier-version`
- [x] Dépôt public créé ; `develop` et `main` protégées (pull request, contrôles exigés, pas de force-push)
- [x] CI verte sur GitHub (Linux et Windows avec captures, macOS compilé, PostgreSQL, cargo-deny) ; contrôle « Notes de version » essayé sur une vraie pull request (refus sans note, accord avec l'étiquette)
- [x] Version 0.1.0 publiée : trois archives et `SHA256SUMS`, liens du README valides, archive Windows téléchargée, somme vérifiée, application lancée
- [x] `InitialPrompt.txt` retiré ; skill `archibald-flux-de-travail` pour les prochaines sessions

## 5 · Lanceur et versions (conception : `docs/lanceur-et-versions.md`)
- [x] Conception décidée avec l'utilisateur (19 décembre)
- [x] **1** `store` : table `archibald_meta` figée, `FORMAT`, mise à jour sur demande et sauvegarde, format relu à la synchronisation et à l'écriture, droits du responsable (`member_grants`), `may_upgrade`
- [x] **2** `archibald-versions` : choix de version, propositions (correctifs, mineures hors projet figé), liste GitHub des deux familles, téléchargement vérifié par `SHA256SUMS` (essayé sur la vraie 0.1.0), installation atomique, manifeste `version.toml`
- [~] **3** `archibald-launcher` (version 0.1.0) : `archibald`, `archibald-cli`, `archibald-mcp` ; `exec` ou enfant ; gestion des versions ; premier démarrage ; mise à jour de lui-même. Essayé pour de vrai : CLI et serveur MCP (stdio) au travers du lanceur, projet figé refusé, `+X.Y.Z`. Reste à voir : la boîte de dialogue de l'application, l'installation et la mise à jour du lanceur depuis une vraie version publiée (étape 6)
- [x] **4** `app` : fenêtre de mise à jour (copie, lecture seule), lecture seule quand une version plus récente a migré (modifications perdues comptées, relance par le lanceur), proposition de figer au responsable d'une base d'équipe, recherche quotidienne et annonce en pied d'accueil, Réglages → Versions d'ArchiBald (installer, retirer, par défaut, recherche), « Connecter une IA » par le lanceur, erreurs de `archibald-versions` traduites (application et lanceur). Reste à voir en vrai : la fenêtre démarrée par un vrai lanceur, installation par le réseau
- [x] **5** `cli` : `grants <rôle>` (droits d'un membre sur PostgreSQL), `pin` (voir, figer, défiger ; responsable seulement), `upgrade --backup <fichier> | --no-backup` (mise à jour du format, copie à l'ancien format) ; la gestion des versions installées est dans `archibald-launcher`
- [~] **6** `xtask` et publication : `cargo xtask <commande> [launcher]` (numéro, journaux et tags du lanceur à part), `bump patch` refusé si le format a changé (`[workspace.metadata.archibald] format`), `cargo xtask manifest` (`version.toml` des archives, `min_launcher`), workflow « Publication » à deux familles (`v…` jamais « Latest », `launcher-v…` « Latest », sommes séparées), règles des branches, README, `archibald-launcher install-file`, refus d'une version qui demande un lanceur plus récent. Essai à blanc réussi (les six archives ; sous Windows, le lanceur de la CI installe l'application de la CI, CLI et serveur MCP au travers de lui). Reste : l'installation par le réseau et la mise à jour du lanceur depuis les vraies versions publiées

## 6 · Retours de décembre : genres de nœuds (issues #16 à #27)
- [x] Maquette Claude Design de tous les nœuds avant le code
- [x] `core` : genres, renvois, entrées et sorties, collections, commentaires, liens de contexte
- [x] `store` : format 5, SQLite et PostgreSQL
- [x] `export`, `cli`, `mcp` : tout le nouveau modèle ; consignes à l'IA (nœud le plus spécifique, langage précis et léger)
- [x] `canvas` : une apparence par genre, clair et sombre, de près et de loin
- [x] `app` : inspecteur, points d'entrée (Ctrl+Maj+E), rafraîchir (F5), renvois
- [x] Essai avec les vrais exécutables : une IA crée tous les genres par le serveur MCP, transaction appliquée, exportée, annulée (export identique à l'état de départ) ; vraie fenêtre regardée
- [x] README : textes et images refaits dans les deux langues, avec une image des nouveaux nœuds
- [ ] Non vérifié ici : format 5 sur un vrai serveur PostgreSQL (la CI le fait)

## 7 · Points de sortie (issues #29 à #32)
- [x] Maquette Claude Design, claire et sombre, avant le code
- [x] `core` : appel HTTP, fichier, message, notification ; destination ; diagnostics
- [x] `store` : format 6 (un projet au format 5 garde ses genres)
- [x] `canvas` : silhouette à encoche, de près et de loin
- [x] `app` : inspecteur, fenêtre « Entrées et sorties » (Ctrl+Maj+E)
- [x] `export`, `cli`, `mcp` : section « Points de sortie », création par une IA
- [x] Consigne aux IA : recenser toutes les entrées et sorties nécessaires, à la conception comme au codage
- [x] Essai avec les vrais exécutables : création par le serveur MCP, application, export, annulation, vraie fenêtre ; images du README
- [ ] Non vérifié ici : format 6 sur un vrai serveur PostgreSQL (la CI le fait)

## 8 · Sensations : sons et effets (issues #34 à #37)
- [x] Maquette à essayer et à écouter, avant le code
- [x] `archibald-sound` : synthèse, trois timbres, sortie audio dans un fil dédié
- [x] `canvas` : soulever, poser, créer, relier, supprimer ; ondes, éclats, trame, voisins
- [x] `app` : un son par geste, réglages, Ctrl+Maj+M
- [x] Fluidité mesurée sur 1000 nœuds : pas de ralentissement net
- [ ] À juger à l'oreille par l'utilisateur ; sorties audio de macOS et Linux non essayées

## 9 · L'IA en direct (issues #38 à #40)
- [x] `core::story` : une différence racontée étape par étape, sûre à chaque étape (tests aléatoires)
- [x] Barre de lecture : pause, vitesse, liste, Passer ; la vue suit d'un graphe à l'autre
- [x] Suivi automatique de l'IA (demande de l'utilisateur), quand il n'a rien en cours ; débrayable
- [x] Essayé dans la vraie fenêtre, avec une IA simulée par le serveur MCP
- [ ] Non essayé : vrai client Claude, projet PostgreSQL partagé
- [x] `open_app` : l'IA ouvre l'application avant d'écrire ; rappel une fois par transaction quand personne ne regarde

## 10 · Retours du 29 décembre
- [x] MCP : consignes sous la limite de Claude Code, `get_guide` (définition de chaque nœud, exemple), remarques sur ce que l'IA vient d'écrire ; essais avant et après avec de petits modèles
- [x] MCP : les étapes se placent de gauche à droite dans l'ordre où elles se déroulent (`after`)
- [x] Journal de l'application, fenêtre après un plantage ; essayé avec un vrai plantage
- [~] Écran blanc : **non reproduit** (deux moteurs, avec et sans focus, une IA qui écrit). Carte économe, image refusée redemandée, images perdues notées dans le journal : à confirmer par l'utilisateur
- [x] Mémoire et cas limites sur de très gros projets
- [x] Interfaces et traits : graphe, inspecteur, export, MCP (format des données 7)
- [x] Fenêtre « Modèles de données » (Ctrl+Maj+D) : liste par système, filtre, contenu à côté
- [x] Dépendances reliées aux actions, attributs et méthodes : à la main (`linked`, enregistré) et d'office (`uses_behind`, calculé)

## Décisions
| Sujet | Choix | Raison |
|---|---|---|
| Interface | egui / eframe (wgpu) | Natif, rapide, AccessKit intégré, testable sans fenêtre |
| Base distante | PostgreSQL | La plus courante ; la couche SQL permet d'en ajouter d'autres |
| Métadonnées | Héritées par tous les descendants, cumulées | « La liste est définie par les systèmes parents » |
| « Type de référence » | Copie / Référence / Non spécifié | Confirmé par l’utilisateur |
| Dépendance liée à un type | Créée automatiquement | « le système doit avoir la dépendance » |
| Accès des IA | Serveur MCP local (stdio), mêmes commandes que l'interface | Standard compris par Claude et d'autres ; mêmes règles, même synchronisation |
| Transactions | L'IA écrit dans la sienne, l'utilisateur relit et applique | Rien n'entre dans le projet sans accord ; `--allow-apply` pour déléguer |
| Dépôt | Public, `develop` par défaut, `main` = versions publiées | Choix de l'utilisateur ; notes de version propres à chaque fusion dans `main` |
| Notes de version | Deux journaux (anglais, français) tenus à chaque pull request | Choix de l'utilisateur : README et notes dans les deux langues |
| Identité visuelle | « Atelier clair » : cartes blanches, ombres douces, accent vermillon, focus bleu, ressorts courts | Choisie par l'utilisateur parmi trois maquettes |
| Conflits entre postes | Dernier écrit gagne, par champ | Pas d'édition simultanée du même champ attendue |
| Couper (Ctrl+X) | Les éléments attendent, estompés, et se déplacent au collage avec leurs liens ; un second collage copie | Choix de l'utilisateur ; Échap annule |
| Versions côte à côte | Un lanceur choisit la version de chaque projet (façon rustup) | Un projet d'équipe peut figer sa version ; « nouvelle installation pour une majeure » devient inutile |
| Correctifs | Jamais de changement de schéma ni de sens des données | Toujours sûrs à proposer, même sur un projet figé |
| Migration d'un projet | Toujours demandée, avec copie possible | Choix de l'utilisateur |
| Droits sur un projet partagé | Ceux de PostgreSQL : le propriétaire du schéma migre et fige | L'application seule ne peut rien interdire |
| Dépôt du lanceur | Crate du même workspace, publiée à part (`launcher-v…`, marquée « Latest ») | Même code et même CI ; on télécharge le lanceur, qui installe l'application (façon Unity Hub) |
