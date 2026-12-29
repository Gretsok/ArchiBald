//! Temps CPU par image d'un très grand graphe. À lancer en release :
//! `cargo test --release -p archibald-canvas --test performance -- --ignored --nocapture`
//! `NODES=5000` mesure un graphe plus grand que les mille nœuds d'origine.

mod common;

use archibald_core::*;
use common::{Host, Shop};
use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
use std::time::{Duration, Instant};

const COLUMNS: usize = 40;

fn node_count() -> usize {
    let asked = std::env::var("NODES").ok().and_then(|n| n.parse().ok());
    asked.unwrap_or(1000)
}

/// Pour mille nœuds : 800 systèmes, 200 classes, 2 000 dépendances et des flèches de type.
fn large() -> (Project, Vec<NodeId>) {
    let count = node_count();
    let system_count = count * 4 / 5;
    let mut s = Shop::empty("Racine");
    let root = s.root;
    let place = |i: usize| ((i % COLUMNS) as f32 * 360.0, (i / COLUMNS) as f32 * 280.0);
    let systems: Vec<SystemId> = (0..system_count)
        .map(|i| {
            s.system(
                root,
                &format!("Système {i}"),
                "Une description courte.",
                place(i),
            )
        })
        .collect();
    let mut seed = 7_usize;
    let mut random = |n: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) % n
    };
    for i in 0..count * 2 {
        // Surtout des voisins, parfois un système lointain.
        let from = i % systems.len();
        let far = random(20) == 0;
        let to = match far {
            true => random(systems.len()),
            false => (from + 1 + random(3) + COLUMNS * random(3)) % systems.len(),
        };
        if to != from {
            s.link(systems[from], systems[to], "utilise");
        }
    }
    let classes: Vec<ClassId> = (system_count..count)
        .map(|i| s.class(root, &format!("Classe{i}"), place(i), true))
        .collect();
    for (i, class) in classes.iter().enumerate() {
        s.attribute(*class, "a", TypeRef::External("u32".into()), Passing::Copy);
        let next = classes[(i + 1) % classes.len()];
        s.attribute(*class, "suivante", TypeRef::Class(next), Passing::Reference);
        s.method(
            *class,
            "calcule",
            &[("x", TypeRef::External("f32".into()))],
            TypeRef::Class(next),
        );
    }
    let nodes = systems.iter().map(|id| NodeId::System(*id));
    let nodes = nodes
        .chain(classes.iter().map(|id| NodeId::Class(*id)))
        .collect();
    (s.project(), nodes)
}

struct Bench {
    ctx: egui::Context,
    host: Host,
    time: f64,
}

impl Bench {
    fn new(project: Project) -> Self {
        let ctx = egui::Context::default();
        archibald_canvas::theme::install_theme(&ctx);
        Bench {
            ctx,
            host: Host::new(project),
            time: 0.0,
        }
    }

    /// Interface et tessellation, hors carte graphique.
    fn frame(&mut self, events: Vec<Event>) -> Duration {
        self.time += 1.0 / 60.0;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0))),
            time: Some(self.time),
            events,
            ..RawInput::default()
        };
        let start = Instant::now();
        let output = self.ctx.run_ui(input, |ui| self.host.ui(ui));
        std::hint::black_box(self.ctx.tessellate(output.shapes, output.pixels_per_point));
        start.elapsed()
    }

    fn measure(&mut self, name: &str, events: impl FnMut(&mut Host, usize) -> Vec<Event>) {
        self.measure_frames(name, 120, events);
    }

    fn measure_frames(
        &mut self,
        name: &str,
        frames: usize,
        mut events: impl FnMut(&mut Host, usize) -> Vec<Event>,
    ) {
        let mut times: Vec<Duration> = (0..frames)
            .map(|i| {
                let events = events(&mut self.host, i);
                self.frame(events)
            })
            .collect();
        times.sort();
        let ms = |q: f64| times[((frames - 1) as f64 * q).round() as usize].as_secs_f64() * 1000.0;
        println!(
            "{name:<32} médiane {:6.2} ms   95 % {:6.2} ms   max {:6.2} ms",
            ms(0.5),
            ms(0.95),
            ms(1.0)
        );
    }
}

#[test]
#[ignore = "mesure, à lancer en release"]
fn a_thousand_nodes() {
    let (project, nodes) = large();
    let root = project.root();

    // Animations permises : à l'ouverture, les mille cartes apparaissent en cascade.
    let mut opening = Bench::new(project.clone());
    opening.host.motion = true;
    opening.frame(Vec::new());
    // Une quarantaine d'images : la durée de la cascade et du ressort.
    opening.measure_frames("ouverture animée, tout visible", 40, |_, _| Vec::new());

    let mut bench = Bench::new(project);
    println!("première image : {:?}", bench.frame(Vec::new()));
    println!("deuxième image : {:?}", bench.frame(Vec::new()));
    let wiggle = |i: usize| pos2(960.0 + (i % 40) as f32 * 5.0, 540.0 + (i % 7) as f32);
    bench.measure("tout visible, survol", |_, i| {
        vec![Event::PointerMoved(wiggle(i))]
    });
    bench.measure("tout visible, zoom continu", |host, i| {
        host.canvas.set_zoom(root, 0.1 + i as f32 * 0.002);
        Vec::new()
    });
    bench.host.canvas.reveal_node(root, nodes[420]);
    bench.host.canvas.set_zoom(root, 1.0);
    bench.frame(Vec::new());
    bench.measure("100 %, immobile", |_, _| Vec::new());
    bench.measure("100 %, survol", |_, i| vec![Event::PointerMoved(wiggle(i))]);
    bench.host.canvas.set_zoom(root, 0.6);
    bench.measure("60 %, survol", |_, i| vec![Event::PointerMoved(wiggle(i))]);

    for (name, zoom) in [
        ("glisser un nœud à 100 %", 1.0),
        ("glisser un nœud de loin", 0.2),
    ] {
        bench.host.canvas.reveal_node(root, nodes[420]);
        bench.host.canvas.set_zoom(root, zoom);
        bench.frame(Vec::new());
        let at = pos2(960.0, 540.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        bench.frame(vec![Event::PointerMoved(at)]);
        bench.frame(vec![button(true)]);
        bench.measure(name, |_, i| {
            vec![Event::PointerMoved(at + vec2(i as f32 * 3.0, i as f32))]
        });
        let drop = bench.frame(vec![button(false)]);
        println!(
            "  relâchement {drop:?}, image suivante {:?}",
            bench.frame(Vec::new())
        );
    }
}

/// Comme ci-dessus, animations et effets permis : le régime réel de l'application.
#[test]
#[ignore = "mesure, à lancer en release"]
fn a_thousand_nodes_in_motion() {
    let (project, nodes) = large();
    let root = project.root();
    let mut bench = Bench::new(project);
    bench.host.motion = true;
    bench.host.effects = archibald_canvas::EffectsIntensity::Generous;
    let settle = |bench: &mut Bench| {
        for _ in 0..90 {
            bench.frame(Vec::new());
        }
    };
    settle(&mut bench);
    bench.measure("animé, tout visible, repos", |_, _| Vec::new());
    for (name, zoom) in [("100 %", 1.0), ("60 %", 0.6), ("20 %", 0.2)] {
        bench.host.canvas.reveal_node(root, nodes[420]);
        bench.host.canvas.set_zoom(root, zoom);
        settle(&mut bench);
        bench.measure(&format!("animé, {name}, repos"), |_, _| Vec::new());
        let at = pos2(960.0, 540.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        bench.frame(vec![Event::PointerMoved(at)]);
        bench.frame(vec![button(true)]);
        bench.measure(&format!("animé, {name}, glisser"), |_, i| {
            vec![Event::PointerMoved(at + vec2(i as f32 * 3.0, i as f32))]
        });
        bench.frame(vec![button(false)]);
        bench.measure_frames(&format!("animé, {name}, après la pose"), 30, |_, _| {
            Vec::new()
        });
    }
    // Tout sélectionner, puis déplacer les mille cartes ensemble.
    bench.host.canvas.set_zoom(root, 0.35);
    bench.host.canvas.selection.nodes = nodes.iter().copied().collect();
    settle(&mut bench);
    let at = pos2(960.0, 540.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    bench.frame(vec![Event::PointerMoved(at)]);
    bench.frame(vec![button(true)]);
    bench.measure_frames("animé, mille cartes tenues", 60, |_, i| {
        vec![Event::PointerMoved(at + vec2(i as f32 * 3.0, i as f32))]
    });
    bench.frame(vec![button(false)]);
    bench.measure_frames("animé, mille cartes posées", 30, |_, _| Vec::new());
}

/// Mille points d'entrée, puis mille points de sortie : l'encoche ne doit rien coûter de plus que
/// la pointe.
#[test]
#[ignore = "mesure, à lancer en release"]
fn a_thousand_exit_points() {
    for (name, kind) in [("tâches", SystemKind::Task), ("fichiers", SystemKind::File)] {
        let mut s = Shop::empty("Racine");
        let root = s.root;
        let place = |i: usize| ((i % COLUMNS) as f32 * 360.0, (i / COLUMNS) as f32 * 280.0);
        let nodes: Vec<SystemId> = (0..1000)
            .map(|i| s.kind(root, kind, &format!("Nœud {i}"), place(i)))
            .collect();
        for i in 1..nodes.len() {
            s.link(nodes[i - 1], nodes[i], "");
        }
        let mut bench = Bench::new(s.project());
        bench.frame(Vec::new());
        let wiggle = |i: usize| pos2(960.0 + (i % 40) as f32 * 5.0, 540.0 + (i % 7) as f32);
        for zoom in [0.1, 0.35, 1.0] {
            bench.host.canvas.set_zoom(root, zoom);
            bench.frame(Vec::new());
            bench.measure(&format!("{name}, zoom {zoom}, survol"), |_, i| {
                vec![Event::PointerMoved(wiggle(i))]
            });
        }
    }
}
