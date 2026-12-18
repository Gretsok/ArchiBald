//! Mise en page d'un nœud en unités du graphe : lignes de texte déjà coupées, filets et taille.
//! Faite une fois à l'échelle 1, elle reste identique à tous les zooms.

use crate::{
    content::{Body, ClassBody, MethodContent, NodeContent, SystemBody, Typed},
    geometry::snap_up,
};
use archibald_core::{EntityId, Passing};
use archibald_i18n::Lang;
use egui::emath::{Vec2, vec2};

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
    /// Noms des nœuds, dans la police des titres.
    Title,
    Mono,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Ink,
    Soft,
    /// Type défini dans le projet.
    Pencil,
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
    matches!(before, '/' | '_' | '-' | '.' | ':') && after.is_alphanumeric()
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
        Body::System(body) => layout_system(node, body, lang, m),
        Body::Class(body) => layout_class(node, body, lang, m),
    }
}

fn layout_system(
    node: &NodeContent,
    body: &SystemBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    let badge = if body.strict { BADGE + 8.0 } else { 0.0 };
    let name_width = m.width(&node.name, Face::Title, SYSTEM_NAME) + 2.0 * SYSTEM_PAD + badge + 2.0;
    let comfortable = if node.description.len() > 60 {
        240.0
    } else {
        SYSTEM_WIDTH.0
    };
    let width = snap_up(name_width.clamp(comfortable, SYSTEM_WIDTH.1));
    let inner = width - 2.0 * SYSTEM_PAD;
    let mut page = Page::new(SYSTEM_PAD, SYSTEM_TOP);

    let (name, cut) = wrap(&node.name, Face::Title, SYSTEM_NAME, inner - badge, 2, m);
    let line = SYSTEM_NAME_LINE;
    page.paragraph(name, cut, Face::Title, Tone::Ink, SYSTEM_NAME, line);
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
    if inside.is_empty() {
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
    const FOOT: f32 = 16.0;
    const ABOVE_RULE: f32 = 10.0;
    const BELOW_RULE: f32 = 8.0;
    let height = snap_up(page.y + ABOVE_RULE + BELOW_RULE + FOOT + SYSTEM_BOTTOM);
    page.y = height - SYSTEM_BOTTOM - FOOT;
    page.out.marks.push(Mark::Rule(page.y - BELOW_RULE));
    page.out.footer = page.y - BELOW_RULE;
    let (text, _) = elide(&inside.join("  ·  "), Face::Sans, 12.0, inner, m);
    page.text(text, Face::Sans, Tone::Soft, 12.0, FOOT);
    page.out.size = vec2(width, height);
    page.out
}

fn layout_class(
    node: &NodeContent,
    body: &ClassBody,
    lang: Lang,
    m: &mut dyn Measure,
) -> NodeLayout {
    const MONO: f32 = 12.0;
    let limit = CLASS_WIDTH.1 - 2.0 * CLASS_PAD;
    let mut attributes = Vec::new();
    for attribute in &body.attributes {
        let mut spans = Vec::new();
        typed_spans(attribute, lang, &mut spans);
        attributes.push(Row {
            spans,
            row: attribute.id,
            anchors: vec![attribute.id],
        });
    }
    let mut methods = Vec::new();
    for method in &body.methods {
        method_rows(method, lang, limit, MONO, m, &mut methods);
    }

    let mut widest = m.width(&node.name, Face::Title, CLASS_NAME);
    for row in attributes.iter().chain(&methods) {
        widest = widest.max(width_of(&row.spans, MONO, m));
    }
    // Deux unités de jeu : l'avance des caractères varie un peu selon la taille dessinée.
    let width = snap_up((widest + 2.0 * CLASS_PAD + 2.0).clamp(CLASS_WIDTH.0, CLASS_WIDTH.1));
    let inner = width - 2.0 * CLASS_PAD;
    let mut page = Page::new(CLASS_PAD, CLASS_TOP);

    let (name, cut) = elide(&node.name, Face::Title, CLASS_NAME, inner, m);
    page.out.elided |= cut;
    page.text(name, Face::Title, Tone::Ink, CLASS_NAME, 20.0);
    if !node.description.is_empty() {
        let (text, cut) = wrap(&node.description, Face::Sans, 12.0, inner, 2, m);
        page.paragraph(text, cut, Face::Sans, Tone::Soft, 12.0, 16.0);
    }
    page.y += 8.0;
    page.out.header = page.y;
    let sections = [
        (attributes, body.attributes_exhaustive),
        (methods, body.methods_exhaustive),
    ];
    for (i, (rows, closed)) in sections.into_iter().enumerate() {
        if i > 0 {
            page.out.marks.push(Mark::Rule(page.y));
        }
        page.y += 6.0;
        let empty = rows.is_empty();
        for row in rows {
            let (spans, cut) = elide_spans(row.spans, MONO, inner, m);
            page.out.elided |= cut;
            let top = page.y;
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
    let height = snap_up(page.y);
    // Le dernier filet suit l'arrondi de la hauteur, pour rester à égale distance du bord.
    if body.methods_exhaustive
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
    let tone = if typed.in_project {
        Tone::Pencil
    } else {
        Tone::Soft
    };
    out.push(Span::new(&typed.ty, Face::Mono, tone));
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
        });
        return;
    }
    let mut row = |spans, anchors| {
        out.push(Row {
            spans,
            row: method.id,
            anchors,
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
            body: Body::System(body),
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
        };
        layout_node(&node, Lang::Fr, &mut Fixed)
    }

    fn typed(id: EntityId, name: &str, ty: &str) -> Typed {
        Typed {
            id,
            name: name.into(),
            ty: ty.into(),
            in_project: false,
            passing: Passing::Unspecified,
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
}
