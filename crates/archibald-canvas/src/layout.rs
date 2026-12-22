//! Mise en page d'un nœud en unités du graphe : lignes de texte déjà coupées, filets et taille.
//! Faite une fois à l'échelle 1, elle reste identique à tous les zooms.

use crate::{
    content::{Body, ClassBody, Io, MethodContent, NodeContent, Notes, SystemBody, Typed},
    geometry::snap_up,
    glyph::Icon,
};
use archibald_core::{ClassKind, EntityId, HttpMethod, Passing, SystemKind};
use archibald_i18n::Lang;
use egui::emath::{Pos2, Rect, Vec2, pos2, vec2};

/// Hauteur à laquelle une flèche de type vise l'entête d'une classe : le milieu de son nom.
pub const CLASS_AIM: f32 = 20.0;
/// Côté du petit signe (cadenas) dans l'angle d'un système.
pub const BADGE: f32 = 14.0;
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
/// Hauteur d'une ligne de membre (attribut, méthode, paramètre) d'une classe.
pub const MEMBER_LINE: f32 = 18.0;
/// Corps des noms : plus grands que le texte qui les suit.
const SYSTEM_NAME: f32 = 17.0;
const CLASS_NAME: f32 = 15.0;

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
    Pencil,
    /// Points d'entrée.
    Entry,
    /// Points de sortie.
    Exit,
}

/// Icône posée dans un nœud, en unités du graphe depuis son coin haut-gauche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// Filet de séparation.
    Rule(f32),
    /// Filet en tirets : ce qui suit est un résumé (entrée, sortie d'une action).
    Dashed(f32),
    /// Fin d'une liste exhaustive.
    Closed(f32),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NodeLayout {
    pub size: Vec2,
    pub lines: Vec<Line>,
    pub marks: Vec<Mark>,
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
    pub glyphs: Vec<Glyph>,
    pub pill: Option<Pill>,
    /// Puce de la méthode d'un endpoint ou d'un appel HTTP.
    pub chip: Option<Rect>,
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

/// Coupe `text` pour tenir dans `max`, avec « … » à la fin. Vrai si le texte a été coupé.
pub fn elide(text: &str, face: Face, size: f32, max: f32, m: &mut dyn Measure) -> (String, bool) {
    if m.width(text, face, size) <= max {
        return (text.to_owned(), false);
    }
    let mut room = max - m.advance(face, '…') * size;
    let mut out = String::new();
    for c in text.chars() {
        room -= m.advance(face, c) * size;
        if room < 0.0 {
            break;
        }
        out.push(c);
    }
    out.truncate(out.trim_end().len());
    out.push('…');
    (out, true)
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

pub fn layout_node(node: &NodeContent, lang: Lang, m: &mut dyn Measure) -> NodeLayout {
    match &node.body {
        Body::System(body) => match body.kind {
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
        Body::Class(body) => layout_class(node, body, lang, m),
    }
}

/// Icône d'un genre de système ; aucune pour le système classique, la référence visuelle.
pub fn system_icon(kind: SystemKind) -> Option<Icon> {
    match kind {
        SystemKind::Standard => None,
        SystemKind::Application => Some(Icon::Application),
        SystemKind::External => Some(Icon::External),
        SystemKind::Action => Some(Icon::Action),
        SystemKind::Task => Some(Icon::Task),
        SystemKind::HttpEndpoint => Some(Icon::Endpoint),
        SystemKind::HttpCall => Some(Icon::HttpCall),
        SystemKind::File => Some(Icon::File),
        SystemKind::Message => Some(Icon::Message),
        SystemKind::Notification => Some(Icon::Notification),
        SystemKind::Reference => Some(Icon::Reference),
    }
}

pub fn class_icon(kind: ClassKind) -> Option<Icon> {
    match kind {
        ClassKind::Class => None,
        ClassKind::Struct => Some(Icon::Struct),
        ClassKind::Enumeration => Some(Icon::Enum),
    }
}

/// Étiquette écrite d'un genre (clé de traduction), en capitales sur la carte.
pub fn kind_label(kind: crate::content::Kind) -> Option<&'static str> {
    use crate::content::Kind;
    Some(match kind {
        Kind::System(SystemKind::Standard) | Kind::Class(ClassKind::Class) => return None,
        Kind::System(SystemKind::Application) => "node.kind_application",
        Kind::System(SystemKind::External) => "node.kind_external",
        Kind::System(SystemKind::Action) => "node.kind_action",
        Kind::System(SystemKind::Task) => "node.kind_task",
        Kind::System(SystemKind::HttpEndpoint) => "node.kind_endpoint",
        Kind::System(SystemKind::HttpCall) => "node.kind_http_call",
        Kind::System(SystemKind::File) => "node.kind_file",
        Kind::System(SystemKind::Message) => "node.kind_message",
        Kind::System(SystemKind::Notification) => "node.kind_notification",
        Kind::System(SystemKind::Reference) => "node.kind_reference",
        Kind::Class(ClassKind::Struct) => "node.kind_struct",
        Kind::Class(ClassKind::Enumeration) => "node.kind_enum",
    })
}

/// « GET », « POST »… ; rien pour une méthode non précisée.
pub fn method_text(method: HttpMethod) -> Option<&'static str> {
    Some(match method {
        HttpMethod::Unspecified => return None,
        HttpMethod::Get => "GET",
        HttpMethod::Post => "POST",
        HttpMethod::Put => "PUT",
        HttpMethod::Patch => "PATCH",
        HttpMethod::Delete => "DELETE",
        HttpMethod::Head => "HEAD",
        HttpMethod::Options => "OPTIONS",
    })
}

/// Hauteur de la bande hachurée en tête d'un système externe.
pub const BAND: f32 = 10.0;
/// Profondeur de la pointe d'un point d'entrée, et marge de texte qu'elle prend à droite.
pub const ARROW_DEPTH: f32 = 19.0;
const ARROW_ROOM: f32 = 30.0;
/// Profondeur de l'encoche d'un point de sortie, et marge de texte qu'elle prend à gauche.
pub const NOTCH_DEPTH: f32 = 18.0;
const NOTCH_ROOM: f32 = 32.0;
/// Corps des étiquettes de genre.
const LABEL: f32 = 10.5;
/// Actions montrées sur leur système, au plus.
const MAX_ACTIONS: usize = 3;

fn label_text(lang: Lang, kind: crate::content::Kind) -> Option<String> {
    kind_label(kind).map(|key| lang.tr(key).to_uppercase())
}

fn layout_system(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    let icon = system_icon(body.kind);
    let lead = if icon.is_some() { 26.0 } else { 0.0 };
    let badge = if body.strict { BADGE + 8.0 } else { 0.0 };
    let name_width =
        m.width(&node.name, Face::Title, SYSTEM_NAME) + 2.0 * SYSTEM_PAD + lead + badge + 2.0;
    let mut inside = Vec::new();
    if body.systems > 0 {
        inside.push(count(
            lang,
            "canvas.system_one",
            "canvas.system_many",
            body.systems,
        ));
    }
    if body.classes > 0 {
        inside.push(count(
            lang,
            "canvas.class_one",
            "canvas.class_many",
            body.classes,
        ));
    }
    if !body.actions.is_empty() {
        let (one, many) = ("node.action_one", "node.action_many");
        inside.push(count(lang, one, many, body.actions.len()));
    }
    if body.references > 0 {
        let (one, many) = ("node.reference_one", "node.reference_many");
        inside.push(count(lang, one, many, body.references));
    }
    if inside.is_empty() && body.entry_points == 0 && body.exit_points == 0 {
        inside.push(lang.tr("canvas.nothing_inside").to_owned());
    }
    if !body.externals.is_empty() {
        let n = body.externals.len();
        inside.push(count(
            lang,
            "canvas.external_one",
            "canvas.external_many",
            n,
        ));
    }
    let notes = indicators_width(&node.notes, m);
    let counts = point_counts(body, lang, m);
    let counted: f32 = counts.iter().map(|c| c.width + COUNT_GAP).sum();
    // Le pied élargit la carte s'il le faut, sans dépasser la largeur des plus longs noms.
    let inside = inside.join("  ·  ");
    let footer = m.width(&inside, Face::Sans, 12.0) + notes + counted + 2.0 * SYSTEM_PAD;
    // Au-delà, les points d'entrée et de sortie prennent leurs propres lignes, au-dessus du
    // reste : un nombre coupé ne dit plus rien.
    let alone = inside.is_empty() && counts.len() < 2;
    let split = !counts.is_empty() && !alone && footer > SYSTEM_WIDTH.1;
    let beside_counts = if inside.is_empty() { notes } else { -COUNT_GAP };
    let together = counted + beside_counts <= SYSTEM_WIDTH.1 - 2.0 * SYSTEM_PAD;
    let count_lines = if together { 1 } else { counts.len() };
    let extra_lines = match split {
        true => count_lines - usize::from(inside.is_empty()),
        false => 0,
    };
    let reserved = if split { notes } else { notes + counted };
    let comfortable = if node.description.len() > 60 {
        240.0
    } else {
        SYSTEM_WIDTH.0
    };
    let comfortable = comfortable.max(footer.min(SYSTEM_WIDTH.1));
    let width = snap_up(name_width.clamp(comfortable, SYSTEM_WIDTH.1));
    let inner = width - 2.0 * SYSTEM_PAD;
    let top = if body.kind == SystemKind::External {
        SYSTEM_TOP + BAND
    } else {
        SYSTEM_TOP
    };
    let mut page = Page::new(SYSTEM_PAD, top);

    if let Some(icon) = icon {
        let size = 18.0;
        let at = pos2(SYSTEM_PAD, top + (SYSTEM_NAME_LINE - size) / 2.0);
        page.glyph(icon, at, size, Tone::Ink);
        page.x += lead;
    }
    let room = inner - badge - lead;
    let (name, cut) = wrap(&node.name, Face::Title, SYSTEM_NAME, room, 2, m);
    let line = SYSTEM_NAME_LINE;
    page.paragraph(name, cut, Face::Title, Tone::Ink, SYSTEM_NAME, line);
    if let Some(label) = label_text(lang, node.kind()) {
        page.text(label, Face::Label, Tone::Soft, LABEL, 15.0);
    }
    page.x = SYSTEM_PAD;
    if !node.description.is_empty() {
        page.y += 4.0;
        let (text, cut) = wrap(&node.description, Face::Sans, 13.0, inner, 3, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 13.0, 19.0);
    }
    if !body.metadata.is_empty() {
        page.y += 8.0;
        for (field, value) in body.metadata.iter().take(MAX_METADATA) {
            let (field, _) = elide(field, Face::Sans, 12.0, inner * 0.5, m);
            let field = format!("{field} ");
            let room = inner - m.width(&field, Face::Sans, 12.0);
            let (value, cut) = elide(value, Face::Medium, 12.0, room, m);
            page.out.elided |= cut;
            page.line(
                vec![
                    Span::new(field, Face::Sans, Tone::Soft),
                    Span::new(value, Face::Medium, Tone::Ink),
                ],
                12.0,
                18.0,
            );
        }
        let hidden = body.metadata.len().saturating_sub(MAX_METADATA);
        if hidden > 0 {
            page.text(format!("+{hidden}"), Face::Sans, Tone::Soft, 12.0, 18.0);
        }
    }
    if !body.actions.is_empty() {
        page.y += 10.0;
        page.out.marks.push(Mark::Rule(page.y));
        page.y += 6.0;
        for name in body.actions.iter().take(MAX_ACTIONS) {
            let at = pos2(SYSTEM_PAD, page.y + 3.0);
            page.glyph(Icon::Action, at, 12.0, Tone::Soft);
            let (name, cut) = elide(name, Face::Sans, 12.5, inner - 18.0, m);
            page.out.elided |= cut;
            page.x = SYSTEM_PAD + 18.0;
            page.text(name, Face::Sans, Tone::Ink, 12.5, 18.0);
            page.x = SYSTEM_PAD;
        }
        let hidden = body.actions.len().saturating_sub(MAX_ACTIONS);
        if hidden > 0 {
            let (one, many) = ("node.more_actions_one", "node.more_actions_many");
            page.text(
                count(lang, one, many, hidden),
                Face::Sans,
                Tone::Soft,
                12.0,
                18.0,
            );
        }
    }

    const FOOT: f32 = 16.0;
    const ABOVE_RULE: f32 = 10.0;
    const BELOW_RULE: f32 = 8.0;
    const LINE: f32 = 18.0;
    let extra = extra_lines as f32 * LINE;
    let height = snap_up(page.y + ABOVE_RULE + BELOW_RULE + extra + FOOT + SYSTEM_BOTTOM);
    page.y = height - SYSTEM_BOTTOM - FOOT - extra;
    page.out.marks.push(Mark::Rule(page.y - BELOW_RULE));
    page.out.footer = page.y - BELOW_RULE;
    let (text, _) = elide(&inside, Face::Sans, 12.0, inner - reserved, m);
    let mut x = match text.is_empty() || split {
        true => 0.0,
        false => m.width(&text, Face::Sans, 12.0) + COUNT_GAP,
    };
    let mut count_y = page.y;
    page.y += extra;
    let y = page.y;
    if !text.is_empty() {
        page.text(text, Face::Sans, Tone::Soft, 12.0, FOOT);
    }
    for (i, count) in counts.iter().enumerate() {
        if i > 0 && split && !together {
            count_y += LINE;
            x = 0.0;
        }
        let left = SYSTEM_PAD + x;
        page.glyph(count.icon, pos2(left, count_y + 2.0), 12.0, count.tone);
        let room = inner - x - 16.0 - if count_y < y { 0.0 } else { notes };
        let (text, _) = elide(&count.text, Face::Strong, 12.0, room, m);
        let left = left + 16.0;
        page.line_at(left, count_y, text, Face::Strong, count.tone, 12.0, FOOT);
        x += count.width + COUNT_GAP;
    }
    page.indicators(&node.notes, width - SYSTEM_PAD, y, FOOT, m);
    page.out.size = vec2(width, height);
    page.out
}

/// Espace entre deux nombres du pied d'un système.
const COUNT_GAP: f32 = 14.0;

/// Nombre de points d'entrée ou de sortie, au pied de leur système.
struct PointCount {
    icon: Icon,
    tone: Tone,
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
    let shown = all.into_iter().filter(|(n, ..)| *n > 0);
    shown
        .map(|(n, icon, tone, (one, many))| {
            let text = count(lang, one, many, n);
            let width = 16.0 + m.width(&text, Face::Strong, 12.0);
            PointCount {
                icon,
                tone,
                text,
                width,
            }
        })
        .collect()
}

/// Place prise par les indicateurs (commentaire, liens) d'un nœud.
fn indicators_width(notes: &Notes, m: &mut dyn Measure) -> f32 {
    let mut width = 0.0;
    if notes.comment {
        width += 14.0 + 8.0;
    }
    if notes.links > 0 {
        width += 14.0 + 3.0 + m.width(&notes.links.to_string(), Face::Sans, 12.0) + 8.0;
    }
    width
}

/// Marge gauche des cartes d'action, de point d'entrée et de référence.
const LEAF_PAD: f32 = 16.0;
const LEAF_TOP: f32 = 14.0;
/// Colonne des intitulés « → entrée », « ← sortie ».
const IO_LABEL: f32 = 54.0;
const IO_TEXT: usize = 60;
/// Corps des valeurs typées.
const IO_MONO: f32 = 11.5;

fn layout_action(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const NAME: f32 = 14.0;
    let lead = 24.0;
    let labels = [
        format!("→ {}", lang.tr("node.input")),
        format!("← {}", lang.tr("node.output")),
    ];
    let column = io_column(&labels, m);
    let mut widest = m.width(&node.name, Face::Title, NAME) + lead;
    for io in [&body.input, &body.output] {
        let spans = io_spans(io, lang);
        widest = widest.max(column + width_of(&spans, IO_MONO, m));
    }
    let width = snap_up((widest + 2.0 * LEAF_PAD + 2.0).clamp(220.0, 300.0));
    let inner = width - 2.0 * LEAF_PAD;
    let mut page = Page::new(LEAF_PAD, LEAF_TOP);
    page.glyph(
        Icon::Action,
        pos2(LEAF_PAD, LEAF_TOP + 2.0),
        16.0,
        Tone::Ink,
    );
    page.x += lead;
    let (name, cut) = wrap(&node.name, Face::Title, NAME, inner - lead, 2, m);
    page.paragraph(name, cut, Face::Title, Tone::Ink, NAME, 20.0);
    page.x = LEAF_PAD;
    if !node.description.is_empty() {
        page.y += 2.0;
        let (text, cut) = wrap(&node.description, Face::Sans, 12.0, inner, 2, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 12.0, 17.0);
    }
    page.y += 8.0;
    page.out.marks.push(Mark::Dashed(page.y));
    page.y += 7.0;
    for (label, io) in labels.into_iter().zip([&body.input, &body.output]) {
        io_rows(&mut page, &label, io, (column, inner), lang, m);
    }
    finish_leaf(&mut page, &node.notes, width, LEAF_PAD, m);
    page.out
}

/// Une entrée ou une sortie : son intitulé dans une colonne de largeur `column`, puis ses valeurs
/// typées et son texte libre, à partir de `page.x` et sur une largeur `inner`.
fn io_rows(
    page: &mut Page,
    label: &str,
    io: &Io,
    (column, inner): (f32, f32),
    lang: Lang,
    m: &mut dyn Measure,
) {
    const LINE: f32 = 18.0;
    let (label, _) = elide(label, Face::Sans, 12.0, column - 4.0, m);
    let left = page.x;
    page.line_at(left, page.y, label, Face::Sans, Tone::Soft, 12.0, LINE);
    let x = left + column;
    let room = inner - column;
    if io.is_empty() {
        page.line_at(x, page.y, "—".into(), Face::Sans, Tone::Soft, 12.0, LINE);
        page.y += LINE;
        return;
    }
    if !io.values.is_empty() {
        let (spans, cut) = elide_spans(io_spans(io, lang), IO_MONO, room, m);
        page.out.elided |= cut;
        page.out.lines.push(Line {
            x,
            y: page.y,
            size: IO_MONO,
            height: LINE,
            spans,
        });
        let middle = page.y + LINE / 2.0;
        (page.out.anchors).extend(io.values.iter().map(|v| (v.id, middle)));
        page.y += LINE;
    }
    if !io.text.is_empty() {
        let short: String = io.text.chars().take(IO_TEXT).collect();
        let (text, cut) = elide(&short, Face::Sans, 12.0, room, m);
        page.out.elided |= cut || short.len() < io.text.len();
        page.line_at(x, page.y, text, Face::Sans, Tone::Soft, 12.0, LINE);
        page.y += LINE;
    }
}

/// Largeur de la colonne des intitulés : plus large pour une langue aux mots plus longs.
fn io_column(labels: &[String], m: &mut dyn Measure) -> f32 {
    let widths = labels.iter().map(|l| m.width(l, Face::Sans, 12.0) + 8.0);
    widths.fold(IO_LABEL, f32::max).min(90.0)
}

/// Valeurs typées d'une entrée ou d'une sortie, séparées par des virgules.
fn io_spans(io: &Io, lang: Lang) -> Vec<Span> {
    let mut spans = Vec::new();
    for (i, value) in io.values.iter().enumerate() {
        if i > 0 {
            spans.push(Span::new(", ", Face::Mono, Tone::Soft));
        }
        typed_spans(value, lang, &mut spans);
    }
    spans
}

/// Pied d'une petite carte : ses indicateurs, puis la marge du bas.
fn finish_leaf(page: &mut Page, notes: &Notes, width: f32, right: f32, m: &mut dyn Measure) {
    if notes.any() {
        page.y += 2.0;
        page.indicators(notes, width - right, page.y, 16.0, m);
        page.y += 16.0;
    }
    page.out.size = vec2(width, snap_up(page.y + 12.0));
}

fn layout_entry(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const NAME: f32 = 14.0;
    const PILL: f32 = 24.0;
    let endpoint = body.kind == SystemKind::HttpEndpoint;
    let method = method_text(body.method).filter(|_| endpoint);
    let route = if body.route.is_empty() {
        "/"
    } else {
        body.route.as_str()
    };
    let chip = method.map_or(0.0, |text| m.width(text, Face::Mono, 12.0) + 14.0);
    let mut widest = m.width(&node.name, Face::Title, NAME);
    if endpoint {
        widest = widest.max(chip + 8.0 + m.width(route, Face::Mono, 13.0));
    }
    let width = snap_up((widest + LEAF_PAD + ARROW_ROOM + 2.0).clamp(240.0, 320.0));
    let inner = width - LEAF_PAD - ARROW_ROOM;
    let mut page = Page::new(LEAF_PAD, LEAF_TOP);
    let icon = if endpoint { Icon::Endpoint } else { Icon::Task };
    page.out.pill = Some(Pill {
        center: pos2(LEAF_PAD + PILL / 2.0, LEAF_TOP + PILL / 2.0),
        radius: PILL / 2.0,
        icon,
        tone: Tone::Entry,
    });
    if let Some(label) = label_text(lang, node.kind()) {
        let x = LEAF_PAD + PILL + 8.0;
        let (label, _) = elide(&label, Face::Label, LABEL, inner - PILL - 8.0, m);
        let y = LEAF_TOP + (PILL - 15.0) / 2.0;
        page.line_at(x, y, label, Face::Label, Tone::Entry, LABEL, 15.0);
    }
    page.y = LEAF_TOP + PILL + 8.0;
    if endpoint {
        let mut x = LEAF_PAD;
        if let Some(text) = method {
            let rect = Rect::from_min_size(pos2(x, page.y), vec2(chip, 20.0));
            page.out.chip = Some(rect);
            page.line_at(
                x + 7.0,
                page.y,
                text.into(),
                Face::Mono,
                Tone::Ink,
                12.0,
                20.0,
            );
            x += chip + 8.0;
        }
        let room = inner - (x - LEAF_PAD);
        let (route, cut) = elide(route, Face::Mono, 13.0, room, m);
        page.out.elided |= cut;
        page.line_at(x, page.y, route, Face::Mono, Tone::Ink, 13.0, 20.0);
        page.y += 26.0;
    }
    let (name, cut) = wrap(&node.name, Face::Title, NAME, inner, 2, m);
    page.paragraph(name, cut, Face::Title, Tone::Ink, NAME, 20.0);
    if !endpoint {
        page.y += 2.0;
        for (icon, text) in [
            (Icon::Calendar, &body.schedule),
            (Icon::Loop, &body.recurrence),
        ] {
            if text.is_empty() {
                continue;
            }
            page.glyph(icon, pos2(LEAF_PAD, page.y + 3.0), 12.0, Tone::Soft);
            let (text, cut) = elide(text, Face::Sans, 12.0, inner - 18.0, m);
            page.out.elided |= cut;
            page.line_at(
                LEAF_PAD + 18.0,
                page.y,
                text,
                Face::Sans,
                Tone::Soft,
                12.0,
                18.0,
            );
            page.y += 18.0;
        }
    }
    if !node.description.is_empty() {
        page.y += 2.0;
        let (text, cut) = wrap(&node.description, Face::Sans, 12.0, inner, 2, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 12.0, 17.0);
    }
    finish_leaf(&mut page, &node.notes, width, ARROW_ROOM, m);
    page.out
}

/// Un point de sortie : ce qu'il est, son nom, où il écrit, puis ce qu'il envoie et reçoit.
fn layout_exit(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const NAME: f32 = 14.0;
    const PLACE: f32 = 12.5;
    const PILL: f32 = 24.0;
    const LINE: f32 = 20.0;
    let call = body.kind == SystemKind::HttpCall;
    let method = method_text(body.method).filter(|_| call);
    let chip = method.map_or(0.0, |text| m.width(text, Face::Mono, 12.0) + 14.0);
    let lead = if method.is_some() { chip + 8.0 } else { 0.0 };
    let place = body.place();
    // Rien de décrit : la ligne ne s'affiche pas, comme sur un point d'entrée.
    let (labels, ios): (Vec<String>, Vec<&Io>) = exit_ios(body)
        .into_iter()
        .filter(|(.., io)| !io.is_empty())
        .map(|(arrow, key, _, io)| (format!("{arrow} {}", lang.tr(key)), io))
        .unzip();
    let column = io_column(&labels, m);

    let mut widest = m.width(&node.name, Face::Title, NAME);
    widest = widest.max(lead + m.width(place, Face::Mono, PLACE));
    for io in &ios {
        let values = width_of(&io_spans(io, lang), IO_MONO, m);
        let text = m.width(&io.text, Face::Sans, 12.0);
        widest = widest.max(column + values.max(text));
    }
    let width = snap_up((widest + NOTCH_ROOM + LEAF_PAD + 2.0).clamp(240.0, 320.0));
    let inner = width - NOTCH_ROOM - LEAF_PAD;
    let mut page = Page::new(NOTCH_ROOM, LEAF_TOP);
    page.out.pill = system_icon(body.kind).map(|icon| Pill {
        center: pos2(NOTCH_ROOM + PILL / 2.0, LEAF_TOP + PILL / 2.0),
        radius: PILL / 2.0,
        icon,
        tone: Tone::Exit,
    });
    if let Some(label) = label_text(lang, node.kind()) {
        let x = NOTCH_ROOM + PILL + 8.0;
        let (label, _) = elide(&label, Face::Label, LABEL, inner - PILL - 8.0, m);
        let y = LEAF_TOP + (PILL - 15.0) / 2.0;
        page.line_at(x, y, label, Face::Label, Tone::Exit, LABEL, 15.0);
    }
    page.y = LEAF_TOP + PILL + 6.0;
    let (name, cut) = wrap(&node.name, Face::Title, NAME, inner, 2, m);
    page.paragraph(name, cut, Face::Title, Tone::Ink, NAME, LINE);
    page.y += if method.is_some() { 6.0 } else { 2.0 };
    if let Some(text) = method {
        let rect = Rect::from_min_size(pos2(page.x, page.y), vec2(chip, LINE));
        page.out.chip = Some(rect);
        let x = page.x + 7.0;
        page.line_at(x, page.y, text.into(), Face::Mono, Tone::Ink, 12.0, LINE);
    }
    page.x += lead;
    if place.is_empty() {
        let (text, _) = elide(
            lang.tr(missing_place(body)),
            Face::Sans,
            12.0,
            inner - lead,
            m,
        );
        page.text(text, Face::Sans, Tone::Soft, 12.0, LINE);
    } else {
        let (lines, cut) = wrap_place(place, Face::Mono, PLACE, inner - lead, m);
        page.paragraph(lines, cut, Face::Mono, Tone::Ink, PLACE, LINE);
    }
    page.x = NOTCH_ROOM;
    page.y += 4.0;
    for (label, io) in labels.iter().zip(ios) {
        io_rows(&mut page, label, io, (column, inner), lang, m);
    }
    if !node.description.is_empty() {
        page.y += 2.0;
        let (text, cut) = wrap(&node.description, Face::Sans, 12.0, inner, 2, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 12.0, 17.0);
    }
    finish_leaf(&mut page, &node.notes, width, LEAF_PAD, m);
    page.out
}

/// Ce qu'un point de sortie envoie, puis reçoit : flèche, intitulé, phrase lue (clés de
/// traduction) et contenu. Seul l'appel HTTP reçoit une réponse.
pub fn exit_ios(body: &SystemBody) -> Vec<(char, &'static str, &'static str, &Io)> {
    if body.kind == SystemKind::HttpCall {
        vec![
            ('→', "node.sent", "node.sent_is", &body.input),
            ('←', "node.response", "node.response_is", &body.output),
        ]
    } else {
        vec![('→', "node.content", "node.content_is", &body.input)]
    }
}

/// Ce qu'on dit d'un point de sortie qui ne sait pas encore où il écrit (clé de traduction).
pub fn missing_place(body: &SystemBody) -> &'static str {
    match body.kind {
        SystemKind::HttpCall => "node.no_address",
        _ => "node.no_destination",
    }
}

/// Une adresse ou un chemin sur deux lignes au plus. Trop long, il perd son milieu : son début
/// dit chez qui l'on écrit, sa fin dit quoi.
fn wrap_place(
    text: &str,
    face: Face,
    size: f32,
    max: f32,
    m: &mut dyn Measure,
) -> (Vec<String>, bool) {
    let (lines, cut) = wrap(text, face, size, max, 2, m);
    let [first, _] = &lines[..] else {
        return (lines, cut);
    };
    if !cut {
        return (lines, false);
    }
    let rest = text.get(first.len()..).unwrap_or_default();
    let (last, _) = elide_start(rest, face, size, max, m);
    (vec![first.clone(), last], true)
}

fn layout_reference(body: &SystemBody, lang: Lang, m: &mut dyn Measure) -> NodeLayout {
    const NAME: f32 = 15.0;
    let empty = crate::content::Aim {
        target: None,
        name: String::new(),
        kind: SystemKind::Standard,
        path: Vec::new(),
    };
    let aim = body.reference.as_ref().unwrap_or(&empty);
    let missing = aim.target.is_none();
    let name = if missing {
        lang.tr("node.reference_missing").to_owned()
    } else {
        aim.name.clone()
    };
    let icon = system_icon(aim.kind).filter(|_| !missing);
    let lead = if icon.is_some() { 18.0 } else { 0.0 };
    let widest = m.width(&name, Face::Title, NAME) + lead;
    let width = snap_up((widest + 2.0 * LEAF_PAD + 2.0).clamp(220.0, 280.0));
    let inner = width - 2.0 * LEAF_PAD;
    let mut page = Page::new(LEAF_PAD, LEAF_TOP);
    page.glyph(
        Icon::Reference,
        pos2(LEAF_PAD, LEAF_TOP + 1.0),
        14.0,
        Tone::Soft,
    );
    let label = lang.tr("node.kind_reference").to_uppercase();
    page.line_at(
        LEAF_PAD + 20.0,
        LEAF_TOP,
        label,
        Face::Label,
        Tone::Soft,
        LABEL,
        16.0,
    );
    page.y = LEAF_TOP + 22.0;
    if let Some(icon) = icon {
        page.glyph(icon, pos2(LEAF_PAD, page.y + 4.0), 12.0, Tone::Ink);
        page.x += lead;
    }
    let tone = if missing { Tone::Soft } else { Tone::Ink };
    let (lines, cut) = wrap(&name, Face::Title, NAME, inner - lead, 2, m);
    page.paragraph(lines, cut, Face::Title, tone, NAME, 20.0);
    page.x = LEAF_PAD;
    if !aim.path.is_empty() {
        let path = aim.path.join(" › ");
        let (path, cut) = elide_start(&path, Face::Sans, 12.0, inner, m);
        page.out.elided |= cut;
        page.text(path, Face::Sans, Tone::Soft, 12.0, 17.0);
    }
    page.y += 6.0;
    let hint = lang.tr("node.reference_hint");
    let (hint, _) = elide(hint, Face::Sans, 11.5, inner, m);
    page.text(hint, Face::Sans, Tone::Soft, 11.5, 16.0);
    page.out.size = vec2(width, snap_up(page.y + 12.0));
    page.out
}

/// Comme [`elide`], mais garde la fin : « … › Finances › Comptabilité ».
pub fn elide_start(
    text: &str,
    face: Face,
    size: f32,
    max: f32,
    m: &mut dyn Measure,
) -> (String, bool) {
    if m.width(text, face, size) <= max {
        return (text.to_owned(), false);
    }
    let mut room = max - m.advance(face, '…') * size;
    let mut kept = Vec::new();
    for c in text.chars().rev() {
        room -= m.advance(face, c) * size;
        if room < 0.0 {
            break;
        }
        kept.push(c);
    }
    let tail: String = kept.into_iter().rev().collect();
    (format!("…{}", tail.trim_start()), true)
}

fn layout_class(
    node: &NodeContent,
    body: &ClassBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const MONO: f32 = 12.0;
    let limit = CLASS_WIDTH.1 - 2.0 * CLASS_PAD;
    let variants = body.kind == ClassKind::Enumeration;
    let mut attributes = Vec::new();
    for attribute in &body.attributes {
        let mut spans = Vec::new();
        if variants {
            variant_spans(attribute, &mut spans);
        } else {
            typed_spans(attribute, lang, &mut spans);
        }
        attributes.push(Row {
            spans,
            row: attribute.id,
            anchors: vec![attribute.id],
            comment: attribute.comment,
        });
    }
    // Une structure ou une énumération n'a pas de comportement propre.
    let with_methods = body.kind == ClassKind::Class;
    let mut methods = Vec::new();
    if with_methods {
        for method in &body.methods {
            method_rows(method, lang, limit, MONO, m, &mut methods);
        }
    }
    let icon = class_icon(body.kind);
    let lead = if icon.is_some() { 22.0 } else { 0.0 };
    let label = label_text(lang, node.kind());
    let label_width = label
        .as_ref()
        .map_or(0.0, |l| m.width(l, Face::Label, LABEL) + 10.0);

    let mut widest = m.width(&node.name, Face::Title, CLASS_NAME) + lead + label_width;
    for row in attributes.iter().chain(&methods) {
        let comment = if row.comment { 16.0 } else { 0.0 };
        widest = widest.max(width_of(&row.spans, MONO, m) + comment);
    }
    // Deux unités de jeu : l'avance des caractères varie un peu selon la taille dessinée.
    let width = snap_up((widest + 2.0 * CLASS_PAD + 2.0).clamp(CLASS_WIDTH.0, CLASS_WIDTH.1));
    let inner = width - 2.0 * CLASS_PAD;
    let mut page = Page::new(CLASS_PAD, CLASS_TOP);

    if let Some(icon) = icon {
        page.glyph(icon, pos2(CLASS_PAD, CLASS_TOP + 2.0), 16.0, Tone::Ink);
    }
    if let Some(label) = label {
        let x = width - CLASS_PAD - label_width + 10.0;
        let y = CLASS_TOP + 2.5;
        page.line_at(x, y, label, Face::Label, Tone::Soft, LABEL, 15.0);
    }
    let room = (inner - lead - label_width).max(inner * 0.4);
    let (name, cut) = elide(&node.name, Face::Title, CLASS_NAME, room, m);
    page.out.elided |= cut;
    page.x += lead;
    page.text(name, Face::Title, Tone::Ink, CLASS_NAME, 20.0);
    page.x = CLASS_PAD;
    if !node.description.is_empty() {
        let (text, cut) = wrap(&node.description, Face::Sans, 12.0, inner, 2, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 12.0, 16.0);
    }
    page.y += 8.0;
    page.out.header = page.y;
    let mut sections = vec![(attributes, body.attributes_exhaustive)];
    if with_methods {
        sections.push((methods, body.methods_exhaustive));
    }
    let last_closed = sections.last().is_some_and(|(_, closed)| *closed);
    for (i, (rows, closed)) in sections.into_iter().enumerate() {
        if i > 0 {
            page.out.marks.push(Mark::Rule(page.y));
        }
        page.y += 6.0;
        let empty = rows.is_empty();
        for row in rows {
            let comment = if row.comment { 16.0 } else { 0.0 };
            let (spans, cut) = elide_spans(row.spans, MONO, inner - comment, m);
            page.out.elided |= cut;
            let top = page.y;
            if row.comment {
                let x = CLASS_PAD + width_of(&spans, MONO, m) + 4.0;
                page.glyph(Icon::Comment, pos2(x, top + 3.0), 12.0, Tone::Soft);
            }
            page.line(spans, MONO, MEMBER_LINE);
            match page.out.rows.last_mut() {
                // Les lignes d'une même méthode forment une seule bande.
                Some((id, _, bottom)) if *id == row.row => *bottom = page.y,
                _ => page.out.rows.push((row.row, top, page.y)),
            }
            let middle = (top + page.y) / 2.0;
            page.out
                .anchors
                .extend(row.anchors.into_iter().map(|a| (a, middle)));
        }
        if closed {
            if empty {
                page.text(lang.tr("canvas.none"), Face::Sans, Tone::Soft, 12.0, 18.0);
            }
            page.y += 4.0;
            page.out.marks.push(Mark::Closed(page.y));
            page.y += 8.0;
        } else {
            page.text("…", Face::Mono, Tone::Soft, MONO, 15.0);
            page.y += 5.0;
        }
    }
    if node.notes.any() {
        page.indicators(&node.notes, width - CLASS_PAD, page.y, 16.0, m);
        page.y += 16.0 + 8.0;
    }
    let height = snap_up(page.y);
    // Le dernier filet suit l'arrondi de la hauteur, pour rester à égale distance du bord.
    if last_closed
        && !node.notes.any()
        && let Some(Mark::Closed(y)) = page.out.marks.last_mut()
    {
        *y = height - 8.0;
    }
    page.out.size = vec2(width, height);
    page.out
}

struct Row {
    spans: Vec<Span>,
    row: EntityId,
    anchors: Vec<EntityId>,
    comment: bool,
}

/// Variante d'une énumération : `| Expédiée(Colis)`.
fn variant_spans(typed: &Typed, out: &mut Vec<Span>) {
    out.push(Span::new("| ", Face::Mono, Tone::Soft));
    out.push(Span::new(&typed.name, Face::Mono, Tone::Ink));
    if typed.ty.is_empty() {
        return;
    }
    out.push(Span::new("(", Face::Mono, Tone::Soft));
    type_spans(typed, out);
    out.push(Span::new(")", Face::Mono, Tone::Soft));
}

fn type_spans(typed: &Typed, out: &mut Vec<Span>) {
    for (text, class) in &typed.ty {
        let tone = if *class { Tone::Pencil } else { Tone::Soft };
        out.push(Span::new(text, Face::Mono, tone));
    }
}

fn typed_spans(typed: &Typed, lang: Lang, out: &mut Vec<Span>) {
    if !typed.name.is_empty() && !matches!(typed.id, EntityId::ReturnValue(_)) {
        out.push(Span::new(&typed.name, Face::Mono, Tone::Ink));
    }
    if typed.ty.is_empty() {
        return;
    }
    let mut lead = String::from(": ");
    match typed.passing {
        Passing::Unspecified => {}
        Passing::Copy => lead += lang.tr("canvas.by_copy"),
        Passing::Reference => lead += lang.tr("canvas.by_reference"),
    }
    if typed.passing != Passing::Unspecified {
        lead.push(' ');
    }
    out.push(Span::new(lead, Face::Mono, Tone::Soft));
    type_spans(typed, out);
}

/// La signature sur une ligne si elle tient, sinon un paramètre par ligne.
fn method_rows(
    method: &MethodContent,
    lang: Lang,
    limit: f32,
    size: f32,
    m: &mut dyn Measure,
    out: &mut Vec<Row>,
) {
    let punctuation = |text: &str| Span::new(text, Face::Mono, Tone::Soft);
    let name = Span::new(&method.name, Face::Mono, Tone::Ink);
    let mut spans = vec![name.clone(), punctuation("(")];
    for (i, parameter) in method.parameters.iter().enumerate() {
        if i > 0 {
            spans.push(punctuation(", "));
        }
        typed_spans(parameter, lang, &mut spans);
    }
    let mut ending = vec![punctuation(")")];
    if let Some(returned) = &method.returns {
        typed_spans(returned, lang, &mut ending);
    }
    spans.extend(ending.iter().cloned());
    let returned = method.returns.iter().map(|r| r.id);
    if method.parameters.is_empty() || width_of(&spans, size, m) <= limit {
        let parameters = method.parameters.iter().map(|p| p.id);
        out.push(Row {
            spans,
            row: method.id,
            anchors: parameters.chain(returned).collect(),
            comment: false,
        });
        return;
    }
    let mut row = |spans, anchors| {
        out.push(Row {
            spans,
            row: method.id,
            anchors,
            comment: false,
        });
    };
    row(vec![name, punctuation("(")], Vec::new());
    for (i, parameter) in method.parameters.iter().enumerate() {
        let mut spans = vec![punctuation("  ")];
        typed_spans(parameter, lang, &mut spans);
        if i + 1 < method.parameters.len() {
            spans.push(punctuation(","));
        }
        row(spans, vec![parameter.id]);
    }
    row(ending, returned.collect());
}

fn width_of(spans: &[Span], size: f32, m: &mut dyn Measure) -> f32 {
    spans.iter().map(|s| m.width(&s.text, s.face, size)).sum()
}

fn elide_spans(spans: Vec<Span>, size: f32, max: f32, m: &mut dyn Measure) -> (Vec<Span>, bool) {
    if width_of(&spans, size, m) <= max {
        return (spans, false);
    }
    // Le nom cède d'abord de la place, jusqu'à la moitié : son type renseigne autant que lui.
    let mut spans = spans;
    if let Some(i) = spans.iter().position(|s| s.tone == Tone::Ink) {
        let rest = width_of(&spans[..i], size, m) + width_of(&spans[i + 1..], size, m);
        let room = (max - rest).max(max / 2.0);
        let (name, _) = elide(&spans[i].text, spans[i].face, size, room, m);
        spans[i].text = name;
        if width_of(&spans, size, m) <= max {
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
        let (text, _) = elide(&span.text, span.face, size, room.min(width - 0.01), m);
        span.text = text;
        out.push(span);
        break;
    }
    (out, true)
}

/// Curseur vertical de mise en page.
struct Page {
    x: f32,
    y: f32,
    out: NodeLayout,
}

impl Page {
    fn new(x: f32, y: f32) -> Self {
        Self {
            x,
            y,
            out: NodeLayout::default(),
        }
    }

    fn line(&mut self, spans: Vec<Span>, size: f32, height: f32) {
        self.out.lines.push(Line {
            x: self.x,
            y: self.y,
            size,
            height,
            spans,
        });
        self.y += height;
    }

    fn text(&mut self, text: impl Into<String>, face: Face, tone: Tone, size: f32, height: f32) {
        self.line(vec![Span::new(text, face, tone)], size, height);
    }

    /// Une ligne posée à un endroit précis, sans avancer le curseur.
    #[expect(
        clippy::too_many_arguments,
        reason = "une ligne de texte, tout simplement"
    )]
    fn line_at(
        &mut self,
        x: f32,
        y: f32,
        text: String,
        face: Face,
        tone: Tone,
        size: f32,
        height: f32,
    ) {
        self.out.lines.push(Line {
            x,
            y,
            size,
            height,
            spans: vec![Span::new(text, face, tone)],
        });
    }

    fn glyph(&mut self, icon: Icon, at: Pos2, size: f32, tone: Tone) {
        let rect = Rect::from_min_size(at, Vec2::splat(size));
        self.out.glyphs.push(Glyph { icon, rect, tone });
    }

    /// Indicateurs (commentaire, liens) alignés à droite sur `right`, dans une ligne de hauteur
    /// `height` commençant en `y`.
    fn indicators(&mut self, notes: &Notes, right: f32, y: f32, height: f32, m: &mut dyn Measure) {
        const SIZE: f32 = 14.0;
        let mut x = right;
        let top = y + (height - SIZE) / 2.0;
        if notes.links > 0 {
            let n = notes.links.to_string();
            let width = m.width(&n, Face::Sans, 12.0);
            x -= width;
            self.line_at(x, y, n, Face::Sans, Tone::Soft, 12.0, height);
            x -= 3.0 + SIZE;
            self.glyph(Icon::Link, pos2(x, top), SIZE, Tone::Soft);
            x -= 8.0;
        }
        if notes.comment {
            x -= SIZE;
            self.glyph(Icon::Comment, pos2(x, top), SIZE, Tone::Soft);
        }
    }

    fn paragraph(
        &mut self,
        lines: Vec<String>,
        cut: bool,
        face: Face,
        tone: Tone,
        size: f32,
        height: f32,
    ) {
        self.out.elided |= cut;
        for line in lines {
            self.text(line, face, tone, size, height);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use archibald_core::{AttributeId, MethodId, NodeId, ParameterId, Position, SystemId};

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
            body: Body::System(Box::new(body)),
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
            body: Body::Class(body),
            notes: Notes::default(),
        };
        layout_node(&node, Lang::Fr, &mut Fixed)
    }

    fn typed(id: EntityId, name: &str, ty: &str) -> Typed {
        Typed {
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
        let closed = layout.marks.iter().filter(|m| matches!(m, Mark::Closed(_)));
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
            let width = width_of(&line.spans, line.size, &mut Fixed);
            assert!(line.x + width <= layout.size.x - CLASS_PAD + 0.1);
        }
        assert!(layout.elided);
    }

    fn glyphs(layout: &NodeLayout) -> Vec<Icon> {
        layout.glyphs.iter().map(|g| g.icon).collect()
    }

    #[test]
    fn a_classic_system_has_neither_icon_nor_label() {
        let layout = system("Paiement", "", SystemBody::default());
        assert!(layout.glyphs.is_empty());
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
        assert_eq!(glyphs(&layout), [Icon::Application, Icon::Endpoint]);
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
        assert_eq!(glyphs(&layout), [Icon::Action; 3]);
    }

    #[test]
    fn an_external_system_leaves_room_for_its_band() {
        let body = SystemBody {
            kind: SystemKind::External,
            ..SystemBody::default()
        };
        let layout = system("Banque", "", body);
        assert_eq!(texts(&layout)[..2], ["Banque", "EXTERNE"]);
        assert!(layout.lines[0].y >= SYSTEM_TOP + BAND);
        assert_eq!(glyphs(&layout), [Icon::External]);
    }

    #[test]
    fn comments_and_links_are_signalled_at_the_right() {
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: "A".into(),
            description: String::new(),
            position: Position::default(),
            body: Body::System(Box::default()),
            notes: Notes {
                comment: true,
                links: 2,
                first_link: None,
            },
        };
        let layout = layout_node(&node, Lang::Fr, &mut Fixed);
        assert_eq!(glyphs(&layout), [Icon::Link, Icon::Comment]);
        let right = layout
            .glyphs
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
            input: Io {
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
        assert!(layout.marks.iter().any(|m| matches!(m, Mark::Dashed(_))));
        assert!(layout.anchor(id).is_some());
        assert_eq!(glyphs(&layout), [Icon::Action]);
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
        assert!(layout.chip.is_some());
        let pill = layout.pill.expect("une pastille");
        assert_eq!(pill.icon, Icon::Endpoint);
        // La pointe garde sa marge : aucun texte ne s'y avance.
        for line in &layout.lines {
            let width = width_of(&line.spans, line.size, &mut Fixed);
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
        assert!(bare.chip.is_none());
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
            let width = width_of(&line.spans, line.size, &mut Fixed);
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
            input: Io {
                values: vec![typed(id, "paiement", "Paiement")],
                text: String::new(),
            },
            output: Io {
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
        assert!(layout.chip.is_some() && layout.anchor(id).is_some() && !layout.elided);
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
            assert!(layout.chip.is_none());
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
        assert_eq!(glyphs(&only), [Icon::Application, Icon::HttpCall]);
        assert_eq!(only.lines[2].spans[0].tone, Tone::Exit);

        let both = system("Boutique", "", body(4, 3, 2));
        assert_eq!(
            texts(&both)[2..],
            ["4 systèmes", "3 points d'entrée", "2 points de sortie"]
        );
        for layout in [only, both, system("Boutique", "", body(12, 25, 130))] {
            for (i, line) in layout.lines.iter().enumerate() {
                let width = width_of(&line.spans, line.size, &mut Fixed);
                assert!(line.x + width <= layout.size.x - SYSTEM_PAD + 0.1);
                assert!(line.y + line.height <= layout.size.y - SYSTEM_BOTTOM + 0.01);
                assert!(!line.spans[0].text.ends_with('…'), "{line:?}");
                for other in &layout.lines[i + 1..] {
                    let apart = other.x >= line.x + width
                        || line.x >= other.x + width_of(&other.spans, other.size, &mut Fixed)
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
        assert_eq!(glyphs(&layout), [Icon::Calendar]);
        assert_eq!(layout.pill.map(|p| p.icon), Some(Icon::Task));
    }

    #[test]
    fn a_reference_names_its_target_and_the_end_of_its_path() {
        let body = SystemBody {
            kind: SystemKind::Reference,
            reference: Some(crate::content::Aim {
                target: Some(SystemId::new()),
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
        assert_eq!(glyphs(&layout), [Icon::Reference]);
    }

    #[test]
    fn an_enumeration_lists_its_variants_without_methods() {
        let ids = [0, 1].map(|_| EntityId::Attribute(AttributeId::new()));
        let node = NodeContent {
            id: NodeId::System(SystemId::new()),
            name: "Statut".into(),
            description: String::new(),
            position: Position::default(),
            body: Body::Class(ClassBody {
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
        assert_eq!(glyphs(&layout), [Icon::Enum]);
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
        assert_eq!(glyphs(&layout), [Icon::Comment]);
    }
}
