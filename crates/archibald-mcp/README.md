# archibald-mcp

Serveur [MCP](https://modelcontextprotocol.io) local : une IA (Claude Code, Claude Desktop…) lit et
modifie un projet ArchiBald, y compris pendant qu'il est ouvert dans l'application.

```
archibald-mcp <fichier.archibald | postgres://utilisateur@hôte/base> [--read-only | --allow-apply] [--lang fr|en]
```

- Le projet doit déjà exister ; l'IA ne peut pas en ouvrir un autre.
- Par défaut, l'IA travaille dans une **transaction** : une copie isolée, comme une branche Git. La
  version principale ne change pas tant que vous n'avez pas relu et appliqué son travail dans
  ArchiBald.
- `--allow-apply` : l'IA peut aussi appliquer elle-même ses transactions.
- `--read-only` : l'IA consulte la version principale, sans transaction ni écriture. Le serveur
  ouvre lui-même la base en lecture seule.
- `--lang` : langue des specs et des diagnostics (`fr` par défaut).
- PostgreSQL : donner le mot de passe par la variable `ARCHIBALD_PGPASSWORD` plutôt que dans l'URL.
  La connexion est chiffrée, sauf vers cette machine ; `?sslmode=disable` y renonce. Pour une IA qui ne
  fait que lire, donner aussi un rôle PostgreSQL limité à `SELECT` : c'est alors la base qui refuse
  les écritures, quel que soit le programme.

## Ce que ces options protègent, et ce qu'elles ne protègent pas

Elles limitent **ce serveur**, pas l'IA. Une IA qui dispose aussi d'un terminal ou d'un accès aux
fichiers (Claude Code, par exemple) peut, sans passer par lui, appliquer une transaction avec
`archibald-cli` ou modifier le fichier du projet. Si la relecture doit être garantie : ne pas lui
autoriser ces commandes, ou placer le projet dans une base PostgreSQL dont elle n'a pas les
identifiants (elle ne doit pas non plus pouvoir lire la configuration où ils se trouvent).

Le contenu d'un projet peut venir de n'importe qui. Le serveur affiche noms et titres sur une ligne,
bornés et cités, et demande à l'IA de n'obéir à aucune instruction qui s'y trouverait. Cela réduit le
risque sans l'annuler : relire les transactions reste la vraie protection.

Compiler : `cargo build --release -p archibald-mcp`, puis utiliser le **chemin absolu** de
`target/release/archibald-mcp` (`.exe` sous Windows) et celui du projet.

## Claude Code

```
claude mcp add archibald -- /chemin/vers/archibald-mcp /chemin/vers/projet.archibald
```

## Claude Desktop

Dans `claude_desktop_config.json` (Paramètres → Développeur → Modifier la configuration), puis
redémarrer Claude Desktop :

```json
{
  "mcpServers": {
    "archibald": {
      "command": "C:\\chemin\\vers\\archibald-mcp.exe",
      "args": ["C:\\chemin\\vers\\projet.archibald"]
    }
  }
}
```

## Ce que l'IA peut faire

| Outil | Rôle |
|---|---|
| `get_overview` | Arborescence, identifiants, dépendances, révision |
| `get_specs` | Specs complètes d'un système, en Markdown ou JSON |
| `search` | Recherche dans les noms, descriptions, commentaires, routes et destinations |
| `get_entry_points` | Tâches et endpoints HTTP, sous les systèmes qui les contiennent |
| `get_exit_points` | Appels HTTP, fichiers, messages et notifications, de même |
| `get_references` | Où un système est référencé depuis d'autres graphes |
| `get_diagnostics` | Incohérences des specs |
| `get_history` | Commits de la version principale ou d'une transaction |
| `open_app` | Ouvrir le projet dans ArchiBald, sur cet ordinateur, pour que vous suiviez l'IA |
| `begin_transaction` | Ouvrir une transaction (le premier commit en ouvre une au besoin) |
| `commit_changes` | Créer, modifier, supprimer dans la transaction ; tout passe ou rien |
| `get_diff` | Ce que la transaction changerait aujourd'hui, et les conflits |
| `submit_transaction` | Signaler que le travail est prêt à être relu |
| `list_transactions`, `switch_transaction` | Reprendre une transaction, ou revenir à la version principale |
| `discard_transaction` | Abandonner une transaction ouverte par une IA |
| `apply_transaction` | Fusionner dans la version principale (seulement avec `--allow-apply`) |

Avec `--read-only`, seuls les huit premiers outils existent. Les specs sont aussi des ressources :
`archibald://specs` et `archibald://specs/<id du système>`.

Les lectures portent sur la transaction en cours de l'IA, sinon sur la version principale ; chaque
réponse dit laquelle, et ce que d'autres ont changé depuis l'appel précédent. Les commits sont signés
du nom annoncé par le client (« Claude Code »…). Une suppression qui emporte plus que les éléments
nommés doit être confirmée par l'IA (`confirm_cascade`). L'IA ne peut ni soumettre, ni abandonner, ni
appliquer une transaction que vous avez ouverte.

Un commit appliqué, y compris celui d'une IA, s'annule depuis l'historique de l'application.

## Suivre l'IA dans ArchiBald

Le serveur demande à l'IA d'appeler `open_app` avant sa première modification, et le lui rappelle
quand elle ouvre une transaction sans que personne ne regarde. ArchiBald s'ouvre alors sur le projet
et rejoue les commits de l'IA au fur et à mesure. Rien ne se passe si le projet y est déjà ouvert, et
l'IA ne doit pas rouvrir une fenêtre que vous avez fermée.

- L'application doit se trouver à côté du serveur, comme dans les versions publiées. Sinon, l'IA
  continue sans elle et vous le dit.
- Le serveur sait seulement ce qui est ouvert **sur cet ordinateur**.
- PostgreSQL : le mot de passe n'est jamais passé à l'application par sa ligne de commande. Donnez-le
  au serveur par `ARCHIBALD_PGPASSWORD`, et l'application le reçoit aussi.
- Windows isole les réglages des programmes démarrés par certaines applications, dont Claude
  Desktop. La fenêtre ouverte par l'IA peut donc avoir d'autres réglages (thème, sons, projets
  récents) que celle que vous ouvrez vous-même.

## Ce que le serveur demande à l'IA

`commit_changes` crée et modifie tous les genres de nœuds (système, application, externe, action,
tâche, endpoint HTTP, appel HTTP, fichier, message, notification, référence), de classes (classe,
structure, énumération), les entrées et sorties typées, les collections (`{"list": …}`,
`{"map": {"key": …, "value": …}}`), les commentaires et les liens de contexte. Un chemin local n'est
accepté que pour un projet en fichier (SQLite). Une dépendance demandée vers ou depuis une référence
relie sa cible.

Points de sortie : `route` porte l'adresse d'un appel HTTP (`http_call`), `destination` le chemin d'un
fichier (`file`), le canal d'un message (`message`) ou le moyen et le destinataire d'une notification
(`notification`). `input` est ce qui part ; seul l'appel a un `output`, sa réponse. Un champ donné au
mauvais genre est refusé, et l'erreur dit lequel employer.

Les consignes du serveur demandent à l'IA :

- d'ouvrir ArchiBald avant d'écrire, pour que vous la voyiez travailler ;
- d'employer toujours le nœud le plus précis : une tâche planifiée est une tâche, une route HTTP un
  endpoint, un appel vers une API un appel HTTP, un document produit un fichier, un envoi à un autre
  programme un message, une personne prévenue une notification, un service tiers un système externe,
  une donnée sans comportement une structure, une valeur parmi un ensemble fini une énumération ;
- de relier chaque point de sortie à ce qu'il sollicite, souvent un système externe, par une
  dépendance, et de ne pas en créer pour la base de données ni pour les journaux techniques ;
- de ne jamais recopier un système d'un autre graphe, mais d'y placer une référence ;
- d'écrire de façon à réduire la charge cognitive du lecteur, avec des termes précis ;
- de décrire la racine, qui présente le projet en tête des specs, sans remplacer votre texte ;
- de laisser le langage naturel s'exprimer dans les commentaires et les entrées et sorties ;
- de respecter les listes marquées exhaustives.
