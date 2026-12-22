//! Captures des écrans principaux.

mod common;

use archibald_app::settings::{Recent, SavedLocation, Settings, ThemeChoice};
use archibald_i18n::Lang;
use common::{App, Options, ai, now_ms};
use egui_kittest::SnapshotResults;

const MINUTE: i64 = 60_000;

fn recents() -> Settings {
    let day = 24 * 60 * MINUTE;
    let local = |name: &str, path: &str, age| Recent {
        name: name.into(),
        opened_at_ms: now_ms() - age,
        location: SavedLocation::Sqlite { path: path.into() },
    };
    Settings {
        recents: vec![
            local(
                "Boutique en ligne",
                r"C:\Users\camille\Documents\Boutique en ligne.archibald",
                12 * MINUTE + 30_000,
            ),
            Recent {
                name: "Gestion des stocks".into(),
                opened_at_ms: now_ms() - 3 * 60 * MINUTE - MINUTE,
                location: SavedLocation::Postgres {
                    host: "db.exemple.fr".into(),
                    port: 5432,
                    database: "specs".into(),
                    user: "camille".into(),
                    tls: true,
                },
            },
            local(
                "Moteur de jeu",
                r"D:\Projets\Clients\2026\Studio du Nord\Prototypes\Moteur physique\Specifications techniques\Moteur de jeu.archibald",
                4 * day + MINUTE,
            ),
        ],
        ..Options::default().settings
    }
}

const LIGHT: ThemeChoice = ThemeChoice::Light;
const DARK: ThemeChoice = ThemeChoice::Dark;

fn options(lang: Lang, theme: ThemeChoice) -> Options {
    Options {
        lang,
        theme,
        settings: recents(),
        ..Options::default()
    }
}

/// Petite fenêtre, interface à 200 %.
fn cramped(lang: Lang) -> Options {
    Options {
        size: [450.0, 300.0],
        ui_scale: 200,
        ..options(lang, LIGHT)
    }
}

fn small(lang: Lang) -> Options {
    Options {
        size: [900.0, 600.0],
        ..options(lang, LIGHT)
    }
}

#[test]
fn home() {
    let mut shots = SnapshotResults::new();
    App::home(options(Lang::Fr, LIGHT)).snapshot(&mut shots, "home_fr_light");
    App::home(options(Lang::En, DARK)).snapshot(&mut shots, "home_en_dark");
    App::home(cramped(Lang::Fr)).snapshot(&mut shots, "home_fr_200");
    App::home(Options::default()).snapshot(&mut shots, "home_fr_empty");
}

#[test]
fn remote_database() {
    let mut shots = SnapshotResults::new();
    let mut app = App::home(options(Lang::Fr, LIGHT));
    app.click("Base distante…");
    app.snapshot(&mut shots, "remote_fr_light");
}

#[test]
fn editor_with_nothing_selected() {
    let mut shots = SnapshotResults::new();
    App::shop(options(Lang::En, LIGHT)).snapshot(&mut shots, "editor_root_en_light");
    App::shop(small(Lang::Fr)).snapshot(&mut shots, "editor_root_fr_small");
    App::shop(cramped(Lang::Fr)).snapshot(&mut shots, "editor_root_fr_200");
}

#[test]
fn editor_with_a_system() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, LIGHT, "system_fr_light"),
        (Lang::En, DARK, "system_en_dark"),
    ] {
        let mut app = App::shop(options(lang, theme));
        app.go_to("Commandes");
        app.snapshot(&mut shots, name);
    }
}

#[test]
fn editor_with_a_class() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, DARK, "class_fr_dark"),
        (Lang::En, LIGHT, "class_en_light"),
    ] {
        let mut app = App::shop(options(lang, theme));
        app.go_to("Commande");
        app.snapshot(&mut shots, name);
    }
}

#[test]
fn export() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, LIGHT, "export_fr_light"),
        (Lang::En, DARK, "export_en_dark"),
    ] {
        let mut app = App::shop(options(lang, theme));
        app.shortcut(egui::Modifiers::COMMAND, egui::Key::E);
        app.snapshot(&mut shots, name);
    }
}

#[test]
fn search_and_shortcuts() {
    let mut shots = SnapshotResults::new();
    let mut app = App::shop(options(Lang::Fr, LIGHT));
    app.shortcut(egui::Modifiers::COMMAND, egui::Key::P);
    app.field("Rechercher").type_text("co");
    app.snapshot(&mut shots, "search_fr_light");
    app.key(egui::Key::Escape);
    app.key(egui::Key::F1);
    app.snapshot(&mut shots, "shortcuts_fr_light");
}

/// Une transaction d'IA à relire, en désaccord avec la version principale.
fn submitted(lang: Lang, theme: ThemeChoice) -> App {
    submitted_in(options(lang, theme))
}

fn submitted_in(options: Options) -> App {
    let mut app = App::shop(options);
    ai::submit_returns(&app);
    ai::edit_main(&app, |p| ai::rename(p, "Paiement", "Encaissement"));
    app.wait_until("announced", |a| {
        !a.harness
            .state()
            .editor()
            .unwrap()
            .session
            .transactions()
            .is_empty()
    });
    app.wait_until("reloaded", |a| {
        a.project().systems().any(|s| s.name == "Encaissement")
    });
    app.wait_until_idle();
    app
}

#[test]
fn transaction_waiting_for_review() {
    let mut shots = SnapshotResults::new();
    let mut app = submitted(Lang::Fr, LIGHT);
    app.snapshot(&mut shots, "submitted_fr_light");
    app.click_containing("1 transaction à relire");
    app.snapshot(&mut shots, "version_menu_fr_light");
}

#[test]
fn review() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, LIGHT, "review_fr_light"),
        (Lang::En, DARK, "review_en_dark"),
    ] {
        let mut app = submitted(lang, theme);
        app.click(lang.tr("notice.review"));
        app.until_button(lang.tr("review.apply"));
        app.snapshot(&mut shots, name);
        app.choose(lang.tr("review.take_transaction"));
        app.snapshot(&mut shots, &format!("{name}_settled"));
    }
}

#[test]
fn editor_in_a_transaction() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, LIGHT, "transaction_fr_light"),
        (Lang::En, DARK, "transaction_en_dark"),
    ] {
        let mut app = submitted(lang, theme);
        app.click(lang.tr("notice.review"));
        app.until_button(lang.tr("review.apply"));
        app.wait_until_idle();
        app.click_containing("Retours, ");
        app.wait_until("opened", App::in_transaction);
        app.harness.step();
        app.snapshot(&mut shots, name);
    }
}

#[test]
fn history() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, DARK, "history_fr_dark"),
        (Lang::En, LIGHT, "history_en_light"),
    ] {
        let mut app = submitted(lang, theme);
        app.click(lang.tr("notice.review"));
        app.until_button(lang.tr("review.apply"));
        app.wait_until_idle();
        app.choose(lang.tr("review.take_transaction"));
        app.click(lang.tr("review.apply"));
        app.wait_until("applied", |a| {
            a.project().systems().any(|s| s.name == "Retours")
        });
        app.wait_until_idle();
        app.click(lang.tr("bar.more"));
        app.click(lang.tr("version.history"));
        app.wait_until("history read", |a| a.has("Noé"));
        let applied = lang.tr("notice.applied");
        app.wait_until("notice gone", |a| !a.has(applied));
        // Les identifiants sont tirés au sort.
        let id = |x, y| egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(66.0, 15.0));
        let ids = [id(884.0, 414.0), id(884.0, 468.0)];
        app.snapshot_without(&mut shots, name, &ids);
        app.click_containing("Noé");
        // Le détail est calculé hors du fil d'interface : sur une machine chargée, il arrive
        // quelques images plus tard.
        app.wait_until("detail read", |a| a.has("Boutique en ligne / Encaissement"));
        app.wait_until_idle();
        let ids = [id(880.0, 349.0)];
        app.snapshot_without(&mut shots, &format!("{name}_detail"), &ids);
    }
}

#[test]
fn connect_an_ai() {
    let mut shots = SnapshotResults::new();
    let mut app = App::shop(options(Lang::Fr, LIGHT));
    app.click("Plus d'actions");
    app.click("Connecter une IA…");
    // Les chemins dépendent de la machine : seul le haut de la fenêtre est comparable.
    assert!(app.has("L'IA peut appliquer elle-même"));
    app.key(egui::Key::Escape);
    app.click(app_version_name());
    app.click("Nouvelle transaction…");
    app.snapshot(&mut shots, "new_transaction_fr_light");
}

fn app_version_name() -> &'static str {
    "Version, Principale"
}

#[test]
fn transactions_in_a_small_window() {
    let mut shots = SnapshotResults::new();
    for (options, name) in [(small(Lang::Fr), "small"), (cramped(Lang::Fr), "200")] {
        let mut app = submitted_in(options);
        app.click("Relire");
        app.until_button("Appliquer");
        app.snapshot(&mut shots, &format!("review_fr_{name}"));
        app.key(egui::Key::Escape);
        app.click_containing("1 transaction à relire");
        app.choose("Ajouter les retours de produits");
        app.wait_until("opened", App::in_transaction);
        app.wait_until_idle();
        app.snapshot(&mut shots, &format!("transaction_fr_{name}"));
    }
}

/// La version principale a supprimé ce dont la transaction a besoin, et modifié ce qu'elle supprime.
#[test]
fn review_of_disputed_deletions() {
    let mut shots = SnapshotResults::new();
    let mut app = App::shop(options(Lang::Fr, LIGHT));
    ai::submit_returns(&app);
    ai::edit_main(&app, |p| ai::rename(p, "Notifications", "Alertes"));
    ai::edit_main(&app, |p| ai::delete(p, "Paiement"));
    app.wait_until("announced", |a| a.has("est prête à relire"));
    app.wait_until("reloaded", |a| {
        !a.project().systems().any(|s| s.name == "Paiement")
    });
    app.wait_until_idle();
    app.click("Relire");
    app.until_button("Appliquer");
    app.snapshot(&mut shots, "review_fr_deletions");
}

/// Ce que la transaction supprime reste dessiné, et se lit sans se modifier.
#[test]
fn deletions_of_a_transaction() {
    let mut shots = SnapshotResults::new();
    for (lang, theme, name) in [
        (Lang::Fr, LIGHT, "transaction_removed_fr_light"),
        (Lang::En, DARK, "transaction_removed_en_dark"),
    ] {
        let mut app = submitted(lang, theme);
        app.click(lang.tr("notice.review"));
        app.until_button(lang.tr("review.apply"));
        app.wait_until_idle();
        app.click_containing("/ Notifications, ");
        app.wait_until("opened", App::in_transaction);
        app.wait_until("shown", |a| a.has(lang.tr("inspector.removed")));
        app.snapshot(&mut shots, name);
    }
}
