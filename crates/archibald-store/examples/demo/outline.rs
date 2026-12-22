//! Lit la description textuelle d'une architecture (`architecture.txt`, qui explique son format en
//! tête) et la crée avec un [`Builder`]. Un texte plutôt que du code : le projet de démonstration
//! se relit et se corrige comme un plan.

use crate::builder::{Builder, DemoResult, split_description};

/// Les commits que décrit `text` : leur message et leurs lignes, sans vides ni commentaires.
pub fn commits(text: &str) -> Vec<(&str, Vec<&str>)> {
    let mut commits: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        if let Some(message) = line.strip_prefix("# ") {
            commits.push((message, Vec::new()));
        } else if !line.is_empty()
            && !line.starts_with("//")
            && let Some((_, lines)) = commits.last_mut()
        {
            lines.push(line);
        }
    }
    commits
}

/// Le chemin de `name` dans `graph` (vide : la racine).
pub fn path_in(graph: &str, name: &str) -> String {
    match graph {
        "" => name.to_owned(),
        _ => format!("{graph}/{name}"),
    }
}

/// Retire `word` de la fin de `text`, et dit s'il y était.
fn take_flag(text: &mut &str, word: &str) -> bool {
    match text.strip_suffix(word).and_then(|t| t.strip_suffix(' ')) {
        Some(rest) => {
            *text = rest;
            true
        }
        None => false,
    }
}

/// Crée ce que décrivent les lignes d'un commit. Les membres viennent en dernier : leur type peut
/// viser une classe déclarée plus bas.
pub fn build(builder: &mut Builder, lines: &[&str]) -> DemoResult<()> {
    let mut graph = "";
    let mut class = "";
    let mut members = Vec::new();
    for line in lines {
        if let Some(member) = line.strip_prefix("    ") {
            members.push((class, member));
        } else if let Some(path) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            graph = path;
        } else if let (body, description) = split_description(line)
            && let Some((from, to)) = body.split_once(" -> ")
        {
            // Avant les mots-clés : un système peut s'appeler « project » ou « layout ».
            let (from, to) = (path_in(graph, from), path_in(graph, to));
            builder.create_dependency(&from, &to, description)?;
        } else if let Some(columns) = line.strip_prefix("layout ") {
            let columns: Vec<Vec<&str>> = columns
                .split(" | ")
                .map(|column| column.split(' ').collect())
                .collect();
            builder.arrange_in_columns(graph, &columns)?;
        } else if let Some(name) =
            build_line(builder, graph, line).map_err(|error| format!("{error}\nligne : {line}"))?
        {
            class = name;
        }
    }
    for (class, member) in members {
        builder.create_member(class, member)?;
    }
    Ok(())
}

/// Crée ce que décrit une ligne de `graph` ; rend le nom de la classe si c'en est une.
fn build_line<'a>(
    builder: &mut Builder,
    graph: &str,
    line: &'a str,
) -> DemoResult<Option<&'a str>> {
    let (body, description) = split_description(line);
    let (declaration, value) = body.split_once(" = ").unwrap_or((body, ""));
    let (keyword, mut name) = declaration.split_once(' ').unwrap_or((declaration, ""));
    match keyword {
        "project" => builder.update_system("", |root| root.description = description.into())?,
        "field" => {
            let required = take_flag(&mut name, "required");
            let options: Vec<&str> = value.split(", ").filter(|o| !o.is_empty()).collect();
            builder.create_field(graph, name, description, &options, required)?;
        }
        "crate" => {
            let strict = take_flag(&mut name, "strict");
            let (layer, owner) = value.split_once(", ").ok_or("responsable absent")?;
            builder.create_crate(name, description, strict, layer, owner)?;
        }
        "system" => {
            let strict = take_flag(&mut name, "strict");
            builder.create_system(&path_in(graph, name), description, strict)?;
        }
        "class" => {
            let methods_exhaustive = take_flag(&mut name, "methods");
            let attributes_exhaustive = take_flag(&mut name, "attributes");
            builder.create_class(
                graph,
                name,
                description,
                attributes_exhaustive,
                methods_exhaustive,
            )?;
            return Ok(Some(name));
        }
        _ => {
            let (system, field) = declaration.split_once('.').ok_or("ligne inconnue")?;
            builder.set_metadata(&path_in(graph, system), field, value)?;
        }
    }
    Ok(None)
}
