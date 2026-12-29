//! Mise en page d'un nœud en unités du graphe : lignes de texte déjà coupées, filets et taille.
//! Faite une fois à l'échelle 1, elle reste identique à tous les zooms.

use crate::{
    content::{
        ClassBody, InputOrOutput, MethodContent, NodeBody, NodeContent, NodeKind, Notes,
        SystemBody, TypedMember,
    },
    geometry::snap_up,
    glyph::Icon,
};
use archibald_core::{ClassKind, EntityId, Passing, SystemKind};
use archibald_i18n::Lang;
use egui::emath::{Pos2, Rect, Vec2, pos2, vec2};

/// Hauteur à laquelle une flèche de type vise l'entête d'une classe : le milieu de son nom.
pub const CLASS_NAME_MIDDLE: f32 = 20.0;
/// Côté du cadenas dans l'angle d'un système.
pub const PADLOCK_SIZE: f32 = 14.0;
/// Marges d'une carte de système, et hauteur d'une ligne de son nom.
pub const SYSTEM_PAD: f32 = 18.0;
pub const SYSTEM_TOP: f32 = 16.0;
pub const SYSTEM_NAME_LINE: f32 = 22.0;
const SYSTEM_BOTTOM: f32 = 12.0;
const SYSTEM_WIDTH: (f32, f32) = (200.0, 280.0);
const CLASS_PAD: f32 = 14.0;
const CLASS_TOP: f32 = 10.0;
const CLASS_WIDTH: (f32, f32) = (176.0, 352.0);
const MAX_METADATA: usize = 3;
/// Actions montrées sur leur système, au plus.
const MAX_ACTIONS: usize = 3;
/// Hauteur d'une ligne de membre (attribut, méthode, paramètre) d'une classe.
pub const MEMBER_LINE: f32 = 18.0;
/// Hauteur de la bande hachurée en tête d'un système externe.
pub const EXTERNAL_BAND: f32 = 10.0;
/// Profondeur de la pointe d'un point d'entrée, et marge de texte qu'elle prend à droite.
pub const ARROW_DEPTH: f32 = 19.0;
const ARROW_ROOM: f32 = 30.0;
/// Profondeur de l'encoche d'un point de sortie, et marge de texte qu'elle prend à gauche.
pub const NOTCH_DEPTH: f32 = 18.0;
const NOTCH_ROOM: f32 = 32.0;
/// Marges des feuilles : actions, points d'entrée ou de sortie, références.
const LEAF_PAD: f32 = 16.0;
const LEAF_TOP: f32 = 14.0;
/// Diamètre de la pastille d'un point d'entrée ou de sortie.
const PILL: f32 = 24.0;
/// Largeur minimale de la colonne des intitulés « → entrée », « ← sortie ».
const IO_LABEL_WIDTH: f32 = 54.0;
/// Caractères montrés, au plus, d'une entrée ou d'une sortie décrite en texte libre.
const IO_TEXT_LENGTH: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Sans,
    Medium,
    /// Mise en valeur (demi-gras).
    Strong,
    /// Étiquette de genre : demi-gras, capitales, lettres un peu espacées.
    Label,
    /// Noms des nœuds, dans la police des titres.
    Title,
    Mono,
}

/// Espacement des lettres d'une étiquette, en fraction du corps.
pub const LABEL_SPACING: f32 = 0.06;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ink,
    Soft,
    /// Type défini dans le projet.
    ProjectType,
    /// Points d'entrée.
    Entry,
    /// Points de sortie.
    Exit,
}

/// Police, couleur, corps et hauteur de ligne d'un texte : ils se choisissent toujours ensemble.
#[derive(Clone, Copy)]
struct TextStyle {
    face: Face,
    tone: Tone,
    size: f32,
    line: f32,
}

const fn style(face: Face, tone: Tone, size: f32, line: f32) -> TextStyle {
    TextStyle {
        face,
        tone,
        size,
        line,
    }
}

const SYSTEM_NAME: TextStyle = style(Face::Title, Tone::Ink, 17.0, SYSTEM_NAME_LINE);
const CLASS_NAME: TextStyle = style(Face::Title, Tone::Ink, 15.0, 20.0);
const LEAF_NAME: TextStyle = style(Face::Title, Tone::Ink, 14.0, 20.0);
const REFERENCE_NAME: TextStyle = style(Face::Title, Tone::Ink, 15.0, 20.0);
const KIND_LABEL: TextStyle = style(Face::Label, Tone::Soft, 10.5, 15.0);
/// Texte secondaire sur une ligne : précisions, valeurs, « + 2 autres ».
const DETAIL: TextStyle = style(Face::Sans, Tone::Soft, 12.0, 18.0);
const FOOTER: TextStyle = style(Face::Sans, Tone::Soft, 12.0, 16.0);
/// Description d'une feuille.
const LEAF_DESCRIPTION: TextStyle = style(Face::Sans, Tone::Soft, 12.0, 17.0);
const HTTP_METHOD: TextStyle = style(Face::Mono, Tone::Ink, 12.0, 20.0);
/// Valeurs typées d'une entrée ou d'une sortie.
const IO_VALUES: TextStyle = style(Face::Mono, Tone::Ink, 11.5, 18.0);
/// « implémente … », sous le nom d'une classe.
const IMPLEMENTS: TextStyle = style(Face::Sans, Tone::Soft, 11.5, 18.0);
/// Membres d'une classe.
const MEMBER: TextStyle = style(Face::Mono, Tone::Soft, 12.0, MEMBER_LINE);

impl TextStyle {
    const fn toned(self, tone: Tone) -> Self {
        Self { tone, ..self }
    }

    fn width(self, text: &str, m: &mut dyn Measure) -> f32 {
        m.width(text, self.face, self.size)
    }

    fn elide(self, text: &str, max: f32, m: &mut dyn Measure) -> (String, bool) {
        elide(text, self.face, self.size, max, m)
    }
}

/// Icône posée dans un nœud, en unités du graphe depuis son coin haut-gauche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedIcon {
    pub icon: Icon,
    pub rect: Rect,
    pub tone: Tone,
}

/// Pastille pleine d'un point d'entrée ou de sortie, portant son icône.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub center: Pos2,
    pub radius: f32,
    pub icon: Icon,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub text: String,
    pub face: Face,
    pub tone: Tone,
}

impl Span {
    fn new(text: impl Into<String>, face: Face, tone: Tone) -> Self {
        Self {
            text: text.into(),
            face,
            tone,
        }
    }

    fn mono(text: impl Into<String>, tone: Tone) -> Self {
        Self::new(text, Face::Mono, tone)
    }
}

/// Une ligne de texte, positionnée depuis le coin haut-gauche du nœud.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub height: f32,
    pub spans: Vec<Span>,
}

/// Filet horizontal, à cette hauteur de la carte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Separator {
    Plain(f32),
    /// En tirets : ce qui suit est un résumé (entrée, sortie d'une action).
    Dashed(f32),
    /// Fin d'une liste exhaustive.
    ClosedList(f32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeLayout {
    pub size: Vec2,
    pub lines: Vec<Line>,
    pub separators: Vec<Separator>,
    /// Hauteur de l'entête d'une classe.
    pub header: f32,
    /// Bandes verticales cliquables : attributs, méthodes, paramètres sur leur propre ligne.
    pub rows: Vec<(EntityId, f32, f32)>,
    /// Hauteur d'où part la flèche de type de chaque membre.
    pub anchors: Vec<(EntityId, f32)>,
    /// Ligne « contenu » d'un système.
    pub footer: f32,
    /// Une partie du texte n'a pas tenu.
    pub elided: bool,
    pub icons: Vec<PlacedIcon>,
    pub pill: Option<Pill>,
    /// Puce de la méthode d'un endpoint ou d'un appel HTTP.
    pub method_chip: Option<Rect>,
}

impl NodeLayout {
    pub fn row_at(&self, y: f32) -> Option<EntityId> {
        let row = self
            .rows
            .iter()
            .find(|(_, top, bottom)| (*top..*bottom).contains(&y));
        row.map(|(id, ..)| *id)
    }

    pub fn anchor(&self, member: EntityId) -> Option<f32> {
        let found = self.anchors.iter().find(|(id, _)| *id == member);
        found.map(|(_, y)| *y)
    }
}

/// Largeur des caractères, fournie par les polices ou par les tests.
pub trait Measure {
    /// Avance de `c` pour une taille de police de 1.
    fn advance(&mut self, face: Face, c: char) -> f32;

    fn width(&mut self, text: &str, face: Face, size: f32) -> f32 {
        text.chars().map(|c| self.advance(face, c)).sum::<f32>() * size
    }
}

/// Premiers caractères de `chars` qui tiennent dans `max` à côté d'un « … ».
fn fit_beside_ellipsis(
    chars: impl Iterator<Item = char>,
    face: Face,
    size: f32,
    max: f32,
    m: &mut dyn Measure,
) -> Vec<char> {
    let mut room = max - m.advance(face, '…') * size;
    let fits = |c: &char| {
        room -= m.advance(face, *c) * size;
        room >= 0.0
    };
    chars.take_while(fits).collect()
}

/// Coupe `text` pour tenir dans `max`, avec « … » à la fin. Vrai si le texte a été coupé.
pub fn elide(text: &str, face: Face, size: f32, max: f32, m: &mut dyn Measure) -> (String, bool) {
    if m.width(text, face, size) <= max {
        return (text.to_owned(), false);
    }
    let kept = fit_beside_ellipsis(text.chars(), face, size, max, m);
    let start: String = kept.into_iter().collect();
    (format!("{}…", start.trim_end()), true)
}

/// Comme [`elide`], mais garde la fin : « … › Finances › Comptabilité ».
fn elide_start(text: &str, face: Face, size: f32, max: f32, m: &mut dyn Measure) -> (String, bool) {
    if m.width(text, face, size) <= max {
        return (text.to_owned(), false);
    }
    let kept = fit_beside_ellipsis(text.chars().rev(), face, size, max, m);
    let end: String = kept.into_iter().rev().collect();
    (format!("…{}", end.trim_start()), true)
}

/// Vrai si un identifiant se coupe bien entre ces deux caractères : `Ligne|De|Commande`, `a/|b`.
fn is_hinge(before: char, after: char) -> bool {
    // `{` ouvre une partie variable : `factures/|{mois}`.
    matches!(before, '/' | '_' | '-' | '.' | ':') && (after.is_alphanumeric() || after == '{')
        || before.is_lowercase() && after.is_uppercase()
}

/// Répartit `text` sur `rows` lignes au plus, en coupant aux espaces, sinon entre les mots d'un
/// identifiant, sinon n'importe où.
pub fn wrap(
    text: &str,
    face: Face,
    size: f32,
    max: f32,
    rows: usize,
    m: &mut dyn Measure,
) -> (Vec<String>, bool) {
    let mut lines: Vec<String> = Vec::new();
    let mut rest = text.split_whitespace().collect::<Vec<_>>().join(" ");
    while !rest.is_empty() {
        if lines.len() + 1 == rows {
            let (last, cut) = elide(&rest, face, size, max, m);
            lines.push(last);
            return (lines, cut);
        }
        let mut width = 0.0;
        let mut space = None;
        let mut hinge = None;
        let mut before = ' ';
        let mut end = rest.len();
        for (i, c) in rest.char_indices() {
            if c == ' ' {
                space = Some(i);
            }
            if is_hinge(before, c) {
                hinge = Some(i);
            }
            before = c;
            width += m.advance(face, c) * size;
            if width > max && c != ' ' {
                // Au moins un caractère par ligne, même dans une largeur absurde.
                // Une charnière trop tôt laisserait une ligne presque vide.
                end = space
                    .or(hinge.filter(|h| h * 3 > i))
                    .unwrap_or(i)
                    .max(rest.chars().next().map_or(1, char::len_utf8));
                break;
            }
        }
        let tail = rest[end..].trim_start().to_owned();
        rest.truncate(end);
        lines.push(std::mem::replace(&mut rest, tail).trim_end().to_owned());
    }
    (lines, false)
}

/// « 1 système », « 3 systèmes ».
pub fn count(lang: Lang, one: &'static str, many: &'static str, n: usize) -> String {
    // En français, zéro est au singulier.
    let single = n == 1 || (n == 0 && lang == Lang::Fr);
    lang.tr_with(if single { one } else { many }, &[("n", &n.to_string())])
}

/// Comme [`count`], mais rien pour zéro.
pub fn count_if_any(lang: Lang, one: &'static str, many: &'static str, n: usize) -> Option<String> {
    (n > 0).then(|| count(lang, one, many, n))
}

pub fn layout_node(node: &NodeContent, lang: Lang, m: &mut dyn Measure) -> NodeLayout {
    match &node.body {
        NodeBody::System(body) => match body.kind {
            SystemKind::Action => layout_action(node, body, lang, m),
            SystemKind::Task | SystemKind::HttpEndpoint => layout_entry(node, body, lang, m),
            SystemKind::HttpCall
            | SystemKind::File
            | SystemKind::Message
            | SystemKind::Notification => layout_exit(node, body, lang, m),
            SystemKind::Reference => layout_reference(body, lang, m),
            SystemKind::Standard | SystemKind::Application | SystemKind::External => {
                layout_system(node, body, lang, m)
            }
        },
        NodeBody::Class(body) => layout_class(node, body, lang, m),
    }
}

/// Icône et étiquette (clé de traduction) d'un genre. Rien pour le système classique et la
/// classe : ils sont la référence visuelle, et ce sont les autres qui s'en distinguent.
fn icon_and_label(kind: NodeKind) -> Option<(Icon, &'static str)> {
    Some(match kind {
        NodeKind::System(SystemKind::Standard) | NodeKind::Class(ClassKind::Class) => return None,
        NodeKind::System(SystemKind::Application) => (Icon::Application, "node.kind_application"),
        NodeKind::System(SystemKind::External) => (Icon::External, "node.kind_external"),
        NodeKind::System(SystemKind::Action) => (Icon::Action, "node.kind_action"),
        NodeKind::System(SystemKind::Task) => (Icon::Task, "node.kind_task"),
        NodeKind::System(SystemKind::HttpEndpoint) => (Icon::Endpoint, "node.kind_endpoint"),
        NodeKind::System(SystemKind::HttpCall) => (Icon::HttpCall, "node.kind_http_call"),
        NodeKind::System(SystemKind::File) => (Icon::File, "node.kind_file"),
        NodeKind::System(SystemKind::Message) => (Icon::Message, "node.kind_message"),
        NodeKind::System(SystemKind::Notification) => {
            (Icon::Notification, "node.kind_notification")
        }
        NodeKind::System(SystemKind::Reference) => (Icon::Reference, "node.kind_reference"),
        NodeKind::Class(ClassKind::Struct) => (Icon::Struct, "node.kind_struct"),
        NodeKind::Class(ClassKind::Enumeration) => (Icon::Enum, "node.kind_enum"),
        NodeKind::Class(ClassKind::Interface) => (Icon::Interface, "node.kind_interface"),
        NodeKind::Class(ClassKind::Trait) => (Icon::Trait, "node.kind_trait"),
    })
}

pub fn kind_icon(kind: NodeKind) -> Option<Icon> {
    icon_and_label(kind).map(|(icon, _)| icon)
}

/// Étiquette d'un genre (clé de traduction).
pub fn kind_label(kind: NodeKind) -> Option<&'static str> {
    icon_and_label(kind).map(|(_, label)| label)
}

/// Étiquette d'un genre telle qu'écrite sur sa carte : en capitales.
fn uppercase_label(lang: Lang, kind: NodeKind) -> Option<String> {
    kind_label(kind).map(|key| lang.tr(key).to_uppercase())
}

/// Méthode et route d'un endpoint : « POST /commandes ».
pub fn endpoint_address(body: &SystemBody) -> String {
    let route = body.route_or_root();
    match body.method.verb() {
        Some(method) => format!("{method} {route}"),
        None => route.to_owned(),
    }
}

fn layout_system(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    let icon = kind_icon(node.kind());
    let lead = if icon.is_some() { 26.0 } else { 0.0 };
    let padlock = if body.strict { PADLOCK_SIZE + 8.0 } else { 0.0 };
    let name_width = SYSTEM_NAME.width(&node.name, m) + 2.0 * SYSTEM_PAD + lead + padlock + 2.0;
    let footer = SystemFooter::new(node, body, lang, m);
    let comfortable = if node.description.len() > 60 {
        240.0
    } else {
        SYSTEM_WIDTH.0
    };
    // Le pied élargit la carte s'il le faut, sans dépasser la largeur des plus longs noms.
    let comfortable = comfortable.max(footer.one_line_width.min(SYSTEM_WIDTH.1));
    let width = snap_up(name_width.clamp(comfortable, SYSTEM_WIDTH.1));
    let inner = width - 2.0 * SYSTEM_PAD;
    let top = if body.kind == SystemKind::External {
        SYSTEM_TOP + EXTERNAL_BAND
    } else {
        SYSTEM_TOP
    };
    let mut card = CardBuilder::new(SYSTEM_PAD, top, m);

    if let Some(icon) = icon {
        let size = 18.0;
        let at = pos2(SYSTEM_PAD, top + (SYSTEM_NAME_LINE - size) / 2.0);
        card.icon(icon, at, size, Tone::Ink);
        card.x += lead;
    }
    card.wrapped_text(&node.name, SYSTEM_NAME, inner - padlock - lead, 2);
    if let Some(label) = uppercase_label(lang, node.kind()) {
        card.text(label, KIND_LABEL);
    }
    card.x = SYSTEM_PAD;
    if !node.description.is_empty() {
        card.y += 4.0;
        let description = style(Face::Sans, Tone::Soft, 13.0, 19.0);
        card.wrapped_text(&node.description, description, inner, 3);
    }
    if !body.metadata.is_empty() {
        card.y += 8.0;
        for (field, value) in body.metadata.iter().take(MAX_METADATA) {
            card.metadata(field, value, inner);
        }
        let hidden = body.metadata.len().saturating_sub(MAX_METADATA);
        if hidden > 0 {
            card.text(format!("+{hidden}"), DETAIL);
        }
    }
    if !body.actions.is_empty() {
        card.y += 10.0;
        card.layout.separators.push(Separator::Plain(card.y));
        card.y += 6.0;
        let action = style(Face::Sans, Tone::Ink, 12.5, 18.0);
        for name in body.actions.iter().take(MAX_ACTIONS) {
            card.text_with_icon(Icon::Action, name, action, inner);
        }
        let hidden = body.actions.len().saturating_sub(MAX_ACTIONS);
        let (one, many) = ("node.more_actions_one", "node.more_actions_many");
        if let Some(more) = count_if_any(lang, one, many, hidden) {
            card.text(more, DETAIL);
        }
    }
    footer.write(&mut card, &node.notes, width);
    card.layout
}

/// Pied d'un système : ce qu'il contient, puis ses points d'entrée et de sortie.
///
/// Tout tient d'ordinaire sur une ligne. Sinon les points d'entrée et de sortie prennent leurs
/// propres lignes, au-dessus du reste : un nombre coupé ne dit plus rien.
struct SystemFooter {
    contents: String,
    points: Vec<PointCount>,
    /// Largeur des indicateurs, toujours sur la dernière ligne.
    indicators: f32,
    /// Largeur du pied écrit sur une seule ligne, marges comprises.
    one_line_width: f32,
    /// Les nombres ont leurs propres lignes.
    split: bool,
    /// Chaque nombre a la sienne.
    stacked: bool,
    /// Lignes en plus de la dernière.
    extra_lines: usize,
    /// Place que les nombres et les indicateurs prennent sur la dernière ligne.
    reserved: f32,
}

/// Espace entre deux nombres du pied d'un système.
const COUNT_GAP: f32 = 14.0;

impl SystemFooter {
    fn new(node: &NodeContent, body: &SystemBody, lang: Lang, m: &mut dyn Measure) -> Self {
        let count_if_any = |one, many, n| count_if_any(lang, one, many, n);
        let mut contents: Vec<String> = [
            count_if_any("canvas.system_one", "canvas.system_many", body.systems),
            count_if_any("canvas.class_one", "canvas.class_many", body.classes),
            count_if_any("node.action_one", "node.action_many", body.actions.len()),
            count_if_any("node.reference_one", "node.reference_many", body.references),
        ]
        .into_iter()
        .flatten()
        .collect();
        if contents.is_empty() && body.entry_points == 0 && body.exit_points == 0 {
            contents.push(lang.tr("canvas.nothing_inside").to_owned());
        }
        let (one, many) = ("canvas.external_one", "canvas.external_many");
        contents.extend(count_if_any(one, many, body.outside_dependencies.len()));
        let contents = contents.join("  ·  ");

        let indicators = indicators_width(&node.notes, m);
        let points = point_counts(body, lang, m);
        let counted: f32 = points.iter().map(|c| c.width + COUNT_GAP).sum();
        let one_line_width = FOOTER.width(&contents, m) + indicators + counted + 2.0 * SYSTEM_PAD;
        let alone = contents.is_empty() && points.len() < 2;
        let split = !points.is_empty() && !alone && one_line_width > SYSTEM_WIDTH.1;
        let beside_points = if contents.is_empty() {
            indicators
        } else {
            -COUNT_GAP
        };
        let stacked = counted + beside_points > SYSTEM_WIDTH.1 - 2.0 * SYSTEM_PAD;
        let point_lines = if stacked { points.len() } else { 1 };
        Self {
            extra_lines: match split {
                true => point_lines - usize::from(contents.is_empty()),
                false => 0,
            },
            reserved: if split {
                indicators
            } else {
                indicators + counted
            },
            contents,
            points,
            indicators,
            one_line_width,
            split,
            stacked,
        }
    }

    /// Écrit le pied en bas de la carte, et fixe la taille de celle-ci.
    fn write(&self, card: &mut CardBuilder<'_>, notes: &Notes, width: f32) {
        const ABOVE_RULE: f32 = 10.0;
        const BELOW_RULE: f32 = 8.0;
        const LINE: f32 = 18.0;
        let inner = width - 2.0 * SYSTEM_PAD;
        let extra = self.extra_lines as f32 * LINE;
        let last_line = FOOTER.line;
        let height = snap_up(card.y + ABOVE_RULE + BELOW_RULE + extra + last_line + SYSTEM_BOTTOM);
        let mut point_y = height - SYSTEM_BOTTOM - last_line - extra;
        card.layout.footer = point_y - BELOW_RULE;
        let rule = Separator::Plain(card.layout.footer);
        card.layout.separators.push(rule);

        let (contents, _) = FOOTER.elide(&self.contents, inner - self.reserved, card.measure);
        let mut x = match contents.is_empty() || self.split {
            true => 0.0,
            false => FOOTER.width(&contents, card.measure) + COUNT_GAP,
        };
        let y = point_y + extra;
        if !contents.is_empty() {
            card.text_at(SYSTEM_PAD, y, contents, FOOTER);
        }
        for (i, point) in self.points.iter().enumerate() {
            if i > 0 && self.split && self.stacked {
                point_y += LINE;
                x = 0.0;
            }
            let left = SYSTEM_PAD + x;
            card.icon(
                point.icon,
                pos2(left, point_y + 2.0),
                12.0,
                point.style.tone,
            );
            let beside = if point_y < y { 0.0 } else { self.indicators };
            let room = inner - x - 16.0 - beside;
            let (text, _) = point.style.elide(&point.text, room, card.measure);
            card.text_at(left + 16.0, point_y, text, point.style);
            x += point.width + COUNT_GAP;
        }
        card.indicators(notes, width - SYSTEM_PAD, y);
        card.layout.size = vec2(width, height);
    }
}

/// Nombre de points d'entrée ou de sortie, au pied de leur système.
struct PointCount {
    icon: Icon,
    style: TextStyle,
    text: String,
    /// Icône comprise.
    width: f32,
}

/// Le seul emploi des couleurs des points d'entrée et de sortie hors d'eux : leur nombre.
fn point_counts(body: &SystemBody, lang: Lang, m: &mut dyn Measure) -> Vec<PointCount> {
    let entry = ("node.entry_point_one", "node.entry_point_many");
    let exit = ("node.exit_point_one", "node.exit_point_many");
    let all = [
        (body.entry_points, Icon::Endpoint, Tone::Entry, entry),
        (body.exit_points, Icon::HttpCall, Tone::Exit, exit),
    ];
    let counts = all.into_iter().filter_map(|(n, icon, tone, (one, many))| {
        let text = count_if_any(lang, one, many, n)?;
        let style = style(Face::Strong, tone, 12.0, FOOTER.line);
        Some(PointCount {
            icon,
            style,
            width: 16.0 + style.width(&text, m),
            text,
        })
    });
    counts.collect()
}

/// Place prise par les indicateurs (commentaire, liens) d'un nœud.
fn indicators_width(notes: &Notes, m: &mut dyn Measure) -> f32 {
    let mut width = 0.0;
    if notes.comment {
        width += 14.0 + 8.0;
    }
    if notes.links > 0 {
        width += 14.0 + 3.0 + FOOTER.width(&notes.links.to_string(), m) + 8.0;
    }
    width
}

fn layout_action(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    let lead = 24.0;
    let labels = [
        format!("→ {}", lang.tr("node.input")),
        format!("← {}", lang.tr("node.output")),
    ];
    let column = io_label_width(&labels, m);
    let mut widest = LEAF_NAME.width(&node.name, m) + lead;
    for io in [&body.input, &body.output] {
        widest = widest.max(column + spans_width(&io_spans(io, lang), IO_VALUES.size, m));
    }
    let width = snap_up((widest + 2.0 * LEAF_PAD + 2.0).clamp(220.0, 300.0));
    let inner = width - 2.0 * LEAF_PAD;
    let mut card = CardBuilder::new(LEAF_PAD, LEAF_TOP, m);
    let at = pos2(LEAF_PAD, LEAF_TOP + 2.0);
    card.icon(Icon::Action, at, 16.0, Tone::Ink);
    card.x += lead;
    card.wrapped_text(&node.name, LEAF_NAME, inner - lead, 2);
    card.x = LEAF_PAD;
    card.leaf_description(&node.description, inner);
    card.y += 8.0;
    card.layout.separators.push(Separator::Dashed(card.y));
    card.y += 7.0;
    for (label, io) in labels.iter().zip([&body.input, &body.output]) {
        card.input_or_output(label, io, (column, inner), lang);
    }
    card.finish_leaf(&node.notes, width, LEAF_PAD)
}

/// Largeur de la colonne des intitulés : plus large pour une langue aux mots plus longs.
fn io_label_width(labels: &[String], m: &mut dyn Measure) -> f32 {
    let widths = labels.iter().map(|l| DETAIL.width(l, m) + 8.0);
    widths.fold(IO_LABEL_WIDTH, f32::max).min(90.0)
}

/// Valeurs typées d'une entrée ou d'une sortie, séparées par des virgules.
fn io_spans(io: &InputOrOutput, lang: Lang) -> Vec<Span> {
    let mut spans = Vec::new();
    for (i, value) in io.values.iter().enumerate() {
        if i > 0 {
            spans.push(Span::mono(", ", Tone::Soft));
        }
        push_name_and_type(value, lang, &mut spans);
    }
    spans
}

/// Largeur de la puce portant cette méthode.
fn method_chip_width(method: Option<&str>, m: &mut dyn Measure) -> f32 {
    method.map_or(0.0, |text| HTTP_METHOD.width(text, m) + 14.0)
}

/// Un point d'entrée : ce qu'il est, sa route si c'est un endpoint, son nom, quand il se lance si
/// c'est une tâche.
fn layout_entry(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const ROUTE: TextStyle = style(Face::Mono, Tone::Ink, 13.0, 20.0);
    let is_endpoint = body.kind == SystemKind::HttpEndpoint;
    let method = body.method.verb().filter(|_| is_endpoint);
    let route = body.route_or_root();
    let chip = method_chip_width(method, m);
    let mut widest = LEAF_NAME.width(&node.name, m);
    if is_endpoint {
        widest = widest.max(chip + 8.0 + ROUTE.width(route, m));
    }
    let width = snap_up((widest + LEAF_PAD + ARROW_ROOM + 2.0).clamp(240.0, 320.0));
    let inner = width - LEAF_PAD - ARROW_ROOM;
    let mut card = CardBuilder::new(LEAF_PAD, LEAF_TOP, m);
    card.pill_and_label(node.kind(), Tone::Entry, inner, lang);
    card.y += 8.0;
    if is_endpoint {
        let lead = method.map_or(0.0, |_| chip + 8.0);
        if let Some(method) = method {
            card.method_chip(method, chip);
        }
        card.x += lead;
        card.elided_text(route, ROUTE, inner - lead);
        card.x = LEAF_PAD;
        card.y += 6.0;
    }
    card.wrapped_text(&node.name, LEAF_NAME, inner, 2);
    if !is_endpoint {
        card.y += 2.0;
        let timing = [
            (Icon::Calendar, &body.schedule),
            (Icon::Loop, &body.recurrence),
        ];
        for (icon, text) in timing.into_iter().filter(|(_, text)| !text.is_empty()) {
            card.text_with_icon(icon, text, DETAIL, inner);
        }
    }
    card.leaf_description(&node.description, inner);
    card.finish_leaf(&node.notes, width, ARROW_ROOM)
}

/// Un point de sortie : ce qu'il est, son nom, où il écrit, puis ce qu'il envoie et reçoit.
fn layout_exit(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const DESTINATION: TextStyle = style(Face::Mono, Tone::Ink, 12.5, 20.0);
    let method = body
        .method
        .verb()
        .filter(|_| body.kind == SystemKind::HttpCall);
    let chip = method_chip_width(method, m);
    let lead = method.map_or(0.0, |_| chip + 8.0);
    let destination = body.address_or_destination();
    // Rien de décrit : la ligne ne s'affiche pas, comme sur un point d'entrée.
    let (labels, ios): (Vec<String>, Vec<&InputOrOutput>) = exit_exchanges(body)
        .into_iter()
        .filter(|exchange| !exchange.io.is_empty())
        .map(|e| (format!("{} {}", e.arrow, lang.tr(e.label)), e.io))
        .unzip();
    let column = io_label_width(&labels, m);

    let mut widest = LEAF_NAME.width(&node.name, m);
    widest = widest.max(lead + DESTINATION.width(destination, m));
    for io in &ios {
        let values = spans_width(&io_spans(io, lang), IO_VALUES.size, m);
        widest = widest.max(column + values.max(DETAIL.width(&io.text, m)));
    }
    let width = snap_up((widest + NOTCH_ROOM + LEAF_PAD + 2.0).clamp(240.0, 320.0));
    let inner = width - NOTCH_ROOM - LEAF_PAD;
    let mut card = CardBuilder::new(NOTCH_ROOM, LEAF_TOP, m);
    card.pill_and_label(node.kind(), Tone::Exit, inner, lang);
    card.y += 6.0;
    card.wrapped_text(&node.name, LEAF_NAME, inner, 2);
    card.y += if method.is_some() { 6.0 } else { 2.0 };
    if let Some(method) = method {
        card.method_chip(method, chip);
    }
    card.x += lead;
    let room = inner - lead;
    if destination.is_empty() {
        let missing = style(Face::Sans, Tone::Soft, 12.0, DESTINATION.line);
        let key = missing_destination_key(body);
        let (text, _) = missing.elide(lang.tr(key), room, card.measure);
        card.text(text, missing);
    } else {
        let (lines, cut) = wrap_destination(destination, DESTINATION, room, card.measure);
        card.paragraph(lines, cut, DESTINATION);
    }
    card.x = NOTCH_ROOM;
    card.y += 4.0;
    for (label, io) in labels.iter().zip(ios) {
        card.input_or_output(label, io, (column, inner), lang);
    }
    card.leaf_description(&node.description, inner);
    card.finish_leaf(&node.notes, width, LEAF_PAD)
}

/// Ce qu'un point de sortie envoie ou reçoit.
pub struct ExitExchange<'a> {
    pub arrow: char,
    /// Intitulé écrit sur la carte (clé de traduction).
    pub label: &'static str,
    /// Phrase lue par un lecteur d'écran (clé de traduction).
    pub sentence: &'static str,
    pub io: &'a InputOrOutput,
}

/// Seul l'appel HTTP reçoit une réponse.
pub fn exit_exchanges(body: &SystemBody) -> Vec<ExitExchange<'_>> {
    let exchange = |arrow, label, sentence, io| ExitExchange {
        arrow,
        label,
        sentence,
        io,
    };
    if body.kind == SystemKind::HttpCall {
        vec![
            exchange('→', "node.sent", "node.sent_is", &body.input),
            exchange('←', "node.response", "node.response_is", &body.output),
        ]
    } else {
        let (label, sentence) = ("node.content", "node.content_is");
        vec![exchange('→', label, sentence, &body.input)]
    }
}

/// Ce qu'on dit d'un point de sortie qui ne sait pas encore où il écrit (clé de traduction).
pub fn missing_destination_key(body: &SystemBody) -> &'static str {
    match body.kind {
        SystemKind::HttpCall => "node.no_address",
        _ => "node.no_destination",
    }
}

/// Une adresse ou un chemin sur deux lignes au plus. Trop long, il perd son milieu : son début
/// dit chez qui l'on écrit, sa fin dit quoi.
fn wrap_destination(
    text: &str,
    style: TextStyle,
    max: f32,
    m: &mut dyn Measure,
) -> (Vec<String>, bool) {
    let (mut lines, cut) = wrap(text, style.face, style.size, max, 2, m);
    if let ([first, last], true) = (&mut lines[..], cut) {
        let rest = text.get(first.len()..).unwrap_or_default();
        *last = elide_start(rest, style.face, style.size, max, m).0;
    }
    (lines, cut)
}

fn layout_reference(body: &SystemBody, lang: Lang, m: &mut dyn Measure) -> NodeLayout {
    let target = body.reference.clone().unwrap_or_default();
    let is_missing = target.id.is_none();
    let (name, tone) = if is_missing {
        (lang.tr("node.reference_missing"), Tone::Soft)
    } else {
        (target.name.as_str(), Tone::Ink)
    };
    let icon = kind_icon(NodeKind::System(target.kind)).filter(|_| !is_missing);
    let lead = if icon.is_some() { 18.0 } else { 0.0 };
    let widest = REFERENCE_NAME.width(name, m) + lead;
    let width = snap_up((widest + 2.0 * LEAF_PAD + 2.0).clamp(220.0, 280.0));
    let inner = width - 2.0 * LEAF_PAD;
    let mut card = CardBuilder::new(LEAF_PAD, LEAF_TOP, m);
    let at = pos2(LEAF_PAD, LEAF_TOP + 1.0);
    card.icon(Icon::Reference, at, 14.0, Tone::Soft);
    let label = lang.tr("node.kind_reference").to_uppercase();
    let label_style = TextStyle {
        line: 16.0,
        ..KIND_LABEL
    };
    card.text_at(LEAF_PAD + 20.0, LEAF_TOP, label, label_style);
    card.y = LEAF_TOP + 22.0;
    if let Some(icon) = icon {
        card.icon(icon, pos2(LEAF_PAD, card.y + 4.0), 12.0, Tone::Ink);
        card.x += lead;
    }
    card.wrapped_text(name, REFERENCE_NAME.toned(tone), inner - lead, 2);
    card.x = LEAF_PAD;
    if !target.path.is_empty() {
        let (face, size) = (LEAF_DESCRIPTION.face, LEAF_DESCRIPTION.size);
        let path = target.path.join(" › ");
        let (path, cut) = elide_start(&path, face, size, inner, card.measure);
        card.paragraph(vec![path], cut, LEAF_DESCRIPTION);
    }
    card.y += 6.0;
    let hint = style(Face::Sans, Tone::Soft, 11.5, 16.0);
    let (text, _) = hint.elide(lang.tr("node.reference_hint"), inner, card.measure);
    card.text(text, hint);
    card.finish_leaf(&Notes::default(), width, LEAF_PAD)
}

fn layout_class(
    node: &NodeContent,
    body: &ClassBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    let limit = CLASS_WIDTH.1 - 2.0 * CLASS_PAD;
    let attributes = body.attributes.iter().map(|attribute| {
        let mut spans = Vec::new();
        if body.kind == ClassKind::Enumeration {
            push_variant(attribute, &mut spans);
        } else {
            push_name_and_type(attribute, lang, &mut spans);
        }
        MemberRow {
            spans,
            member: attribute.id,
            anchors: vec![attribute.id],
            comment: attribute.comment,
        }
    });
    let mut sections = Vec::new();
    if body.shows_attributes() {
        sections.push((attributes.collect::<Vec<_>>(), body.attributes_exhaustive));
    }
    if body.shows_methods() {
        let mut methods = Vec::new();
        for method in &body.methods {
            push_method_rows(method, lang, limit, m, &mut methods);
        }
        sections.push((methods, body.methods_exhaustive));
    }
    let icon = kind_icon(node.kind());
    let lead = if icon.is_some() { 22.0 } else { 0.0 };
    let label = uppercase_label(lang, node.kind());
    let label_width = (label.as_ref()).map_or(0.0, |l| KIND_LABEL.width(l, m) + 10.0);

    let mut widest = CLASS_NAME.width(&node.name, m) + lead + label_width;
    for row in sections.iter().flat_map(|(rows, _)| rows) {
        widest = widest.max(spans_width(&row.spans, MEMBER.size, m) + row.comment_width());
    }
    let implements = implements_spans(body, lang);
    widest = widest.max(spans_width(&implements, IMPLEMENTS.size, m));
    // Deux unités de jeu : l'avance des caractères varie un peu selon la taille dessinée.
    let width = snap_up((widest + 2.0 * CLASS_PAD + 2.0).clamp(CLASS_WIDTH.0, CLASS_WIDTH.1));
    let inner = width - 2.0 * CLASS_PAD;
    let mut card = CardBuilder::new(CLASS_PAD, CLASS_TOP, m);

    if let Some(icon) = icon {
        card.icon(icon, pos2(CLASS_PAD, CLASS_TOP + 2.0), 16.0, Tone::Ink);
    }
    if let Some(label) = label {
        let x = width - CLASS_PAD - label_width + 10.0;
        card.text_at(x, CLASS_TOP + 2.5, label, KIND_LABEL);
    }
    card.x += lead;
    let room = (inner - lead - label_width).max(inner * 0.4);
    card.elided_text(&node.name, CLASS_NAME, room);
    card.x = CLASS_PAD;
    if !implements.is_empty() {
        // La flèche de ce qu'elle implémente part de cette ligne.
        let middle = card.y + IMPLEMENTS.line / 2.0;
        card.layout.anchors.push((node.id.into(), middle));
        let (spans, cut) = elide_spans(implements, IMPLEMENTS.size, inner, card.measure);
        card.layout.elided |= cut;
        card.spans(spans, IMPLEMENTS.size, IMPLEMENTS.line);
    }
    if !node.description.is_empty() {
        let description = style(Face::Sans, Tone::Soft, 12.0, 16.0);
        card.wrapped_text(&node.description, description, inner, 2);
    }
    card.y += 8.0;
    card.layout.header = card.y;
    let ends_closed = sections.last().is_some_and(|(_, closed)| *closed);
    for (i, (rows, is_closed)) in sections.into_iter().enumerate() {
        if i > 0 {
            card.layout.separators.push(Separator::Plain(card.y));
        }
        card.members(rows, is_closed, inner, lang);
    }
    if node.notes.any() {
        card.indicators(&node.notes, width - CLASS_PAD, card.y);
        card.y += FOOTER.line + 8.0;
    }
    let height = snap_up(card.y);
    // Le dernier filet suit l'arrondi de la hauteur, pour rester à égale distance du bord.
    if ends_closed
        && !node.notes.any()
        && let Some(Separator::ClosedList(y)) = card.layout.separators.last_mut()
    {
        *y = height - 8.0;
    }
    card.layout.size = vec2(width, height);
    card.layout
}

/// `implémente Payable, Daté` ; rien si elle n'implémente rien.
fn implements_spans(body: &ClassBody, lang: Lang) -> Vec<Span> {
    if body.implements.is_empty() {
        return Vec::new();
    }
    let label = format!("{} ", lang.tr(body.implements_key()));
    let mut spans = vec![Span::new(label, IMPLEMENTS.face, IMPLEMENTS.tone)];
    push_type_pieces(&body.implements, &mut spans);
    spans
}

/// Ligne d'une classe : un attribut, une signature, ou un paramètre d'une signature trop longue.
struct MemberRow {
    spans: Vec<Span>,
    /// Membre que désigne un clic sur la ligne.
    member: EntityId,
    /// Membres dont la flèche de type part de cette ligne.
    anchors: Vec<EntityId>,
    comment: bool,
}

impl MemberRow {
    /// Place de la bulle qui signale un commentaire.
    fn comment_width(&self) -> f32 {
        if self.comment { 16.0 } else { 0.0 }
    }
}

/// Variante d'une énumération : `| Expédiée(Colis)`.
fn push_variant(variant: &TypedMember, out: &mut Vec<Span>) {
    out.push(Span::mono("| ", Tone::Soft));
    out.push(Span::mono(&variant.name, Tone::Ink));
    if !variant.ty.is_empty() {
        out.push(Span::mono("(", Tone::Soft));
        push_type(variant, out);
        out.push(Span::mono(")", Tone::Soft));
    }
}

fn push_type(member: &TypedMember, out: &mut Vec<Span>) {
    push_type_pieces(&member.ty, out);
}

fn push_type_pieces(pieces: &[(String, bool)], out: &mut Vec<Span>) {
    for (text, is_class) in pieces {
        let tone = if *is_class {
            Tone::ProjectType
        } else {
            Tone::Soft
        };
        out.push(Span::mono(text, tone));
    }
}

/// `nom: par référence Type`.
fn push_name_and_type(member: &TypedMember, lang: Lang, out: &mut Vec<Span>) {
    if !member.name.is_empty() && !matches!(member.id, EntityId::ReturnValue(_)) {
        out.push(Span::mono(&member.name, Tone::Ink));
    }
    if member.ty.is_empty() {
        return;
    }
    let lead = match member.passing {
        Passing::Unspecified => ": ".to_owned(),
        Passing::Copy => format!(": {} ", lang.tr("canvas.by_copy")),
        Passing::Reference => format!(": {} ", lang.tr("canvas.by_reference")),
    };
    out.push(Span::mono(lead, Tone::Soft));
    push_type(member, out);
}

/// La signature sur une ligne si elle tient, sinon un paramètre par ligne.
fn push_method_rows(
    method: &MethodContent,
    lang: Lang,
    limit: f32,
    m: &mut dyn Measure,
    out: &mut Vec<MemberRow>,
) {
    let mut push_row = |spans, anchors| {
        out.push(MemberRow {
            spans,
            member: method.id,
            anchors,
            comment: false,
        });
    };
    let punctuation = |text: &str| Span::mono(text, Tone::Soft);
    let start = vec![Span::mono(&method.name, Tone::Ink), punctuation("(")];
    let mut end = vec![punctuation(")")];
    if let Some(returned) = &method.returns {
        push_name_and_type(returned, lang, &mut end);
    }
    let mut signature = start.clone();
    for (i, parameter) in method.parameters.iter().enumerate() {
        if i > 0 {
            signature.push(punctuation(", "));
        }
        push_name_and_type(parameter, lang, &mut signature);
    }
    signature.extend(end.iter().cloned());
    let returned = method.returns.iter().map(|r| r.id);
    if method.parameters.is_empty() || spans_width(&signature, MEMBER.size, m) <= limit {
        let parameters = method.parameters.iter().map(|p| p.id);
        push_row(signature, parameters.chain(returned).collect());
        return;
    }
    push_row(start, Vec::new());
    for (i, parameter) in method.parameters.iter().enumerate() {
        let mut spans = vec![punctuation("  ")];
        push_name_and_type(parameter, lang, &mut spans);
        if i + 1 < method.parameters.len() {
            spans.push(punctuation(","));
        }
        push_row(spans, vec![parameter.id]);
    }
    push_row(end, returned.collect());
}

fn spans_width(spans: &[Span], size: f32, m: &mut dyn Measure) -> f32 {
    spans.iter().map(|s| m.width(&s.text, s.face, size)).sum()
}

fn elide_spans(
    mut spans: Vec<Span>,
    size: f32,
    max: f32,
    m: &mut dyn Measure,
) -> (Vec<Span>, bool) {
    if spans_width(&spans, size, m) <= max {
        return (spans, false);
    }
    // Le nom cède d'abord de la place, jusqu'à la moitié : son type renseigne autant que lui.
    if let Some(i) = spans.iter().position(|s| s.tone == Tone::Ink) {
        let rest = spans_width(&spans[..i], size, m) + spans_width(&spans[i + 1..], size, m);
        let room = (max - rest).max(max / 2.0);
        spans[i].text = elide(&spans[i].text, spans[i].face, size, room, m).0;
        if spans_width(&spans, size, m) <= max {
            return (spans, true);
        }
    }
    let mut room = max;
    let mut out = Vec::new();
    for mut span in spans {
        let width = m.width(&span.text, span.face, size);
        let dots = m.advance(span.face, '…') * size;
        if width + dots <= room {
            room -= width;
            out.push(span);
            continue;
        }
        // Force la coupe même si ce fragment seul aurait tenu : la suite, elle, ne tient pas.
        span.text.push(' ');
        span.text = elide(&span.text, span.face, size, room.min(width - 0.01), m).0;
        out.push(span);
        break;
    }
    (out, true)
}

/// Carte en cours de mise en page : un curseur (`x`, `y`) qui descend à chaque ligne écrite.
struct CardBuilder<'m> {
    x: f32,
    y: f32,
    layout: NodeLayout,
    measure: &'m mut dyn Measure,
}

impl<'m> CardBuilder<'m> {
    fn new(x: f32, y: f32, measure: &'m mut dyn Measure) -> Self {
        Self {
            x,
            y,
            layout: NodeLayout::default(),
            measure,
        }
    }

    fn spans(&mut self, spans: Vec<Span>, size: f32, height: f32) {
        self.layout.lines.push(Line {
            x: self.x,
            y: self.y,
            size,
            height,
            spans,
        });
        self.y += height;
    }

    fn text(&mut self, text: impl Into<String>, style: TextStyle) {
        self.text_at(self.x, self.y, text, style);
        self.y += style.line;
    }

    /// Une ligne posée à un endroit précis, sans avancer le curseur.
    fn text_at(&mut self, x: f32, y: f32, text: impl Into<String>, style: TextStyle) {
        self.layout.lines.push(Line {
            x,
            y,
            size: style.size,
            height: style.line,
            spans: vec![Span::new(text, style.face, style.tone)],
        });
    }

    /// Lignes déjà coupées ; `cut` : elles ne disent pas tout.
    fn paragraph(&mut self, lines: Vec<String>, cut: bool, style: TextStyle) {
        self.layout.elided |= cut;
        for line in lines {
            self.text(line, style);
        }
    }

    fn wrapped_text(&mut self, text: &str, style: TextStyle, max: f32, rows: usize) {
        let (lines, cut) = wrap(text, style.face, style.size, max, rows, self.measure);
        self.paragraph(lines, cut, style);
    }

    fn elided_text(&mut self, text: &str, style: TextStyle, max: f32) {
        let (text, cut) = style.elide(text, max, self.measure);
        self.paragraph(vec![text], cut, style);
    }

    /// Une ligne précédée d'une petite icône.
    fn text_with_icon(&mut self, icon: Icon, text: &str, style: TextStyle, inner: f32) {
        const LEAD: f32 = 18.0;
        self.icon(icon, pos2(self.x, self.y + 3.0), 12.0, Tone::Soft);
        self.x += LEAD;
        self.elided_text(text, style, inner - LEAD);
        self.x -= LEAD;
    }

    fn icon(&mut self, icon: Icon, at: Pos2, size: f32, tone: Tone) {
        let rect = Rect::from_min_size(at, Vec2::splat(size));
        self.layout.icons.push(PlacedIcon { icon, rect, tone });
    }

    fn metadata(&mut self, field: &str, value: &str, inner: f32) {
        let value_style = style(Face::Medium, Tone::Ink, DETAIL.size, DETAIL.line);
        let (field, _) = DETAIL.elide(field, inner * 0.5, self.measure);
        let field = format!("{field} ");
        let room = inner - DETAIL.width(&field, self.measure);
        let (value, cut) = value_style.elide(value, room, self.measure);
        self.layout.elided |= cut;
        let spans = vec![
            Span::new(field, DETAIL.face, DETAIL.tone),
            Span::new(value, value_style.face, value_style.tone),
        ];
        self.spans(spans, DETAIL.size, DETAIL.line);
    }

    /// Pastille et étiquette en tête d'un point d'entrée ou de sortie.
    fn pill_and_label(&mut self, kind: NodeKind, tone: Tone, inner: f32, lang: Lang) {
        self.layout.pill = kind_icon(kind).map(|icon| Pill {
            center: pos2(self.x + PILL / 2.0, self.y + PILL / 2.0),
            radius: PILL / 2.0,
            icon,
            tone,
        });
        if let Some(label) = uppercase_label(lang, kind) {
            let lead = PILL + 8.0;
            let (label, _) = KIND_LABEL.elide(&label, inner - lead, self.measure);
            let y = self.y + (PILL - KIND_LABEL.line) / 2.0;
            self.text_at(self.x + lead, y, label, KIND_LABEL.toned(tone));
        }
        self.y += PILL;
    }

    /// Puce de la méthode HTTP, sans avancer le curseur : l'adresse s'écrit à côté.
    fn method_chip(&mut self, method: &str, width: f32) {
        let size = vec2(width, HTTP_METHOD.line);
        self.layout.method_chip = Some(Rect::from_min_size(pos2(self.x, self.y), size));
        self.text_at(self.x + 7.0, self.y, method, HTTP_METHOD);
    }

    /// Une entrée ou une sortie : son intitulé dans une colonne de largeur `column`, puis ses
    /// valeurs typées et son texte libre, sur une largeur totale `inner`.
    fn input_or_output(
        &mut self,
        label: &str,
        io: &InputOrOutput,
        (column, inner): (f32, f32),
        lang: Lang,
    ) {
        let (label, _) = DETAIL.elide(label, column - 4.0, self.measure);
        self.text_at(self.x, self.y, label, DETAIL);
        let left = self.x;
        self.x += column;
        let room = inner - column;
        if io.is_empty() {
            self.text("—", DETAIL);
        }
        if !io.values.is_empty() {
            let (size, height) = (IO_VALUES.size, IO_VALUES.line);
            let (spans, cut) = elide_spans(io_spans(io, lang), size, room, self.measure);
            self.layout.elided |= cut;
            let middle = self.y + height / 2.0;
            let anchors = io.values.iter().map(|v| (v.id, middle));
            self.layout.anchors.extend(anchors);
            self.spans(spans, size, height);
        }
        if !io.text.is_empty() {
            let short: String = io.text.chars().take(IO_TEXT_LENGTH).collect();
            self.elided_text(&short, DETAIL, room);
            self.layout.elided |= short.len() < io.text.len();
        }
        self.x = left;
    }

    /// Attributs ou méthodes d'une classe ; une liste ouverte finit par « … ».
    fn members(&mut self, rows: Vec<MemberRow>, is_closed: bool, inner: f32, lang: Lang) {
        self.y += 6.0;
        let is_empty = rows.is_empty();
        for row in rows {
            let room = inner - row.comment_width();
            let (spans, cut) = elide_spans(row.spans, MEMBER.size, room, self.measure);
            self.layout.elided |= cut;
            let top = self.y;
            if row.comment {
                let x = self.x + spans_width(&spans, MEMBER.size, self.measure) + 4.0;
                self.icon(Icon::Comment, pos2(x, top + 3.0), 12.0, Tone::Soft);
            }
            self.spans(spans, MEMBER.size, MEMBER.line);
            match self.layout.rows.last_mut() {
                // Les lignes d'une même méthode forment une seule bande.
                Some((id, _, bottom)) if *id == row.member => *bottom = self.y,
                _ => self.layout.rows.push((row.member, top, self.y)),
            }
            let middle = (top + self.y) / 2.0;
            let anchors = row.anchors.into_iter().map(|a| (a, middle));
            self.layout.anchors.extend(anchors);
        }
        if is_closed {
            if is_empty {
                self.text(lang.tr("canvas.none"), DETAIL);
            }
            self.y += 4.0;
            self.layout.separators.push(Separator::ClosedList(self.y));
            self.y += 8.0;
        } else {
            self.text(
                "…",
                TextStyle {
                    line: 15.0,
                    ..MEMBER
                },
            );
            self.y += 5.0;
        }
    }

    fn leaf_description(&mut self, description: &str, inner: f32) {
        if !description.is_empty() {
            self.y += 2.0;
            self.wrapped_text(description, LEAF_DESCRIPTION, inner, 2);
        }
    }

    /// Indicateurs (commentaire, liens) alignés à droite sur `right`, dans la ligne qui commence
    /// en `y`.
    fn indicators(&mut self, notes: &Notes, right: f32, y: f32) {
        const SIZE: f32 = 14.0;
        let mut x = right;
        let top = y + (FOOTER.line - SIZE) / 2.0;
        if notes.links > 0 {
            let n = notes.links.to_string();
            x -= FOOTER.width(&n, self.measure);
            self.text_at(x, y, n, FOOTER);
            x -= 3.0 + SIZE;
            self.icon(Icon::Link, pos2(x, top), SIZE, Tone::Soft);
            x -= 8.0;
        }
        if notes.comment {
            self.icon(Icon::Comment, pos2(x - SIZE, top), SIZE, Tone::Soft);
        }
    }

    /// Pied d'une feuille : ses indicateurs, puis la marge du bas.
    fn finish_leaf(mut self, notes: &Notes, width: f32, right_margin: f32) -> NodeLayout {
        if notes.any() {
            self.y += 2.0;
            self.indicators(notes, width - right_margin, self.y);
            self.y += FOOTER.line;
        }
        self.layout.size = vec2(width, snap_up(self.y + 12.0));
        self.layout
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use archibald_core::{
        AttributeId, HttpMethod, MethodId, NodeId, ParameterId, Position, SystemId,
    };

    /// Tous les caractères font la moitié du corps.
    pub struct Fixed;

    impl Measure for Fixed {
        fn advance(&mut self, _: Face, _: char) -> f32 {
            0.5
        }
    }

    fn texts(layout: &NodeLayout) -> Vec<String> {
        let line = |l: &Line| l.spans.iter().map(|s| s.text.as_str()).collect();
        layout.lines.iter().map(line).collect()
    }

    fn system(name: &str, description: &str, body: SystemBody) -> NodeLayout {
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: name.into(),
            description: description.into(),
            position: Position::default(),
            body: NodeBody::System(Box::new(body)),
            notes: Notes::default(),
        };
        layout_node(&node, Lang::Fr, &mut Fixed)
    }

    fn class(body: ClassBody) -> NodeLayout {
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: "Commande".into(),
            description: String::new(),
            position: Position::default(),
            body: NodeBody::Class(body),
            notes: Notes::default(),
        };
        layout_node(&node, Lang::Fr, &mut Fixed)
    }

    fn typed(id: EntityId, name: &str, ty: &str) -> TypedMember {
        TypedMember {
            id,
            name: name.into(),
            ty: if ty.is_empty() {
                Vec::new()
            } else {
                vec![(ty.into(), false)]
            },
            passing: Passing::Unspecified,
            comment: false,
        }
    }

    #[test]
    fn wrapping_breaks_at_spaces_then_elides_the_last_row() {
        let (lines, cut) = wrap(
            "un deux trois quatre",
            Face::Sans,
            10.0,
            40.0,
            2,
            &mut Fixed,
        );
        assert_eq!(lines, ["un deux", "trois q…"]);
        assert!(cut);
        let (lines, cut) = wrap("un deux", Face::Sans, 10.0, 40.0, 2, &mut Fixed);
        assert_eq!(lines, ["un deux"]);
        assert!(!cut);
    }

    #[test]
    fn wrapping_cuts_a_word_longer_than_a_row() {
        let (lines, _) = wrap("anticonstitution", Face::Sans, 10.0, 40.0, 9, &mut Fixed);
        assert_eq!(lines, ["anticons", "titution"]);
        // Largeur nulle : on avance quand même.
        let (lines, _) = wrap("été", Face::Sans, 10.0, 0.0, 9, &mut Fixed);
        assert_eq!(lines, ["é", "t", "é"]);
    }

    #[test]
    fn wrapping_prefers_the_hinges_of_an_identifier() {
        let wrapped = |text| wrap(text, Face::Sans, 10.0, 50.0, 9, &mut Fixed).0;
        assert_eq!(wrapped("LigneDeCommande"), ["LigneDe", "Commande"]);
        assert_eq!(wrapped("chemin/vers_rien"), ["chemin/", "vers_rien"]);
        assert_eq!(
            wrapped("注文管理システム注文管理"),
            ["注文管理システム注文", "管理"]
        );
    }

    #[test]
    fn a_long_name_leaves_room_for_its_type() {
        let id = EntityId::Attribute(AttributeId::new());
        let layout = class(ClassBody {
            attributes: vec![typed(id, &"a".repeat(90), "Montant")],
            ..ClassBody::default()
        });
        let row = &texts(&layout)[1];
        assert!(row.ends_with("a…: Montant"), "{row}");
        assert!(layout.elided);
    }

    #[test]
    fn a_system_shows_three_description_lines_at_most_and_sits_on_the_grid() {
        let layout = system("Paiement", &"mot ".repeat(200), SystemBody::default());
        assert_eq!(layout.lines.len(), 1 + 3 + 1);
        assert!(layout.elided);
        assert_eq!(
            layout.size,
            vec2(snap_up(layout.size.x), snap_up(layout.size.y))
        );
        let last = layout.lines.last().expect("footer");
        assert!(last.y + last.height <= layout.size.y - SYSTEM_BOTTOM + 0.01);
    }

    #[test]
    fn footer_counts_the_content() {
        let body = SystemBody {
            systems: 1,
            classes: 2,
            ..SystemBody::default()
        };
        let layout = system("A", "", body);
        assert_eq!(texts(&layout), ["A", "1 système  ·  2 classes"]);
    }

    #[test]
    fn open_lists_end_with_dots_and_closed_ones_with_a_rule() {
        let id = EntityId::Attribute(AttributeId::new());
        let body = ClassBody {
            attributes: vec![typed(id, "total", "Money")],
            attributes_exhaustive: true,
            ..ClassBody::default()
        };
        let layout = class(body);
        assert_eq!(texts(&layout), ["Commande", "total: Money", "…"]);
        let closed = layout
            .separators
            .iter()
            .filter(|m| matches!(m, Separator::ClosedList(_)));
        assert_eq!(closed.count(), 1);
        let y = layout.anchor(id).expect("anchor");
        assert_eq!(layout.row_at(y), Some(id));
    }

    #[test]
    fn a_long_signature_gets_one_parameter_per_line_with_its_own_anchor() {
        let method = EntityId::Method(MethodId::new());
        let ids = [0, 1].map(|_| EntityId::Parameter(ParameterId::new()));
        let parameters = ids.map(|id| typed(id, "un_parametre_tres_long", "UnTypeTresLongAussi"));
        let content = MethodContent {
            id: method,
            name: "placer".into(),
            parameters: parameters.to_vec(),
            returns: None,
        };
        let short = MethodContent {
            parameters: vec![typed(ids[0], "a", "B")],
            ..content.clone()
        };
        let layout = class(ClassBody {
            methods: vec![content],
            ..ClassBody::default()
        });
        assert_eq!(layout.lines.len(), 1 + 1 + 4 + 1);
        assert_ne!(layout.anchor(ids[0]), layout.anchor(ids[1]));
        assert_eq!(layout.rows.len(), 1);
        let layout = class(ClassBody {
            methods: vec![short],
            ..ClassBody::default()
        });
        assert_eq!(texts(&layout)[2], "placer(a: B)");
    }

    #[test]
    fn no_line_is_wider_than_its_node() {
        let id = EntityId::Attribute(AttributeId::new());
        let layout = class(ClassBody {
            attributes: vec![typed(id, &"a".repeat(90), &"B".repeat(90))],
            ..ClassBody::default()
        });
        for line in &layout.lines {
            let width = spans_width(&line.spans, line.size, &mut Fixed);
            assert!(line.x + width <= layout.size.x - CLASS_PAD + 0.1);
        }
        assert!(layout.elided);
    }

    fn icons(layout: &NodeLayout) -> Vec<Icon> {
        layout.icons.iter().map(|g| g.icon).collect()
    }

    #[test]
    fn a_classic_system_has_neither_icon_nor_label() {
        let layout = system("Paiement", "", SystemBody::default());
        assert!(layout.icons.is_empty());
        assert_eq!(texts(&layout), ["Paiement", "Vide"]);
    }

    #[test]
    fn an_application_wears_its_icon_label_and_entry_point_count() {
        let body = SystemBody {
            kind: SystemKind::Application,
            systems: 4,
            entry_points: 3,
            ..SystemBody::default()
        };
        let layout = system("Boutique", "", body);
        assert_eq!(icons(&layout), [Icon::Application, Icon::Endpoint]);
        assert_eq!(
            texts(&layout),
            ["Boutique", "APPLICATION", "4 systèmes", "3 points d'entrée"]
        );
        let entry = &layout.lines[3].spans[0];
        assert_eq!((entry.tone, entry.face), (Tone::Entry, Face::Strong));
    }

    #[test]
    fn a_long_footer_takes_a_second_line_instead_of_being_cut() {
        let body = SystemBody {
            kind: SystemKind::Application,
            systems: 12,
            classes: 14,
            references: 3,
            entry_points: 25,
            ..SystemBody::default()
        };
        let layout = system("Boutique", "", body);
        let shown = texts(&layout);
        assert!(shown.contains(&"12 systèmes  ·  14 classes  ·  3 renvois".to_owned()));
        assert!(shown.contains(&"25 points d'entrée".to_owned()));
        for line in &layout.lines {
            assert!(line.y + line.height <= layout.size.y - SYSTEM_BOTTOM + 0.01);
        }
    }

    #[test]
    fn a_system_with_only_entry_points_is_not_empty() {
        let body = SystemBody {
            entry_points: 1,
            ..SystemBody::default()
        };
        let layout = system("Outils", "", body);
        assert_eq!(texts(&layout), ["Outils", "1 point d'entrée"]);
    }

    #[test]
    fn a_system_shows_three_actions_at_most_then_how_many_more() {
        let actions = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
        let body = SystemBody {
            actions,
            ..SystemBody::default()
        };
        let layout = system("Panier", "", body);
        assert_eq!(
            texts(&layout),
            ["Panier", "a", "b", "c", "+ 2 autres actions", "5 actions"]
        );
        assert_eq!(icons(&layout), [Icon::Action; 3]);
    }

    #[test]
    fn an_external_system_leaves_room_for_its_band() {
        let body = SystemBody {
            kind: SystemKind::External,
            ..SystemBody::default()
        };
        let layout = system("Banque", "", body);
        assert_eq!(texts(&layout)[..2], ["Banque", "EXTERNE"]);
        assert!(layout.lines[0].y >= SYSTEM_TOP + EXTERNAL_BAND);
        assert_eq!(icons(&layout), [Icon::External]);
    }

    #[test]
    fn comments_and_links_are_signalled_at_the_right() {
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: "A".into(),
            description: String::new(),
            position: Position::default(),
            body: NodeBody::System(Box::default()),
            notes: Notes {
                comment: true,
                links: 2,
            },
        };
        let layout = layout_node(&node, Lang::Fr, &mut Fixed);
        assert_eq!(icons(&layout), [Icon::Link, Icon::Comment]);
        let right = layout
            .icons
            .iter()
            .map(|g| g.rect.right())
            .fold(0.0, f32::max);
        assert!(right <= layout.size.x - SYSTEM_PAD);
        assert_eq!(texts(&layout).last().map(String::as_str), Some("2"));
    }

    #[test]
    fn an_action_sums_up_its_input_and_output() {
        let id = EntityId::Attribute(AttributeId::new());
        let body = SystemBody {
            kind: SystemKind::Action,
            input: InputOrOutput {
                values: vec![typed(id, "panier", "Panier")],
                text: "le client connecté".into(),
            },
            ..SystemBody::default()
        };
        let layout = system("Valider", "", body);
        assert_eq!(
            texts(&layout),
            [
                "Valider",
                "→ entrée",
                "panier: Panier",
                "le client connecté",
                "← sortie",
                "—"
            ]
        );
        assert!(
            layout
                .separators
                .iter()
                .any(|m| matches!(m, Separator::Dashed(_)))
        );
        assert!(layout.anchor(id).is_some());
        assert_eq!(icons(&layout), [Icon::Action]);
    }

    #[test]
    fn an_endpoint_shows_its_method_and_route_before_its_name() {
        let body = SystemBody {
            kind: SystemKind::HttpEndpoint,
            method: HttpMethod::Post,
            route: "/commandes".into(),
            ..SystemBody::default()
        };
        let layout = system("Passer commande", "", body);
        assert_eq!(
            texts(&layout),
            ["ENDPOINT HTTP", "POST", "/commandes", "Passer commande"]
        );
        assert!(layout.method_chip.is_some());
        let pill = layout.pill.expect("une pastille");
        assert_eq!(pill.icon, Icon::Endpoint);
        // La pointe garde sa marge : aucun texte ne s'y avance.
        for line in &layout.lines {
            let width = spans_width(&line.spans, line.size, &mut Fixed);
            assert!(line.x + width <= layout.size.x - ARROW_ROOM + 0.1);
        }
        // Sans méthode ni route : pas de puce, la route racine.
        let bare = system(
            "Accueil",
            "",
            SystemBody {
                kind: SystemKind::HttpEndpoint,
                ..SystemBody::default()
            },
        );
        assert_eq!(texts(&bare)[1], "/");
        assert!(bare.method_chip.is_none());
    }

    fn exit(kind: SystemKind, place: &str) -> SystemBody {
        let place = place.to_owned();
        let (route, destination) = match kind {
            SystemKind::HttpCall => (place, String::new()),
            _ => (String::new(), place),
        };
        SystemBody {
            kind,
            route,
            destination,
            ..SystemBody::default()
        }
    }

    fn stays_inside(layout: &NodeLayout) {
        for line in &layout.lines {
            let width = spans_width(&line.spans, line.size, &mut Fixed);
            assert!(line.x >= NOTCH_ROOM, "{line:?} : dans l'encoche");
            assert!(line.x + width <= layout.size.x - LEAF_PAD + 0.1, "{line:?}");
            assert!(line.y + line.height <= layout.size.y, "{line:?}");
        }
    }

    #[test]
    fn a_call_shows_its_name_then_its_address_then_what_it_sends_and_receives() {
        let id = EntityId::Attribute(AttributeId::new());
        let body = SystemBody {
            method: HttpMethod::Post,
            input: InputOrOutput {
                values: vec![typed(id, "paiement", "Paiement")],
                text: String::new(),
            },
            output: InputOrOutput {
                values: Vec::new(),
                text: "Payé, ou refusé.".into(),
            },
            ..exit(SystemKind::HttpCall, "api.stripe.com/charges")
        };
        let layout = system("Débiter la carte", "", body);
        assert_eq!(
            texts(&layout),
            [
                "APPEL HTTP",
                "Débiter la carte",
                "POST",
                "api.stripe.com/charges",
                "→ envoyé",
                "paiement: Paiement",
                "← réponse",
                "Payé, ou refusé."
            ]
        );
        let pill = layout.pill.expect("une pastille");
        assert_eq!((pill.icon, pill.tone), (Icon::HttpCall, Tone::Exit));
        assert!(layout.method_chip.is_some() && layout.anchor(id).is_some() && !layout.elided);
        assert_eq!(layout.lines[0].spans[0].tone, Tone::Exit);
        stays_inside(&layout);
    }

    #[test]
    fn a_file_a_message_and_a_notification_show_their_destination_and_content() {
        for (kind, label, icon) in [
            (SystemKind::File, "FICHIER", Icon::File),
            (SystemKind::Message, "MESSAGE", Icon::Message),
            (SystemKind::Notification, "NOTIFICATION", Icon::Notification),
        ] {
            let mut body = exit(kind, "commandes.payees");
            body.input.text = "Numéro et montant.".into();
            let layout = system("Annoncer", "", body);
            assert_eq!(
                texts(&layout),
                [
                    label,
                    "Annoncer",
                    "commandes.payees",
                    "→ contenu",
                    "Numéro et montant."
                ]
            );
            assert_eq!(layout.pill.map(|p| p.icon), Some(icon));
            assert!(layout.method_chip.is_none());
            stays_inside(&layout);
        }
    }

    #[test]
    fn an_exit_point_without_destination_says_so_and_skips_what_is_empty() {
        let file = system("Exporter", "", exit(SystemKind::File, ""));
        assert_eq!(
            texts(&file),
            ["FICHIER", "Exporter", "destination à préciser"]
        );
        assert_eq!(file.lines[2].spans[0].tone, Tone::Soft);
        let call = SystemBody {
            method: HttpMethod::Get,
            ..exit(SystemKind::HttpCall, "")
        };
        let call = system("Interroger", "", call);
        assert_eq!(texts(&call)[2..], ["GET", "adresse à préciser"]);
        stays_inside(&call);
    }

    #[test]
    fn a_long_destination_takes_two_lines_then_loses_its_middle() {
        let two = system(
            "Exporter",
            "",
            exit(
                SystemKind::File,
                "comptabilite/factures/{annee}/{mois}/facture-{numero}.pdf",
            ),
        );
        let shown = texts(&two);
        assert_eq!(
            shown[2..],
            [
                "comptabilite/factures/{annee}/{mois}/",
                "facture-{numero}.pdf"
            ]
        );
        assert!(!two.elided);
        stays_inside(&two);

        let long = format!(
            "https://api.exemple.com/{}/paiements",
            "segment/".repeat(20)
        );
        let body = SystemBody {
            method: HttpMethod::Delete,
            ..exit(SystemKind::HttpCall, &long)
        };
        let cut = system("Débiter", "", body);
        let shown = texts(&cut);
        assert_eq!(shown.len(), 5, "{shown:?}");
        assert!(shown[3].starts_with("https://api.exemple.com/"));
        assert!(shown[4].starts_with('…') && shown[4].ends_with("/paiements"));
        assert!(cut.elided);
        stays_inside(&cut);
        // Un seul mot sans charnière tient aussi.
        stays_inside(&system(
            "A",
            "",
            exit(SystemKind::Message, &"é".repeat(300)),
        ));
    }

    #[test]
    fn a_system_counts_its_exit_points_beside_its_entry_points() {
        let body = |systems, entry_points, exit_points| SystemBody {
            kind: SystemKind::Application,
            systems,
            entry_points,
            exit_points,
            ..SystemBody::default()
        };
        let only = system("Outils", "", body(0, 0, 1));
        assert_eq!(texts(&only)[2..], ["1 point de sortie"]);
        assert_eq!(icons(&only), [Icon::Application, Icon::HttpCall]);
        assert_eq!(only.lines[2].spans[0].tone, Tone::Exit);

        let both = system("Boutique", "", body(4, 3, 2));
        assert_eq!(
            texts(&both)[2..],
            ["4 systèmes", "3 points d'entrée", "2 points de sortie"]
        );
        for layout in [only, both, system("Boutique", "", body(12, 25, 130))] {
            for (i, line) in layout.lines.iter().enumerate() {
                let width = spans_width(&line.spans, line.size, &mut Fixed);
                assert!(line.x + width <= layout.size.x - SYSTEM_PAD + 0.1);
                assert!(line.y + line.height <= layout.size.y - SYSTEM_BOTTOM + 0.01);
                assert!(!line.spans[0].text.ends_with('…'), "{line:?}");
                for other in &layout.lines[i + 1..] {
                    let apart = other.x >= line.x + width
                        || line.x >= other.x + spans_width(&other.spans, other.size, &mut Fixed)
                        || (other.y - line.y).abs() >= 14.0;
                    assert!(apart, "{line:?} {other:?}");
                }
            }
        }
    }

    #[test]
    fn a_task_says_when_it_runs_and_skips_what_is_empty() {
        let body = SystemBody {
            kind: SystemKind::Task,
            schedule: "chaque nuit à 3 h".into(),
            ..SystemBody::default()
        };
        let layout = system("Nettoyage", "", body);
        assert_eq!(texts(&layout), ["TÂCHE", "Nettoyage", "chaque nuit à 3 h"]);
        assert_eq!(icons(&layout), [Icon::Calendar]);
        assert_eq!(layout.pill.map(|p| p.icon), Some(Icon::Task));
    }

    #[test]
    fn a_reference_names_its_target_and_the_end_of_its_path() {
        let body = SystemBody {
            kind: SystemKind::Reference,
            reference: Some(crate::content::ReferenceTarget {
                id: Some(SystemId::new()),
                name: "Comptabilité".into(),
                kind: SystemKind::Standard,
                path: vec!["Back-office".into(), "a".repeat(80), "Finances".into()],
            }),
            ..SystemBody::default()
        };
        let layout = system("ignoré", "", body);
        let texts = texts(&layout);
        assert_eq!(texts[..2], ["RENVOI", "Comptabilité"]);
        assert!(texts[2].starts_with('…') && texts[2].ends_with("› Finances"));
        assert_eq!(texts[3], "Double-clic : y aller");
        assert_eq!(icons(&layout), [Icon::Reference]);
    }

    #[test]
    fn an_enumeration_lists_its_variants_without_methods() {
        let ids = [0, 1].map(|_| EntityId::Attribute(AttributeId::new()));
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: "Statut".into(),
            description: String::new(),
            position: Position::default(),
            body: NodeBody::Class(ClassBody {
                kind: ClassKind::Enumeration,
                attributes: vec![
                    typed(ids[0], "Ouverte", ""),
                    typed(ids[1], "Expédiée", "Colis"),
                ],
                methods: vec![MethodContent {
                    id: EntityId::Method(MethodId::new()),
                    name: "suivant".into(),
                    parameters: Vec::new(),
                    returns: None,
                }],
                ..ClassBody::default()
            }),
            notes: Notes::default(),
        };
        let layout = layout_node(&node, Lang::Fr, &mut Fixed);
        assert_eq!(
            texts(&layout),
            ["ÉNUM", "Statut", "| Ouverte", "| Expédiée(Colis)", "…"]
        );
        assert_eq!(icons(&layout), [Icon::Enum]);
    }

    #[test]
    fn a_commented_attribute_carries_a_bubble() {
        let id = EntityId::Attribute(AttributeId::new());
        let mut attribute = typed(id, "total", "Money");
        attribute.comment = true;
        let layout = class(ClassBody {
            attributes: vec![attribute],
            ..ClassBody::default()
        });
        assert_eq!(icons(&layout), [Icon::Comment]);
    }
}
