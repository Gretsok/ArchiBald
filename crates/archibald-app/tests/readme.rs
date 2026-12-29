//! Les images du README, tirées de l'application elle-même, en anglais et en français.
//!
//! Ignoré par défaut. Pour régénérer `docs/images/<langue>/*.png` après un changement visible :
//!
//! ```text
//! UPDATE_SNAPSHOTS=1 cargo test -p archibald-app --test readme -- --ignored
//! ```
//!
//! puis regarder les images. Sans `UPDATE_SNAPSHOTS`, le test dit si elles sont encore à jour.

mod common;

use archibald_app::{
    action::Action,
    settings::{Motion, ThemeChoice},
};
use archibald_core::{
    Class, ClassKind, Command, Dependency, DependencyId, Entity, HttpMethod, IoDirection, IoValue,
    IoValueId, MetadataContent, MetadataField, MetadataFieldId, MetadataKind, MetadataOption,
    MetadataOptionId, MetadataScope, MetadataValue, Passing, Position, Project, System, SystemId,
    SystemKind, TypeRef, TypeSpec, Workspace,
};
use archibald_i18n::Lang;
use archibald_store::{Signature, TransactionId};
use common::{
    App, Options, ai,
    demo::{Builder, external, of_class},
};
use egui_kittest::{SnapshotOptions, SnapshotResults};
use std::path::PathBuf;

/// Le texte dans la langue de l'image.
fn tr(lang: Lang, fr: &'static str, en: &'static str) -> &'static str {
    match lang {
        Lang::Fr => fr,
        Lang::En => en,
    }
}

/// Un service de streaming musical : assez de systèmes pour un vrai plan, une classe typée depuis un
/// autre système, des métadonnées, et une description oubliée pour montrer les diagnostics.
fn music(lang: Lang) -> Project {
    let t = |fr, en| tr(lang, fr, en);
    let mut b = Builder(Workspace::new(Project::new(t(
        "Streaming musical",
        "Music streaming",
    ))));
    let root = b.0.project().root();

    let layer = MetadataFieldId::new();
    let layers: Vec<_> = [
        t("Interface", "Interface"),
        t("Domaine", "Domain"),
        t("Infrastructure", "Infrastructure"),
    ]
    .map(|label| MetadataOption {
        id: MetadataOptionId::new(),
        label: label.into(),
    })
    .into();
    let (interface, domain, infrastructure) = (layers[0].id, layers[1].id, layers[2].id);
    b.create(MetadataField {
        id: layer,
        owner: root,
        name: t("Couche", "Layer").into(),
        description: t(
            "Où se place ce système dans l'architecture.",
            "Where this system sits in the architecture.",
        )
        .into(),
        kind: MetadataKind::Enumeration(layers),
        scope: MetadataScope::Descendants,
        required: true,
        order: 0,
    });
    let team = MetadataFieldId::new();
    b.create(MetadataField {
        id: team,
        owner: root,
        name: t("Équipe", "Team").into(),
        description: String::new(),
        kind: MetadataKind::FreeText,
        scope: MetadataScope::Descendants,
        required: false,
        order: 1,
    });

    let system = |b: &mut Builder, name, text, at: (f32, f32), option, crew: &str| {
        let id = b.system(root, name, text, at.0, at.1);
        b.create(Entity::MetadataValue(MetadataValue {
            system: id,
            field: layer,
            content: MetadataContent::Option(option),
        }));
        b.create(Entity::MetadataValue(MetadataValue {
            system: id,
            field: team,
            content: MetadataContent::Text(crew.into()),
        }));
        id
    };
    let apps = system(
        &mut b,
        t("Application mobile", "Mobile app"),
        t(
            "Les écrans pour iOS et Android.",
            "The iOS and Android screens.",
        ),
        (360.0, 0.0),
        interface,
        t("Applications", "Apps"),
    );
    let catalog = system(
        &mut b,
        t("Catalogue", "Catalog"),
        t(
            "Artistes, albums et pistes, et comment les trouver.",
            "Artists, albums and tracks, and how to find them.",
        ),
        (0.0, 300.0),
        domain,
        t("Découverte", "Discovery"),
    );
    let playback = system(
        &mut b,
        t("Lecture", "Playback"),
        t(
            "Diffuse l'audio, tient la file d'attente et l'écoute hors ligne.",
            "Streams audio, keeps the queue and plays offline.",
        ),
        (360.0, 300.0),
        domain,
        t("Écoute", "Listening"),
    );
    let picks = system(
        &mut b,
        t("Recommandations", "Recommendations"),
        "",
        (720.0, 300.0),
        domain,
        t("Découverte", "Discovery"),
    );
    let accounts = system(
        &mut b,
        t("Comptes", "Accounts"),
        t(
            "Inscription, connexion et profil.",
            "Sign-up, sign-in and profile.",
        ),
        (0.0, 600.0),
        domain,
        t("Revenus", "Revenue"),
    );
    let plans = system(
        &mut b,
        t("Abonnements", "Subscriptions"),
        t(
            "Formules, essais gratuits et renouvellements.",
            "Plans, free trials and renewals.",
        ),
        (360.0, 600.0),
        domain,
        t("Revenus", "Revenue"),
    );
    let payments = system(
        &mut b,
        t("Paiement", "Payments"),
        t(
            "Le prestataire qui débite les cartes.",
            "The provider that charges cards.",
        ),
        (720.0, 600.0),
        infrastructure,
        t("Revenus", "Revenue"),
    );
    b.link(
        apps,
        catalog,
        t("Parcourir et rechercher", "Browse and search"),
    );
    b.link(
        apps,
        playback,
        t(
            "Lancer et contrôler la lecture",
            "Start and control playback",
        ),
    );
    b.link(
        apps,
        picks,
        t("Afficher les suggestions", "Show suggestions"),
    );
    b.link(
        playback,
        catalog,
        t("Trouver l'audio d'une piste", "Find a track's audio"),
    );
    b.link(
        playback,
        plans,
        t("Vérifier les droits d'écoute", "Check listening rights"),
    );
    b.link(
        picks,
        playback,
        t("Savoir ce qui a été écouté", "Know what was played"),
    );
    for (id, kind) in [
        (apps, SystemKind::Application),
        (plans, SystemKind::Application),
        (payments, SystemKind::External),
    ] {
        let mut system = b.0.project().system(id).unwrap().clone();
        system.kind = kind;
        b.0.execute(Command::Update(system.into())).unwrap();
    }
    let domain = MetadataValue {
        system: plans,
        field: layer,
        content: MetadataContent::Option(domain),
    };
    subscriptions(&mut b, lang, &domain, accounts, payments);

    let track = b.class(
        catalog,
        t("Piste", "Track"),
        t("Un morceau d'un album.", "A song from an album."),
        0.0,
        0.0,
    );
    b.attribute(track, t("titre", "title"), external("String"), "");
    b.attribute(track, t("duree", "duration"), external("Duration"), "");
    b.attribute(
        track,
        "audio",
        external("Url"),
        t(
            "Fichier compressé, servi par le CDN.",
            "Compressed file, served by the CDN.",
        ),
    );

    let player = b.class(
        playback,
        t("Lecteur", "Player"),
        t(
            "Joue une piste à la fois, sans blanc entre deux.",
            "Plays one track at a time, with no gap in between.",
        ),
        0.0,
        0.0,
    );
    let queue = b.class(
        playback,
        t("FileDAttente", "Queue"),
        t(
            "Les pistes à venir, dans l'ordre.",
            "Upcoming tracks, in order.",
        ),
        480.0,
        0.0,
    );
    let download = b.class(
        playback,
        t("Telechargement", "Download"),
        t(
            "Une piste gardée pour l'écoute hors ligne.",
            "A track kept for offline listening.",
        ),
        240.0,
        330.0,
    );
    b.attribute(
        player,
        t("file", "queue"),
        of_class(queue, Passing::Copy),
        "",
    );
    b.attribute(player, "position", external("Duration"), "");
    b.attribute(
        player,
        "volume",
        external("f32"),
        t("Entre 0 et 1.", "Between 0 and 1."),
    );
    let play = b.method(
        player,
        t("lire", "play"),
        t(
            "Démarre ou reprend la lecture.",
            "Starts or resumes playback.",
        ),
    );
    b.parameter(
        play,
        t("piste", "track"),
        of_class(track, Passing::Reference),
    );
    b.returns(
        play,
        external(t("Result<(), ErreurLecture>", "Result<(), PlaybackError>")),
    );
    b.method(player, "pause", "");
    let seek = b.method(player, t("aller_a", "seek"), "");
    b.parameter(seek, "position", external("Duration"));

    b.attribute(
        queue,
        t("courante", "current"),
        of_class(track, Passing::Reference),
        "",
    );
    b.attribute(
        queue,
        t("suivantes", "upcoming"),
        TypeSpec {
            ty: TypeRef::List(Box::new(TypeRef::Class(track))),
            passing: Passing::Unspecified,
        },
        "",
    );
    b.attribute(queue, t("aleatoire", "shuffle"), external("bool"), "");
    let add = b.method(queue, t("ajouter", "add"), "");
    b.parameter(
        add,
        t("piste", "track"),
        of_class(track, Passing::Reference),
    );
    let next = b.method(
        queue,
        t("suivante", "next"),
        t("Passe à la piste suivante.", "Moves on to the next track."),
    );
    b.returns(next, external(t("Option<Piste>", "Option<Track>")));

    b.attribute(
        download,
        t("piste", "track"),
        of_class(track, Passing::Reference),
        "",
    );
    b.attribute(download, t("progression", "progress"), external("f32"), "");
    b.attribute(
        download,
        t("expire_le", "expires_at"),
        external("DateTime"),
        t(
            "Un abonnement actif la prolonge.",
            "An active subscription renews it.",
        ),
    );
    b.0.project().clone()
}

/// L'intérieur du service d'abonnements : un nœud de chaque genre, ou presque.
fn subscriptions(
    b: &mut Builder,
    lang: Lang,
    layer: &MetadataValue,
    accounts: SystemId,
    payments: SystemId,
) {
    let t = |fr, en| tr(lang, fr, en);
    let plans = layer.system;
    let node = |b: &mut Builder, kind, name: &str, at: (f32, f32), fill: &dyn Fn(&mut System)| {
        let mut system = System::new(Some(plans), name, Position::new(at.0, at.1));
        system.kind = kind;
        fill(&mut system);
        let id = system.id;
        b.create(system);
        if kind != SystemKind::Reference {
            b.create(MetadataValue {
                system: id,
                ..layer.clone()
            });
        }
        id
    };
    let subscribe = node(
        b,
        SystemKind::HttpEndpoint,
        t("Souscrire", "Subscribe"),
        (0.0, 0.0),
        &|s| {
            s.description = t("Démarre un essai gratuit.", "Starts a free trial.").into();
            s.http_method = HttpMethod::Post;
            s.route = t("/abonnements", "/subscriptions").into();
            s.output = t("L'abonnement créé.", "The new subscription.").into();
        },
    );
    let renew = node(
        b,
        SystemKind::Task,
        t("Renouveler", "Renew"),
        (0.0, 200.0),
        &|s| {
            s.description = t(
                "Prolonge ce qui arrive à terme.",
                "Extends what is about to end.",
            )
            .into();
            s.schedule = t("chaque nuit à 2 h", "every night at 2 am").into();
            s.recurrence = t("toutes les 24 h", "every 24 hours").into();
            s.output = t("Les abonnements prolongés.", "The renewed subscriptions.").into();
        },
    );
    let open = node(
        b,
        SystemKind::Action,
        t("Ouvrir un abonnement", "Open a subscription"),
        (400.0, 0.0),
        &|s| {
            s.output = t("L'essai gratuit.", "The free trial.").into();
            s.description = t("Crée l'essai d'un compte.", "Creates an account's trial.").into();
            s.comment = t(
                "Un seul essai gratuit par compte.",
                "One free trial per account.",
            )
            .into();
        },
    );
    let charge = node(
        b,
        SystemKind::Action,
        t("Prélever l'échéance", "Charge what is due"),
        (400.0, 200.0),
        &|s| {
            s.description = t(
                "Débite un mois de formule.",
                "Charges one month of the plan.",
            )
            .into();
            s.input = t("Ce qui est échu.", "What is due.").into();
            s.output = t("Payé, ou refusé.", "Paid, or declined.").into();
        },
    );
    for (target, at) in [(accounts, (800.0, 0.0)), (payments, (1200.0, 200.0))] {
        node(b, SystemKind::Reference, "", at, &|s| {
            s.target = Some(target);
        });
    }
    b.link(subscribe, open, "");
    b.link(renew, charge, "");
    b.link(
        open,
        accounts,
        t("Rattacher au compte", "Attach to the account"),
    );

    // Ce qui sort du service, à droite de ce qui le déclenche.
    let debit = node(
        b,
        SystemKind::HttpCall,
        t("Débiter la carte", "Charge the card"),
        (800.0, 200.0),
        &|s| {
            s.http_method = HttpMethod::Post;
            s.description = t("Demande le débit.", "Asks for the charge.").into();
            s.route = "https://api.pay.example/charges".into();
            s.input = t("Le montant et la carte.", "The amount and the card.").into();
            s.output = t("Payé, ou refusé.", "Paid, or declined.").into();
        },
    );
    let exit = |b: &mut Builder, kind, at, [name, text, destination, content]: [&str; 4]| {
        node(b, kind, name, at, &|s| {
            s.description = text.into();
            s.destination = destination.into();
            s.input = content.into();
        })
    };
    let invoice = exit(
        b,
        SystemKind::File,
        (800.0, 420.0),
        [
            t("Écrire la facture", "Write the invoice"),
            t("Une par mois payé.", "One per paid month."),
            t("factures/{mois}.pdf", "invoices/{month}.pdf"),
            t("Le mois payé.", "The month paid."),
        ],
    );
    let started = exit(
        b,
        SystemKind::Message,
        (800.0, -180.0),
        [
            t("Annoncer l'essai", "Announce the trial"),
            t("Pour les autres services.", "For the other services."),
            t("abonnements.ouverts", "subscriptions.opened"),
            t("L'abonnement.", "The subscription."),
        ],
    );
    let warned = exit(
        b,
        SystemKind::Notification,
        (800.0, 600.0),
        [
            t("Prévenir d'un refus", "Report a declined card"),
            t("Avant de couper l'écoute.", "Before playback stops."),
            t("e-mail à l'abonné", "email to the subscriber"),
            t("Comment changer de carte.", "How to change cards."),
        ],
    );
    b.link(open, started, "");
    b.link(charge, debit, "");
    b.link(charge, invoice, "");
    b.link(charge, warned, "");
    b.link(debit, payments, "");

    let data = |b: &mut Builder, kind, name: &str, text: &str, x: f32| {
        let mut class = Class::new(plans, name, Position::new(x, 400.0));
        class.description = text.into();
        class.kind = kind;
        class.attributes_exhaustive = true;
        let id = class.id;
        b.create(class);
        id
    };
    let plan = data(
        b,
        ClassKind::Struct,
        t("Formule", "Plan"),
        t("Ce qu'on propose.", "What is on offer."),
        0.0,
    );
    b.attribute(plan, t("nom", "name"), external("String"), "");
    let prices = TypeRef::Map(
        Box::new(TypeRef::External(t("Devise", "Currency").into())),
        Box::new(TypeRef::External(t("Montant", "Amount").into())),
    );
    b.attribute(
        plan,
        t("prix", "prices"),
        TypeSpec {
            ty: prices,
            passing: Passing::Unspecified,
        },
        "",
    );
    let status = data(
        b,
        ClassKind::Enumeration,
        t("Statut", "Status"),
        t("Où en est un abonnement.", "Where a subscription stands."),
        400.0,
    );
    b.attribute(status, t("Essai", "Trial"), external("Date"), "");
    b.attribute(status, t("Actif", "Active"), TypeSpec::default(), "");
    b.attribute(status, t("Resilie", "Cancelled"), TypeSpec::default(), "");
    b.create(Entity::IoValue(IoValue {
        id: IoValueId::new(),
        owner: open,
        direction: IoDirection::Input,
        name: t("formule", "plan").into(),
        description: String::new(),
        comment: String::new(),
        spec: of_class(plan, Passing::Unspecified),
        order: 0,
    }));
}

/// Ce que Claude propose : les podcasts, et la description qui manquait.
fn submit_podcasts(app: &App, lang: Lang) {
    let id = compose_podcasts(app, lang);
    ai::store(app).submit_transaction(id).unwrap();
}

/// Le même travail, écrit commit par commit et pas encore soumis.
fn compose_podcasts(app: &App, lang: Lang) -> TransactionId {
    let t = |fr, en| tr(lang, fr, en);
    let mut store = ai::store(app);
    let by = Signature {
        author: "Claude".into(),
        by_ai: true,
        message: t("Ajouter les podcasts", "Add podcasts").into(),
    };
    let snapshot = store.begin_transaction(&by).unwrap();
    let id = snapshot.transaction.id;
    let project = &snapshot.project;
    let root = project.root();
    let mut podcasts = System::new(
        Some(root),
        t("Podcasts", "Podcasts"),
        Position::new(1080.0, 300.0),
    );
    podcasts.description = t(
        "Émissions et épisodes, avec la reprise là où on s'est arrêté.",
        "Shows and episodes, resuming where you left off.",
    )
    .into();
    let mut episode = Class::new(podcasts.id, t("Episode", "Episode"), Position::default());
    episode.description = t("Un épisode d'une émission.", "One episode of a show.").into();
    let apps = ai::system(project, t("Application mobile", "Mobile app"));
    let playback = ai::system(project, t("Lecture", "Playback"));
    let mut picks = ai::system(project, t("Recommandations", "Recommendations"));
    picks.description = t(
        "Propose de la musique d'après ce qu'on écoute.",
        "Suggests music based on what you listen to.",
    )
    .into();
    let link = |from, to, text: &str| Dependency {
        id: DependencyId::new(),
        from,
        to,
        description: text.into(),
        linked: Vec::new(),
    };
    let commands = vec![
        Command::Create(podcasts.clone().into()),
        Command::Create(episode.into()),
        Command::Create(
            link(
                apps.id,
                podcasts.id,
                t("Écouter un épisode", "Listen to an episode"),
            )
            .into(),
        ),
        Command::Create(
            link(
                podcasts.id,
                playback.id,
                t("Jouer l'audio d'un épisode", "Play an episode's audio"),
            )
            .into(),
        ),
        Command::Update(picks.into()),
    ];
    let mut workspace = Workspace::new(snapshot.project.clone());
    for (count, command) in (0..).zip(commands) {
        let changes = workspace.execute(command).unwrap();
        store
            .commit_to_transaction(id, count, &changes, &by)
            .unwrap();
    }
    id
}

/// Claude compose les podcasts, et l'application les rejoue : arrêtée en chemin.
fn live(lang: Lang) -> App {
    let mut options = options(lang, ThemeChoice::Light);
    // Animations réduites, les changements arriveraient d'un coup.
    options.settings.motion = Motion::Full;
    let mut app = App::open(options, music(lang));
    // Toute la place au graphe.
    app.perform(Action::ToggleInspector);
    // La liste des transactions doit être connue : celle de Claude sera alors nouvelle.
    app.harness.run_steps(20);
    std::thread::sleep(std::time::Duration::from_millis(100));
    app.harness.run_steps(5);
    compose_podcasts(&app, lang);
    let watch = lang.tr("live.watch");
    app.until_button(watch);
    // Le bouton arrive en glissant : le clic l'attend, et ferme l'avis.
    app.harness.run_steps(60);
    app.button(watch).click();
    app.wait_until("halfway", |a| {
        let replay = a.harness.state().editor().unwrap().replay();
        replay.played_count() == 3
    });
    app.perform(Action::ToggleReplayPause);
    // Le temps que tout se pose, et que les avis s'effacent.
    app.harness.run_steps(300);
    app
}

/// Une modification faite sur le poste d'un collègue, signée de son nom.
fn elsewhere(app: &App, author: &str, command: impl FnOnce(&Project) -> Command) {
    let mut store = ai::store(app);
    let project = store.read_project().unwrap().project;
    let mut workspace = Workspace::new(project.clone());
    let changes = workspace.execute(command(&project)).unwrap();
    let by = Signature {
        author: author.into(),
        by_ai: false,
        message: String::new(),
    };
    store.commit_signed(None, &changes, &by).unwrap();
}

/// Le même projet ouvert par plusieurs personnes : Camille, dans cette fenêtre, applique ce que
/// Claude a proposé, pendant que Léa et Malik travaillent chacun sur leur poste.
fn team(lang: Lang) -> App {
    let t = |fr, en| tr(lang, fr, en);
    let mut app = App::open(options(lang, ThemeChoice::Light), music(lang));
    submit_podcasts(&app, lang);
    app.wait_until("announced", |a| {
        let editor = a.harness.state().editor().unwrap();
        !editor.session.transactions().is_empty()
    });
    app.wait_until_idle();
    app.until_button(lang.tr("notice.review"));
    app.click(lang.tr("notice.review"));
    app.until_button(lang.tr("review.apply"));
    app.click(lang.tr("review.apply"));
    let podcasts = t("Podcasts", "Podcasts");
    app.wait_until("applied", |a| {
        a.project().systems().any(|s| s.name == podcasts)
    });
    app.wait_until_idle();

    elsewhere(&app, "Léa", |project| {
        let mut payments = ai::system(project, t("Paiement", "Payments"));
        payments.description = t(
            "Le prestataire qui débite les cartes, et rembourse sous 14 jours.",
            "The provider that charges cards, and refunds within 14 days.",
        )
        .into();
        Command::Update(payments.into())
    });
    elsewhere(&app, "Malik", |project| {
        let subscriptions = ai::system(project, t("Abonnements", "Subscriptions"));
        let mut invoice = Class::new(
            subscriptions.id,
            t("Facture", "Invoice"),
            Position::default(),
        );
        invoice.description = t(
            "Ce qu'un abonné paie chaque mois.",
            "What a subscriber pays each month.",
        )
        .into();
        Command::Create(invoice.into())
    });
    let invoice = t("Facture", "Invoice");
    app.wait_until("reloaded", |a| {
        a.project().classes().any(|c| c.name == invoice)
    });
    app.wait_until_idle();

    app.menu(lang.tr("bar.more"), lang.tr("version.history"));
    app.wait_until("history read", |a| a.has("Malik"));
    // Le bandeau « appliquée » s'efface ; celui qui annonce le travail de Malik, plus durable,
    // reste dans l'image : c'est ce qu'on voit quand un collègue modifie le projet.
    let applied = lang.tr("notice.applied");
    app.wait_until("notice gone", |a| !a.has(applied));
    app
}

fn options(lang: Lang, theme: ThemeChoice) -> Options {
    Options {
        lang,
        theme,
        // Une fenêtre de 1280 × 800 à 150 % : une image de 1920 × 1200, nette sur un écran dense
        // et lisible une fois réduite par GitHub.
        size: [1280.0, 800.0],
        ui_scale: 150,
        ..Options::default()
    }
}

fn folder(lang: Lang) -> PathBuf {
    let code = tr(lang, "fr", "en");
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("../../docs/images/{code}"))
}

fn picture(app: &mut App, shots: &mut SnapshotResults, lang: Lang, name: &str) {
    app.wait_until_idle();
    app.harness.remove_cursor();
    app.harness.run();
    save(app, shots, lang, name);
}

fn save(app: &mut App, shots: &mut SnapshotResults, lang: Lang, name: &str) {
    let options = SnapshotOptions::new()
        .output_path(folder(lang))
        .threshold(1.5)
        .max_failed_pixels(64);
    app.harness.snapshot_options(name, &options);
    shots.extend(app.harness.take_snapshot_results());
}

#[test]
#[ignore = "régénère les images du README : voir l'en-tête du fichier"]
fn readme_images() {
    let mut shots = SnapshotResults::new();
    for lang in [Lang::En, Lang::Fr] {
        let t = |fr, en| tr(lang, fr, en);

        let mut app = App::open(options(lang, ThemeChoice::Light), music(lang));
        app.go_to(t("Lecture", "Playback"));
        picture(&mut app, &mut shots, lang, "overview");

        let mut app = App::open(options(lang, ThemeChoice::Light), music(lang));
        app.go_to(t("Ouvrir un abonnement", "Open a subscription"));
        app.key(egui::Key::F);
        picture(&mut app, &mut shots, lang, "nodes");

        let mut app = App::open(options(lang, ThemeChoice::Dark), music(lang));
        app.go_to(t("Lecteur", "Player"));
        // La recherche centre la classe choisie ; F cadre tout le système.
        app.key(egui::Key::F);
        picture(&mut app, &mut shots, lang, "classes");

        let mut app = App::open(options(lang, ThemeChoice::Light), music(lang));
        submit_podcasts(&app, lang);
        // Le bandeau qui annonce la transaction ne paraît qu'une fois la liste relue par le fil
        // de la base.
        app.wait_until("announced", |a| {
            let editor = a.harness.state().editor().unwrap();
            !editor.session.transactions().is_empty()
        });
        app.wait_until_idle();
        app.until_button(lang.tr("notice.review"));
        app.click(lang.tr("notice.review"));
        app.until_button(lang.tr("review.apply"));
        picture(&mut app, &mut shots, lang, "review");

        // Une lecture en pause n'est jamais au repos : pas d'attente.
        let mut app = live(lang);
        app.harness.remove_cursor();
        app.harness.run_steps(50);
        save(&mut app, &mut shots, lang, "live");

        let mut app = App::open(options(lang, ThemeChoice::Dark), music(lang));
        app.shortcut(egui::Modifiers::COMMAND, egui::Key::E);
        picture(&mut app, &mut shots, lang, "export");

        // Les identifiants des commits sont tirés au sort : cette image diffère à chaque passage,
        // elle n'est donc prise que pour être régénérée, puis regardée.
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            let mut app = team(lang);
            picture(&mut app, &mut shots, lang, "team");
        }
    }
}
