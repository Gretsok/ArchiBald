---
name: archibald-verifier-en-vrai
description: Vérifier ArchiBald en conditions réelles, au-delà des tests — vraie fenêtre en release (regardée par computer use en arrière-plan), une IA qui travaille en direct par le serveur MCP (script fourni, sans client MCP), transactions appliquées, annulées et en conflit par la CLI, et PostgreSQL réel dans Docker. À utiliser quand l'utilisateur dit « lance l'application », « essaie en vrai », « montre-moi », « teste avec une IA », « teste le serveur MCP », « teste PostgreSQL », après une fonctionnalité visible, un changement de style, de transactions, de synchronisation ou du serveur MCP, et avant d'annoncer qu'une fonctionnalité marche.
---

# Vérifier ArchiBald en vrai

Les tests prouvent la logique et les captures. Ceci prouve le reste : fenêtre réelle, IA réelle, base distante réelle.
Toujours dire ensuite ce qui a été vu, et ce qui reste non vérifiable ici : vrai lecteur d'écran, vrai client Claude,
workflows GitHub.

## Préparer
1. `cargo build --release` : produit `archibald`, `archibald-cli` et `archibald-mcp` dans `target/release/`.
2. **Copier les `.exe`** dans un dossier du scratchpad (`essai-N/`). Windows verrouille un `.exe` lancé : la
   compilation suivante échouerait à écraser celui de `target/`.
3. Projet de démonstration :
   - le créer avec `archibald-cli new demo.archibald --name "…"` (n'écrase jamais) ;
   - le remplir par une transaction MCP (voir plus bas), puis l'appliquer.
   - Ne jamais essayer sur un projet de l'utilisateur.

## La vraie fenêtre
- Lancer en arrière-plan : `./archibald.exe demo.archibald > app.log 2>&1` avec `run_in_background`. À l'arrêt, ne
  stopper **que** ce lancement, par son identifiant de tâche (`TaskStop`).
- Regarder avec computer use, en arrière-plan :
  - L'accès se demande par chemin d'exécutable (`request_access`) : la copie du scratchpad est une application à part.
  - `app_list_windows`, en attendant quelques secondes que la fenêtre existe.
  - `app_screenshot` donne l'image et le résumé de l'arbre d'accessibilité (rôles, noms, positions).
  - Finir par `app_release`.
- **Si la fenêtre est celle que l'utilisateur a au premier plan**, les clics en arrière-plan sont refusés. Lui demander
  de passer sur une autre fenêtre ; ne pas réclamer le contrôle de tout l'écran pour ça.
- egui dessine ses propres menus : pas de barre de menus Windows, `app_menu` ne sert pas. Cliquer les éléments du
  résumé (`element_index`). Une notification est éphémère : pour relire, la pastille « N à relire » est plus sûre.
- Lire la capture honnêtement : texte coupé, chevauchement, lisibilité, style attendu (polices, couleurs, ombres).

## Une IA en direct (serveur MCP)
`scripts/ia-mcp.mjs` parle JSON-RPC au serveur sur stdio. Usage et variables : voir l'en-tête du script.
```bash
S=.claude/skills/archibald-verifier-en-vrai/scripts/ia-mcp.mjs; MCP=essai-N/archibald-mcp.exe
SCHEMA=commit_changes node $S $MCP demo.archibald            # format exact des opérations, à lire d'abord
CALLS='[["get_overview",{}]]' node $S $MCP demo.archibald --read-only
OPS='[{"op":"create_system","name":"Catalogue","ref":"c","description":"…"}]' TITLE="Ajouter le catalogue" \
  node $S $MCP demo.archibald                                 # begin, commit_changes, get_diff, submit
```
- Une opération peut citer une référence posée plus tôt dans le même lot avec `$c`. Un type de classe s'écrit
  `{"class": "système/chemin/Classe"}`, avec `"passing": "reference"` si besoin.
- **Avec l'application ouverte sur le même fichier**, ce qu'on doit voir :
  - après 3 s sans clic ni frappe, l'application entre seule dans la transaction de l'IA et rejoue ses
    changements un par un (barre de lecture : Pause, vitesse, Liste, Passer) ;
  - à la fin de la lecture, une notification « … est prête à relire » avec un bouton Relire ;
  - la pastille « N à relire » qui passe à N + 1 ;
  - la version principale inchangée tant que rien n'est appliqué.
- Sans `--allow-apply`, l'IA ne peut pas appliquer : `apply_transaction` n'est même pas exposé.

## Transactions par la CLI
```bash
C=essai-N/archibald-cli.exe
$C export demo.archibald -o avant.md
$C transaction list demo.archibald              # id abrégé, statut, auteur (IA)
$C transaction apply demo.archibald <id>        # « Transaction … appliquée (révision N). »
$C history demo.archibald                       # « <commit> rN … (avec IA) <titre> »
$C revert demo.archibald <commit>               # fusionne l'inverse : nouveau commit
$C export demo.archibald -o apres.md && cmp avant.md apres.md   # identique après annulation
```
- Codes de sortie : 0 succès, 1 conflits ou problèmes, 2 erreur d'usage.
- Conflit :
  - le provoquer en modifiant dans l'application le même champ que l'IA, puis appliquer ;
  - attendu : « 1 conflit : rien n'a été écrit », code 1 ;
  - `--ours` garde la version principale, `--theirs` prend la transaction.

## PostgreSQL réel
- Docker Desktop doit tourner ; c'est l'utilisateur qui le démarre. S'il plante au démarrage faute de pouvoir
  supprimer un fichier resté dans `%LOCALAPPDATA%\Docker\run`, lui expliquer quoi faire, ne pas y toucher soi-même.
```bash
docker run -d --rm --name archibald-pg-essai -e POSTGRES_PASSWORD=postgres -p 127.0.0.1:55432:5432 postgres:17
for i in $(seq 1 40); do docker exec archibald-pg-essai pg_isready -U postgres -h 127.0.0.1 && break; sleep 1; done
ARCHIBALD_TEST_POSTGRES=postgres://postgres:postgres@127.0.0.1:55432/postgres cargo test --workspace
```
- CLI et MCP : URL `postgres://postgres@127.0.0.1:55432/essai`, mot de passe dans `ARCHIBALD_PGPASSWORD`, jamais
  dans l'URL affichée.
- Vérifier aussi :
  - `new` refuse de recréer un projet existant ;
  - un mauvais mot de passe donne « impossible d'ouvrir le projet : password authentication failed… », pas une
    erreur interne ;
  - le scénario transaction, application et annulation marche à distance.
- Finir par `docker rm -f archibald-pg-essai` ; l'image peut rester.

## Après
Arrêter ce qu'on a lancé. Supprimer les dossiers d'essai devenus inutiles (exécutables et bases de démonstration pèsent vite lourd). Noter dans
`tasks.md` ce qui a été vérifié en vrai et ce qui ne peut pas l'être ici.
