//! Tests de bout en bout : un vrai fichier SQLite créé par `Store::create`, puis la CLI.

use archibald_cli::{Env, run};
use archibald_core::*;
use archibald_store::{Location, Store};
use jiff::{SignedDuration, civil::DateTime, tz::TimeZone};
use std::path::{Path, PathBuf};

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    billing: SystemId,
}

fn system(parent: SystemId, name: &str, x: f32, description: &str) -> System {
    let mut s = System::new(Some(parent), name, Position::new(x, 0.0));
    s.description = description.into();
    s
}

/// Boutique > (Catalogue > Recherche, Paiement), avec une dépendance et une classe.
fn fixture(extra: impl FnOnce(&Project, &mut Vec<Entity>)) -> Fixture {
    let mut project = Project::new("Boutique");
    let root = project.root();
    let catalog = system(root, "Catalogue", 0.0, "Gère les produits.");
    let search = system(catalog.id, "Recherche", 0.0, "Trouve un produit.");
    let billing = system(root, "Paiement", 100.0, "Encaisse.");
    let mut entities: Vec<Entity> = vec![
        catalog.clone().into(),
        search.into(),
        billing.clone().into(),
        Dependency {
            id: DependencyId::new(),
            from: catalog.id,
            to: billing.id,
            description: "prix".into(),
            linked: Vec::new(),
        }
        .into(),
        Class::new(billing.id, "Monnaie", Position::default()).into(),
    ];
    extra(&project, &mut entities);
    let all = project.entities().into_iter().chain(entities);
    project = Project::from_entities(all).expect("one root");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("boutique.archibald");
    Store::create(&Location::Sqlite(path.clone()), &project).expect("create store");
    Fixture {
        _dir: dir,
        path,
        billing: billing.id,
    }
}

struct Outcome {
    code: i32,
    out: String,
    err: String,
}

fn cli_with(env: &Env, args: &[&str]) -> Outcome {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(
        std::iter::once("archibald-cli").chain(args.iter().copied()),
        env,
        &mut out,
        &mut err,
    );
    Outcome {
        code,
        out: String::from_utf8(out).expect("utf8"),
        err: String::from_utf8(err).expect("utf8"),
    }
}

fn cli(args: &[&str]) -> Outcome {
    cli_with(&Env::default(), args)
}

fn p(path: &Path) -> &str {
    path.to_str().expect("utf8 path")
}

#[test]
fn export_markdown_goes_to_stdout_by_default() {
    let f = fixture(|_, _| {});
    let r = cli(&["export", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(
        r.out.starts_with("# ArchiBald specs: Boutique"),
        "{}",
        r.out
    );
    assert!(
        r.out.contains("## `Boutique / Catalogue / Recherche`"),
        "{}",
        r.out
    );
    assert!(r.err.is_empty());
}

#[test]
fn export_language_follows_flag_then_locale() {
    let f = fixture(|_, _| {});
    let fr = cli(&["export", p(&f.path), "--lang", "fr"]);
    assert!(fr.out.contains("Vue d'ensemble"), "{}", fr.out);
    let env = Env {
        locale: Some("en_US.UTF-8".into()),
        ..Env::default()
    };
    assert!(
        cli_with(&env, &["export", p(&f.path)])
            .out
            .contains("Overview")
    );
    assert!(
        cli_with(&env, &["export", p(&f.path), "--lang", "fr"])
            .out
            .contains("Vue d'ensemble")
    );
}

#[test]
fn export_json_is_valid() {
    let f = fixture(|_, _| {});
    let r = cli(&["export", p(&f.path), "--format", "json"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let value: serde_json::Value = serde_json::from_str(&r.out).expect("json");
    assert_eq!(value["format_version"], 2);
    assert_eq!(value["project"]["name"], "Boutique");
}

#[test]
fn export_one_system_by_path_or_id() {
    let f = fixture(|_, _| {});
    for query in [
        "Catalogue/Recherche".to_owned(),
        "Boutique/Catalogue/Recherche".to_owned(),
        " Catalogue / Recherche ".to_owned(),
    ] {
        let r = cli(&["export", p(&f.path), "--system", &query, "--lang", "en"]);
        assert_eq!(r.code, 0, "{query}: {}", r.err);
        assert!(
            r.out
                .contains("ArchiBald specs: Boutique / Catalogue / Recherche"),
            "{}",
            r.out
        );
        assert!(!r.out.contains("## `Boutique / Paiement`"));
    }
    let r = cli(&[
        "export",
        p(&f.path),
        "--system",
        &f.billing.to_string(),
        "--lang",
        "en",
    ]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(
        r.out.contains("ArchiBald specs: Boutique / Paiement"),
        "{}",
        r.out
    );
}

#[test]
fn unknown_or_ambiguous_system_is_an_error() {
    let f = fixture(|project, entities| {
        let root = project.root();
        entities.push(system(root, "Doublon", 1.0, "a").into());
        entities.push(system(root, "Doublon", 2.0, "b").into());
    });
    let r = cli(&["export", p(&f.path), "--system", "Nope", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.out.is_empty());
    assert!(
        r.err.starts_with("error: system not found: Nope."),
        "{}",
        r.err
    );
    let r = cli(&["export", p(&f.path), "--system", "Doublon", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("several systems match"), "{}", r.err);
}

#[test]
fn export_to_a_file() {
    let f = fixture(|_, _| {});
    let target = f._dir.path().join("specs.md");
    let r = cli(&["export", p(&f.path), "-o", p(&target), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.is_empty());
    let written = std::fs::read_to_string(&target).expect("file written");
    assert!(written.contains("# ArchiBald specs"));
    // Un dossier inexistant est une erreur lisible.
    let bad = f._dir.path().join("no-such-dir").join("x.md");
    let r = cli(&["export", p(&f.path), "-o", p(&bad), "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.starts_with("error: cannot write"), "{}", r.err);
}

#[test]
fn tree_draws_the_hierarchy() {
    let f = fixture(|_, _| {});
    let r = cli(&["tree", p(&f.path)]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert_eq!(
        r.out,
        "Boutique\n├── Catalogue\n│   └── Recherche\n└── Paiement\n"
    );
}

#[test]
fn check_exit_codes_follow_severity_and_strict() {
    // Un système sans nom : un diagnostic, quelle que soit sa gravité exacte.
    let f = fixture(|project, entities| {
        entities.push(system(project.root(), "", 5.0, "").into());
    });
    let strict = cli(&["check", p(&f.path), "--strict", "--lang", "en"]);
    assert_eq!(strict.code, 1, "{}", strict.out);
    assert!(strict.out.contains("empty name"), "{}", strict.out);
    assert!(strict.out.contains("Boutique / Unnamed"), "{}", strict.out);
    assert!(strict.err.is_empty());
}

#[test]
fn exit_points_are_checked_and_exported() {
    let f = fixture(|project, entities| {
        let mut file = system(project.root(), "Facture", 5.0, "Une page.");
        file.kind = SystemKind::File;
        entities.push(file.into());
        let mut message = system(project.root(), "Payée", 6.0, "Commande payée.");
        message.kind = SystemKind::Message;
        message.destination = "commandes.payees".into();
        entities.push(message.into());
    });
    let check = cli(&["check", p(&f.path), "--lang", "fr"]).out;
    for expected in [
        "Boutique / Facture : ne dit pas où va ce qui sort",
        "Boutique / Facture : le contenu n'est pas décrit",
        "Boutique / Facture : aucune application ne contient ce point de sortie",
    ] {
        assert!(check.contains(expected), "{expected}\n{check}");
    }
    let export = cli(&["export", p(&f.path), "--lang", "en"]).out;
    assert!(export.contains("## Exit points"), "{export}");
    assert!(
        export.contains("`Boutique / Payée` (message) — `commandes.payees`"),
        "{export}"
    );
}

#[test]
fn check_on_a_clean_project_exits_zero() {
    let f = fixture(|_, _| {});
    let r = cli(&["check", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.out);
    assert!(!r.out.is_empty());
}

#[test]
fn missing_file_is_a_readable_error() {
    let r = cli(&["tree", "definitely/not/here.archibald", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.out.is_empty());
    assert!(r.err.starts_with("error: file not found"), "{}", r.err);
}

#[test]
fn a_file_that_is_not_a_project_is_a_readable_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, "just some text, definitely not a database").expect("write");
    let r = cli(&["tree", p(&path), "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("is not an ArchiBald project"), "{}", r.err);
}

#[test]
fn usage_errors_exit_with_two_and_help_with_zero() {
    let r = cli(&["export"]);
    assert_eq!(r.code, 2);
    assert!(!r.err.is_empty());
    let r = cli(&["export", "x", "--format", "xml"]);
    assert_eq!(r.code, 2);
    let r = cli(&["--help"]);
    assert_eq!(r.code, 0);
    assert!(r.out.contains("export") && r.out.contains("check") && r.out.contains("tree"));
}

#[test]
fn postgres_password_never_appears_in_errors() {
    // Port 1 : connexion refusée, sans serveur.
    let url = "postgres://ana:topsecret@127.0.0.1:1/specs";
    let r = cli(&["tree", url, "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(!r.err.contains("topsecret"), "{}", r.err);
    let env = Env {
        pg_password: Some("fromenvsecret".into()),
        ..Env::default()
    };
    let r = cli_with(
        &env,
        &["tree", "postgres://ana@127.0.0.1:1/specs", "--lang", "en"],
    );
    assert_eq!(r.code, 2);
    assert!(!r.err.contains("fromenvsecret"), "{}", r.err);
    let r = cli(&["tree", "postgres://ana:topsecret@/specs", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(
        r.err.starts_with("error: invalid PostgreSQL address"),
        "{}",
        r.err
    );
    assert!(!r.err.contains("topsecret"));
}

#[test]
fn the_binary_reports_errors_on_stderr() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_archibald-cli"))
        .args(["tree", "definitely/not/here.archibald", "--lang", "en"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("file not found"));
}

// --- Historique et transactions ---

use archibald_store::{Signature, TransactionId};

fn open_store(f: &Fixture) -> (Store, Project) {
    let (store, snapshot) = Store::open(&Location::Sqlite(f.path.clone())).expect("open");
    (store, snapshot.project)
}

fn find<'a>(project: &'a Project, name: &str) -> &'a System {
    project.systems().find(|s| s.name == name).expect(name)
}

fn signature(author: &str, by_ai: bool, message: &str) -> Signature {
    Signature {
        author: author.into(),
        by_ai,
        message: message.into(),
    }
}

fn short(id: TransactionId) -> String {
    id.0.simple().to_string()[24..].to_owned()
}

fn rename(project: &Project, from: &str, to: &str) -> ChangeSet {
    let before = find(project, from).clone();
    let after = System {
        name: to.into(),
        ..before.clone()
    };
    ChangeSet(vec![Change::updated(before, after)])
}

fn add_class(project: &Project, system: &str, name: &str) -> ChangeSet {
    let class = Class::new(find(project, system).id, name, Position::default());
    ChangeSet(vec![Change::created(class)])
}

fn names(f: &Fixture) -> Vec<String> {
    let (_, project) = open_store(f);
    let mut v: Vec<_> = project.systems().map(|s| s.name.clone()).collect();
    v.sort();
    v
}

fn user(name: &str) -> Env {
    Env {
        user: Some(name.into()),
        ..Env::default()
    }
}

#[test]
fn history_describes_commits_without_a_message() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    store
        .commit_signed(
            None,
            &add_class(&project, "Catalogue", "Panier"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    store
        .commit_signed(
            None,
            &rename(&project, "Paiement", "Caisse"),
            &signature("Claude", true, "Renommage"),
        )
        .expect("commit");
    let r = cli(&["history", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let lines: Vec<_> = r.out.lines().collect();
    assert!(
        lines[0].contains("Claude (AI)") && lines[0].contains("Renommage"),
        "{}",
        r.out
    );
    assert!(
        lines[1].contains("ana") && lines[1].contains("Added class Panier"),
        "{}",
        r.out
    );
    let limited = cli(&["history", p(&f.path), "-n", "1"]);
    assert_eq!(limited.out.lines().count(), 1);
}

#[test]
fn dates_are_in_the_time_zone_of_the_user() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    store
        .commit_signed(
            None,
            &rename(&project, "Paiement", "Caisse"),
            &signature("ana", false, "Renommage"),
        )
        .expect("commit");
    store
        .begin_transaction(&signature("ana", false, "Essai"))
        .expect("begin");
    let zone = Env {
        time_zone: Some(TimeZone::posix("<+05>-5").expect("time zone")),
        ..Env::default()
    };
    for args in [
        vec!["history", p(&f.path)],
        vec!["transaction", "list", p(&f.path)],
    ] {
        // Fuseau inconnu : l'heure est en UTC, et le dit.
        let utc = cli(&args).out;
        assert!(utc.contains(" UTC  "), "{utc}");
        let local = cli_with(&zone, &args).out;
        assert!(!local.contains("UTC"), "{local}");
        let shift = date_in(&local).duration_since(date_in(&utc));
        assert_eq!(shift, SignedDuration::from_hours(5), "{utc}{local}");
    }
}

/// La première date `AAAA-MM-JJ HH:MM` d'une sortie.
fn date_in(output: &str) -> DateTime {
    let words: Vec<_> = output.split_whitespace().collect();
    words
        .windows(2)
        .find_map(|w| DateTime::strptime("%Y-%m-%d %H:%M", format!("{} {}", w[0], w[1])).ok())
        .unwrap_or_else(|| panic!("no date: {output}"))
}

#[test]
fn transaction_list_and_show() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    let tx = store
        .begin_transaction(&signature("Claude", true, "Ajout du panier"))
        .expect("begin");
    let id = tx.transaction.id;
    store
        .commit_to_transaction(
            id,
            0,
            &add_class(&project, "Catalogue", "Panier"),
            &signature("Claude", true, ""),
        )
        .expect("commit_to");
    let list = cli(&["transaction", "list", p(&f.path), "--lang", "en"]);
    assert_eq!(list.code, 0, "{}", list.err);
    assert!(
        list.out.contains(&short(id)) && list.out.contains("Ajout du panier"),
        "{}",
        list.out
    );
    assert!(list.out.contains("Claude (AI)"), "{}", list.out);
    // Un identifiant abrégé suffit ; trop court ou inconnu, c'est une erreur lisible.
    let show = cli(&[
        "transaction",
        "show",
        p(&f.path),
        &short(id),
        "--lang",
        "en",
    ]);
    assert_eq!(show.code, 0, "{}", show.err);
    assert!(
        show.out.contains("+ Class Boutique / Catalogue / Panier"),
        "{}",
        show.out
    );
    let bad = cli(&["transaction", "show", p(&f.path), "ab", "--lang", "en"]);
    assert_eq!(bad.code, 2);
    assert!(bad.err.starts_with("error: id not found"), "{}", bad.err);
    // `--transaction` lit la copie, pas la version principale.
    let in_tx = cli(&[
        "export",
        p(&f.path),
        "--transaction",
        &short(id),
        "--lang",
        "en",
    ]);
    assert!(in_tx.out.contains("### Class `Panier`"), "{}", in_tx.out);
    let main = cli(&["export", p(&f.path), "--lang", "en"]);
    assert!(!main.out.contains("Panier"));
}

#[test]
fn apply_merges_and_closes_the_transaction() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    let id = store
        .begin_transaction(&signature("Claude", true, "Panier"))
        .expect("begin")
        .transaction
        .id;
    store
        .commit_to_transaction(
            id,
            0,
            &add_class(&project, "Catalogue", "Panier"),
            &signature("Claude", true, ""),
        )
        .expect("commit_to");
    // La version principale avance entre-temps, sur autre chose : fusion sans conflit.
    store
        .commit_signed(
            None,
            &rename(&project, "Paiement", "Caisse"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    let r = cli_with(
        &user("bob"),
        &[
            "transaction",
            "apply",
            p(&f.path),
            &short(id),
            "--lang",
            "en",
        ],
    );
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(r.out.contains("applied"), "{}", r.out);
    let md = cli(&["export", p(&f.path), "--lang", "en"]).out;
    assert!(
        md.contains("### Class `Panier`") && md.contains("Caisse"),
        "{md}"
    );
    let history = cli(&["history", p(&f.path), "-n", "1", "--lang", "en"]).out;
    assert!(
        history.contains("bob (with AI)") && history.contains("Panier"),
        "{history}"
    );
    assert!(
        cli(&["transaction", "list", p(&f.path)])
            .out
            .contains("Aucune transaction")
    );
    let again = cli(&[
        "transaction",
        "apply",
        p(&f.path),
        &short(id),
        "--lang",
        "en",
    ]);
    assert_eq!(again.code, 2);
    assert!(again.err.contains("already closed"), "{}", again.err);
}

fn conflicting(f: &Fixture) -> TransactionId {
    let (mut store, project) = open_store(f);
    let id = store
        .begin_transaction(&signature("Claude", true, "Renommer"))
        .expect("begin")
        .transaction
        .id;
    store
        .commit_to_transaction(
            id,
            0,
            &rename(&project, "Catalogue", "Vitrine"),
            &signature("Claude", true, ""),
        )
        .expect("commit_to");
    store
        .commit_signed(
            None,
            &rename(&project, "Catalogue", "Rayon"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    id
}

#[test]
fn conflicts_are_listed_and_nothing_is_written() {
    let f = fixture(|_, _| {});
    let id = conflicting(&f);
    let r = cli(&[
        "transaction",
        "apply",
        p(&f.path),
        &short(id),
        "--lang",
        "en",
    ]);
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(r.out.contains("1 conflict:"), "{}", r.out);
    assert!(r.out.contains("main version: Name: Rayon"), "{}", r.out);
    assert!(r.out.contains("to apply: Name: Vitrine"), "{}", r.out);
    assert!(
        r.out.contains("--ours") && r.out.contains("--theirs"),
        "{}",
        r.out
    );
    assert!(names(&f).contains(&"Rayon".to_owned()));
    assert!(
        cli(&["transaction", "list", p(&f.path)])
            .out
            .contains(&short(id))
    );
}

#[test]
fn ours_keeps_the_main_version_and_theirs_takes_the_transaction() {
    for (flag, expected) in [("--ours", "Rayon"), ("--theirs", "Vitrine")] {
        let f = fixture(|_, _| {});
        let id = conflicting(&f);
        let r = cli(&[
            "transaction",
            "apply",
            p(&f.path),
            &short(id),
            flag,
            "--lang",
            "en",
        ]);
        assert_eq!(r.code, 0, "{flag}: {}{}", r.out, r.err);
        assert!(
            names(&f).contains(&expected.to_owned()),
            "{flag}: {:?}",
            names(&f)
        );
    }
    let r = cli(&["transaction", "apply", "x", "y", "--ours", "--theirs"]);
    assert_eq!(r.code, 2);
}

#[test]
fn discard_abandons_a_transaction() {
    let f = fixture(|_, _| {});
    let (mut store, _) = open_store(&f);
    let id = store
        .begin_transaction(&signature("Claude", true, "Rien"))
        .expect("begin")
        .transaction
        .id;
    let r = cli(&[
        "transaction",
        "discard",
        p(&f.path),
        &short(id),
        "--lang",
        "en",
    ]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("discarded"));
    let list = cli(&["transaction", "list", p(&f.path), "--all", "--lang", "en"]);
    assert!(list.out.contains("discarded"), "{}", list.out);
}

#[test]
fn revert_undoes_a_commit_with_a_new_commit() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    store
        .commit_signed(
            None,
            &add_class(&project, "Catalogue", "Panier"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    let history = cli(&["history", p(&f.path), "-n", "1", "--lang", "en"]).out;
    let id = history.split_whitespace().next().expect("id").to_owned();
    let r = cli_with(&user("bob"), &["revert", p(&f.path), &id, "--lang", "en"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert!(
        !cli(&["export", p(&f.path), "--lang", "en"])
            .out
            .contains("Panier")
    );
    let after = cli(&["history", p(&f.path), "--lang", "en"]).out;
    let first = after.lines().next().expect("line");
    assert!(
        first.contains("bob") && first.contains(&format!("Undo commit {id}")),
        "{after}"
    );
    assert_eq!(
        after.lines().count(),
        2,
        "history is never rewritten: {after}"
    );
}

#[test]
fn revert_conflicts_follow_the_same_rules() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    store
        .commit_signed(
            None,
            &rename(&project, "Catalogue", "Rayon"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    let (_, project) = open_store(&f);
    store
        .commit_signed(
            None,
            &rename(&project, "Rayon", "Vitrine"),
            &signature("ana", false, ""),
        )
        .expect("commit");
    let history = cli(&["history", p(&f.path), "--lang", "en"]).out;
    let id = history
        .lines()
        .nth(1)
        .and_then(|l| l.split_whitespace().next())
        .expect("id")
        .to_owned();
    let r = cli(&["revert", p(&f.path), &id, "--lang", "en"]);
    assert_eq!(r.code, 1, "{}{}", r.out, r.err);
    assert!(r.out.contains("apply the undo"), "{}", r.out);
    assert_eq!(
        cli(&["revert", p(&f.path), &id, "--ours", "--lang", "en"]).code,
        0
    );
    assert!(names(&f).contains(&"Vitrine".to_owned()));
}

// --- Usage réel : création, sorties, options ---

fn binary() -> std::process::Command {
    let mut c = std::process::Command::new(env!("CARGO_BIN_EXE_archibald-cli"));
    c.env_remove("LC_ALL").env_remove("LC_MESSAGES");
    c.env("LANG", "en");
    c
}

#[test]
fn new_creates_a_project_that_every_command_can_read() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("Mes projets été.archibald");
    let r = cli(&["new", p(&path), "--name", "  Café & Co ", "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("\"Café & Co\" created"), "{}", r.out);
    assert_eq!(cli(&["tree", p(&path)]).out, "Café & Co\n");
    assert_eq!(cli(&["check", p(&path)]).code, 0);
}

#[test]
fn new_never_overwrites_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    for (name, content) in [("notes.txt", "précieux"), ("vide", "")] {
        let path = dir.path().join(name);
        std::fs::write(&path, content).expect("write");
        let r = cli(&["new", p(&path), "--name", "X", "--lang", "en"]);
        assert_eq!(r.code, 2, "{}", r.out);
        assert!(r.err.contains("already exists"), "{}", r.err);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), content);
    }
}

#[test]
fn new_explains_what_is_wrong() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("a.archibald");
    let r = cli(&["new", p(&path), "--name", " ", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("--name") && !path.exists(), "{}", r.err);
    assert_eq!(cli(&["new", p(&path)]).code, 2);
    let nowhere = dir.path().join("absent").join("a.archibald");
    let r = cli(&["new", p(&nowhere), "--name", "X", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("absent does not exist"), "{}", r.err);
}

#[test]
fn export_never_writes_over_a_project() {
    let f = fixture(|_, _| {});
    let before = std::fs::read(&f.path).expect("read");
    let r = cli(&["export", p(&f.path), "-o", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 2, "{}", r.out);
    assert!(r.err.contains("choose another output file"), "{}", r.err);
    assert_eq!(std::fs::read(&f.path).expect("read"), before);
}

#[test]
fn export_format_follows_the_output_extension() {
    let f = fixture(|_, _| {});
    let path = f._dir.path().join("specs.JSON");
    assert_eq!(cli(&["export", p(&f.path), "-o", p(&path)]).code, 0);
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.starts_with('{'), "{text}");
    // Une demande explicite l'emporte.
    assert_eq!(
        cli(&["export", p(&f.path), "-o", p(&path), "--format", "md"]).code,
        0
    );
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(text.starts_with("# "), "{text}");
}

#[test]
fn systems_are_found_by_bare_name_and_with_slashes() {
    let f = fixture(|project, entities| {
        let io = system(project.root(), "Entrées/Sorties", 300.0, "x");
        entities.push(system(io.id, "Disque", 0.0, "x").into());
        entities.push(io.into());
    });
    for (query, title) in [
        ("Recherche", "Boutique / Catalogue / Recherche"),
        ("Entrées/Sorties", "Boutique / Entrées/Sorties"),
        (
            "Entrées/Sorties/Disque",
            "Boutique / Entrées/Sorties / Disque",
        ),
        ("Boutique", "Boutique"),
    ] {
        let r = cli(&["export", p(&f.path), "--system", query, "--lang", "en"]);
        assert_eq!(r.code, 0, "{query}: {}", r.err);
        let first = r.out.lines().next().expect("title");
        assert!(
            first.starts_with(&format!("# ArchiBald specs: {title}")),
            "{first}"
        );
    }
    // Une variable vide dans un script n'exporte pas tout en silence.
    assert_eq!(cli(&["export", p(&f.path), "--system", ""]).code, 2);
}

#[test]
fn counts_agree_in_number() {
    let f = fixture(|project, entities| {
        entities.push(system(project.root(), "", 5.0, "x").into());
    });
    let fr = cli(&["check", p(&f.path), "--lang", "fr"]).out;
    assert!(fr.ends_with("0 erreur, 1 avertissement, 0 info\n"), "{fr}");
    let en = cli(&["check", p(&f.path), "--lang", "en"]).out;
    assert!(en.ends_with("0 errors, 1 warning, 0 notes\n"), "{en}");
}

#[test]
fn names_cannot_break_lines_or_drive_the_terminal() {
    let f = fixture(|project, entities| {
        entities.push(system(project.root(), "a\nb\u{1b}[2J", 5.0, "").into());
    });
    for command in ["tree", "check"] {
        let out = cli(&[command, p(&f.path)]).out;
        assert!(!out.contains('\u{1b}') && out.contains("a b"), "{out}");
    }
}

#[test]
fn history_and_transactions_neutralise_terminal_sequences() {
    let evil = "x\u{1b}]0;titre\u{7}\u{9b}2J\nfaux  r9";
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    let sign = signature(evil, true, evil);
    let id = store
        .begin_transaction(&sign)
        .expect("begin")
        .transaction
        .id;
    let unnamed = signature(evil, true, "");
    store
        .commit_to_transaction(id, 0, &add_class(&project, "Catalogue", evil), &unnamed)
        .expect("commit_to");
    store
        .commit_to_transaction(id, 1, &rename(&project, "Catalogue", evil), &sign)
        .expect("commit_to");
    store
        .commit_signed(None, &add_class(&project, "Paiement", evil), &unnamed)
        .expect("commit");
    store
        .commit_signed(
            None,
            &rename(&project, "Catalogue", &format!("{evil}2")),
            &sign,
        )
        .expect("commit");
    let (file, id) = (p(&f.path), short(id));
    for args in [
        vec!["history", file],
        vec!["transaction", "list", file],
        vec!["transaction", "show", file, &id],
        vec!["transaction", "apply", file, &id],
        vec!["transaction", "show", file, evil],
        vec!["tree", file],
        vec!["export", file],
        vec!["export", file, "--format", "json"],
        vec!["export", file, "--system", evil],
    ] {
        let r = cli(&args);
        let text = r.out + &r.err;
        assert!(text.contains("titre"), "{args:?}: {text}");
        assert!(
            !text.chars().any(|c| c.is_control() && c != '\n'),
            "{args:?}: {text:?}"
        );
        assert!(
            !text.lines().any(|l| l.starts_with("faux")),
            "{args:?}: {text}"
        );
    }
}

#[test]
fn tree_holds_at_great_depth() {
    let f = fixture(|project, entities| {
        let mut parent = project.root();
        for i in 1..MAX_DEPTH {
            let s = system(parent, &format!("N{i}"), 0.0, "x");
            parent = s.id;
            entities.push(s.into());
        }
    });
    for command in ["tree", "check", "export"] {
        let r = binary().arg(command).arg(&f.path).output().expect("run");
        assert_eq!(r.status.code(), Some(0), "{command}");
    }
}

#[test]
fn a_directory_is_not_a_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let r = cli(&["tree", p(dir.path()), "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("is a directory"), "{}", r.err);
}

#[test]
fn history_of_zero_commits_is_refused() {
    let f = fixture(|_, _| {});
    assert_eq!(cli(&["history", p(&f.path), "-n", "0"]).code, 2);
    assert_eq!(
        cli(&["history", p(&f.path), "-n", &usize::MAX.to_string()]).code,
        0
    );
}

struct Failing(std::io::ErrorKind);

impl std::io::Write for Failing {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(self.0.into())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_full_disk_is_an_error_but_a_closed_pipe_is_not() {
    let f = fixture(|_, _| {});
    for (kind, code) in [
        (std::io::ErrorKind::BrokenPipe, 0),
        (std::io::ErrorKind::StorageFull, 2),
    ] {
        for command in ["export", "tree", "check", "history"] {
            let args = ["archibald-cli", command, p(&f.path)];
            let mut err = Vec::new();
            let got = run(args, &Env::default(), &mut Failing(kind), &mut err);
            assert_eq!(got, code, "{command} {kind:?}");
        }
    }
}

#[test]
fn the_binary_writes_utf8_and_survives_a_closed_pipe() {
    let f = fixture(|project, entities| {
        for i in 0..3000 {
            entities.push(system(project.root(), &format!("É{i}"), i as f32, "x").into());
        }
    });
    let output = binary().arg("tree").arg(&f.path).output().expect("run");
    let text = String::from_utf8(output.stdout).expect("utf8");
    assert!(text.contains("├── É0\n"), "{text}");
    let mut child = binary()
        .arg("export")
        .arg(&f.path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn");
    drop(child.stdout.take());
    let output = child.wait_with_output().expect("wait");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
}

#[test]
fn help_gives_exit_codes_and_examples() {
    let help = cli(&["--help"]).out;
    assert!(
        help.contains("Exit codes") && help.contains("new"),
        "{help}"
    );
    assert!(help.contains("Examples"), "{help}");
}

#[test]
fn ai_work_shows_in_a_transaction_opened_by_a_human() {
    let f = fixture(|_, _| {});
    let (mut store, project) = open_store(&f);
    let opened = store.begin_transaction(&signature("ana", false, "Panier"));
    let id = opened.expect("begin").transaction.id;
    let change = add_class(&project, "Catalogue", "Panier");
    let by_ai = signature("Claude", true, "");
    store
        .commit_to_transaction(id, 0, &change, &by_ai)
        .expect("commit_to");
    let list = cli(&["transaction", "list", p(&f.path), "--lang", "en"]).out;
    assert!(list.contains("ana (with AI)"), "{list}");
    let id = short(id);
    let show = cli(&["transaction", "show", p(&f.path), &id, "--lang", "en"]).out;
    assert!(show.contains("Author: ana (with AI)"), "{show}");
}

#[test]
fn reading_commands_leave_the_file_untouched() {
    let f = fixture(|_, _| {});
    let (mut store, _) = open_store(&f);
    let opened = store.begin_transaction(&signature("ana", false, "x"));
    let id = short(opened.expect("begin").transaction.id);
    drop(store);
    let mut permissions = std::fs::metadata(&f.path).expect("metadata").permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&f.path, permissions.clone()).expect("read-only");
    let before = std::fs::read(&f.path).expect("read");
    let file = p(&f.path);
    let reads = [
        vec!["export", file],
        vec!["export", file, "--transaction", &id],
        vec!["check", file],
        vec!["tree", file],
        vec!["history", file],
        vec!["transaction", "list", file],
        vec!["transaction", "show", file, &id],
    ];
    let results: Vec<_> = reads.iter().map(|args| (args, cli(args))).collect();
    let after = std::fs::read(&f.path).expect("read");
    // Rendu modifiable avant les contrôles : Windows n'efface pas un fichier protégé.
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&f.path, permissions).expect("writable");
    for (args, r) in results {
        assert_eq!(r.code, 0, "{args:?}: {}", r.err);
    }
    assert!(before == after, "the project file changed");
}

// --- Versions : droits, figeage, mise à jour ---

/// Un projet tel que l'écrivait la version d'avant les paramètres (format 3).
fn old_format(f: &Fixture) {
    archibald_store::rewrite_sqlite_at_format(&f.path, 3).expect("downgrade");
}

#[test]
fn grants_print_the_sql_for_a_team_member() {
    let r = cli(&["grants", "alice"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(
        r.out.contains("GRANT SELECT, INSERT, UPDATE, DELETE ON"),
        "{}",
        r.out
    );
    assert!(
        r.out
            .contains("GRANT SELECT ON schema_version, archibald_meta TO \"alice\";")
    );
}

#[test]
fn pin_shows_sets_and_clears_the_pinned_version() {
    let f = fixture(|_, _| {});
    let r = cli(&["pin", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("not pinned"), "{}", r.out);
    let r = cli(&["pin", p(&f.path), "0.3", "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let info =
        Store::read_info_without_opening(&Location::Sqlite(f.path.clone())).expect("inspect");
    assert_eq!(info.pin.map(|p| p.to_string()).as_deref(), Some("0.3"));
    let r = cli(&["pin", p(&f.path), "--lang", "en"]);
    assert!(r.out.contains("0.3"), "{}", r.out);
    let r = cli(&["pin", p(&f.path), "none", "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let info =
        Store::read_info_without_opening(&Location::Sqlite(f.path.clone())).expect("inspect");
    assert_eq!(info.pin, None);
    let r = cli(&["pin", p(&f.path), "0.3.1", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("0.3.1"), "{}", r.err);
}

#[test]
fn an_old_project_is_read_but_must_be_upgraded_to_be_changed() {
    let f = fixture(|_, _| {});
    old_format(&f);
    let r = cli(&["tree", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 0, "la lecture marche : {}", r.err);
    let r = cli(&["pin", p(&f.path), "0.3", "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert!(r.err.contains("archibald-cli upgrade"), "{}", r.err);
}

#[test]
fn upgrade_asks_for_a_backup_choice_then_keeps_the_copy_at_the_old_format() {
    let f = fixture(|_, _| {});
    old_format(&f);
    // Ni --backup ni --no-backup : on ne devine pas.
    let r = cli(&["upgrade", p(&f.path), "--lang", "en"]);
    assert_eq!(r.code, 2);
    let copy = f.path.with_file_name("avant.archibald");
    let r = cli(&["upgrade", p(&f.path), "--backup", p(&copy), "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains('3') && r.out.contains(&archibald_store::FORMAT.to_string()));
    let backup = Store::read_info_without_opening(&Location::Sqlite(copy.clone())).expect("copy");
    assert_eq!(backup.format, 3);
    let info =
        Store::read_info_without_opening(&Location::Sqlite(f.path.clone())).expect("project");
    assert_eq!(info.format, archibald_store::FORMAT);
    assert_eq!(
        names(&f),
        ["Boutique", "Catalogue", "Paiement", "Recherche"]
    );
    // Déjà à jour : rien à faire, et le dit.
    let r = cli(&["upgrade", p(&f.path), "--no-backup", "--lang", "en"]);
    assert_eq!(r.code, 0, "{}", r.err);
    assert!(r.out.contains("already"), "{}", r.out);
    // Une copie ne remplace jamais un fichier.
    old_format(&f);
    let r = cli(&["upgrade", p(&f.path), "--backup", p(&copy), "--lang", "en"]);
    assert_eq!(r.code, 2);
    assert_eq!(
        Store::read_info_without_opening(&Location::Sqlite(f.path.clone()))
            .expect("project")
            .format,
        3,
        "sans copie, pas de mise à jour"
    );
}
