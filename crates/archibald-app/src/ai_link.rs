//! De quoi connecter une IA au projet ouvert, par le serveur `archibald-mcp`. L'application ne
//! touche à aucune configuration : elle prépare ce qu'il faut copier.

use archibald_store::{Location, PostgresConfig};
use serde_json::json;
use std::path::{Path, PathBuf};

/// Variable où `archibald-mcp` lit le mot de passe d'une base distante.
pub const PASSWORD_VARIABLE: &str = "ARCHIBALD_PGPASSWORD";

/// Le serveur est livré à côté de l'application. Démarrée par le lanceur, on confie plutôt à l'IA
/// celui du lanceur : il choisit pour chaque projet la version qui sait l'ouvrir, et reste valable
/// quand cette version-ci est retirée.
pub fn server_path() -> Option<PathBuf> {
    let name = format!("archibald-mcp{}", std::env::consts::EXE_SUFFIX);
    if let Some(dir) = crate::versions::launcher_dir() {
        return Some(dir.join(name));
    }
    Some(std::env::current_exe().ok()?.with_file_name(name))
}

/// Ce que l'IA peut faire du projet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    /// Travaille dans sa transaction ; l'utilisateur l'applique.
    Propose,
    /// Peut aussi appliquer sa transaction.
    Apply,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiLink {
    server: String,
    args: Vec<String>,
}

impl AiLink {
    pub fn new(server: &Path, location: &Location, access: Access) -> Self {
        let project = match location {
            // Le serveur est lancé depuis un autre dossier : le chemin doit être complet.
            Location::Sqlite(path) => std::path::absolute(path)
                .unwrap_or_else(|_| path.clone())
                .display()
                .to_string(),
            Location::Postgres(config) => url_without_password(config),
        };
        let mut args = vec![project];
        args.extend(match access {
            Access::ReadOnly => Some("--read-only".to_owned()),
            Access::Propose => None,
            Access::Apply => Some("--allow-apply".to_owned()),
        });
        Self {
            server: server.display().to_string(),
            args,
        }
    }

    /// Commande à coller dans un terminal pour Claude Code. `None` si un chemin contient de quoi
    /// tromper ce terminal : le nom d'un projet reçu d'ailleurs ne doit rien pouvoir exécuter.
    pub fn claude_code_command(&self) -> Option<String> {
        let words = || std::iter::once(&self.server).chain(&self.args);
        if words().any(|word| word.chars().any(is_unsafe_in_terminal)) {
            return None;
        }
        let quoted: Vec<_> = words().map(|w| quote_for_terminal(w)).collect();
        // Cité aussi : PowerShell garderait pour lui un `--` nu.
        Some(format!(
            "claude mcp add archibald '--' {}",
            quoted.join(" ")
        ))
    }

    /// Configuration à coller dans Claude Desktop.
    pub fn claude_desktop_json(&self) -> String {
        let config = json!({
            "mcpServers": { "archibald": { "command": self.server, "args": self.args } }
        });
        format!("{config:#}")
    }
}

/// Caractères refusés même entre apostrophes. `claude` peut être un script que PowerShell confie à
/// `cmd`, où `%` et `&` gardent leur sens ; et la commande peut être collée dans un autre terminal
/// que celui annoncé.
fn is_unsafe_in_terminal(c: char) -> bool {
    let anywhere = c.is_control() || "$`%\"“”„‟".contains(c);
    anywhere || cfg!(windows) && "&^|<>".contains(c)
}

/// Entre apostrophes, rien n'est interprété. PowerShell accepte aussi les apostrophes
/// typographiques comme délimiteurs : toutes se doublent.
fn quote_for_terminal(word: &str) -> String {
    let mut out = String::from("'");
    for c in word.chars() {
        match c {
            '\'' if !cfg!(windows) => out.push_str(r"'\'"),
            '\'' | '‘' | '’' | '‚' | '‛' if cfg!(windows) => out.push(c),
            _ => {}
        }
        out.push(c);
    }
    out.push('\'');
    out
}

fn url_without_password(config: &PostgresConfig) -> String {
    let host = if config.host.contains(':') {
        format!("[{}]", config.host)
    } else {
        percent_encode(&config.host)
    };
    format!(
        "postgres://{}@{host}:{}/{}?sslmode={}",
        percent_encode(&config.user),
        config.port,
        percent_encode(&config.database),
        if config.tls { "require" } else { "disable" },
    )
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote() -> PostgresConfig {
        PostgresConfig {
            host: "db.exemple.fr".into(),
            port: 5433,
            database: "ma boutique".into(),
            user: "alice@équipe".into(),
            password: "p@ss/mot".into(),
            tls: true,
        }
    }

    #[test]
    fn the_remote_url_reads_back_without_the_password() {
        let link = AiLink::new(
            Path::new("srv"),
            &Location::Postgres(remote()),
            Access::ReadOnly,
        );
        let expected = PostgresConfig {
            password: String::new(),
            ..remote()
        };
        assert!(PostgresConfig::from_url(&link.args[0]).unwrap() == expected);
        let shown = link.claude_desktop_json();
        assert!(!shown.contains("ss/mot") && !shown.contains("ss%2Fmot"));
        assert!(shown.contains("--read-only"));
        assert_eq!(link.claude_code_command(), None, "the URL contains %");
    }

    #[test]
    fn applying_is_an_explicit_option() {
        let project = Location::Sqlite("p.archibald".into());
        let command = |access| {
            let link = AiLink::new(Path::new("srv"), &project, access);
            link.claude_code_command().unwrap()
        };
        assert!(command(Access::Apply).ends_with(" '--allow-apply'"));
        assert!(!command(Access::Propose).contains("--allow-apply"));
        assert!(!command(Access::ReadOnly).contains("--allow-apply"));
    }

    fn named(name: &str) -> AiLink {
        let project = Location::Sqlite(name.into());
        AiLink::new(Path::new("srv"), &project, Access::Propose)
    }

    #[test]
    fn a_name_that_could_run_code_gives_no_command_but_a_safe_configuration() {
        for name in [
            "a$(calc).archibald",
            "a`calc`.archibald",
            "a%PATH%.archibald",
            "a\".archibald",
            "a” ; calc ; “.archibald",
            "a„.archibald",
            "a\ncalc.archibald",
            "a\u{1b}[2J.archibald",
        ] {
            let link = named(name);
            assert_eq!(link.claude_code_command(), None, "{name:?}");
            let json: serde_json::Value =
                serde_json::from_str(&link.claude_desktop_json()).unwrap();
            let project = json["mcpServers"]["archibald"]["args"][0].as_str().unwrap();
            assert!(project.ends_with(name), "{name:?}");
        }
        #[cfg(windows)]
        assert_eq!(named("R&calc.archibald").claude_code_command(), None);
    }

    /// Lue par un vrai PowerShell : chaque mot arrive tel quel, rien n'est exécuté.
    #[cfg(windows)]
    #[test]
    fn powershell_reads_the_command_back_word_for_word() {
        let name = "l'été ‘a’ ‚b‛ ; (calc) @{x} #c.archibald";
        let link = named(name);
        let command = link.claude_code_command().unwrap();
        let script = format!(
            "[Console]::OutputEncoding=[Text.Encoding]::UTF8; \
             function claude {{ $args | ForEach-Object {{ \"<$_>\" }} }}; {command}"
        );
        // Avec une marque d'ordre : sans elle, PowerShell 5.1 lit les accents de travers.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("essai.ps1");
        std::fs::write(&file, format!("\u{feff}{script}")).unwrap();
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&file)
            .output()
            .unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        let words: Vec<_> = output.lines().collect();
        let project = format!("<{}>", link.args[0]);
        assert_eq!(
            words,
            ["<mcp>", "<add>", "<archibald>", "<-->", "<srv>", &project]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_are_quoted_and_escaped() {
        let server = Path::new(r"C:\Program Files\ArchiBald\archibald-mcp.exe");
        let project = Location::Sqlite(r"D:\projets\boutique.archibald".into());
        let link = AiLink::new(server, &project, Access::Propose);
        assert_eq!(
            link.claude_code_command().unwrap(),
            concat!(
                r"claude mcp add archibald '--' 'C:\Program Files\ArchiBald\archibald-mcp.exe'",
                r" 'D:\projets\boutique.archibald'"
            )
        );
        let json: serde_json::Value = serde_json::from_str(&link.claude_desktop_json()).unwrap();
        let entry = &json["mcpServers"]["archibald"];
        assert_eq!(entry["command"], server.to_str().unwrap());
        assert_eq!(entry["args"][0], r"D:\projets\boutique.archibald");
    }

    #[cfg(not(windows))]
    #[test]
    fn unix_paths_are_quoted() {
        let project = Location::Sqlite("/home/léa/l'été 1.archibald".into());
        let link = AiLink::new(Path::new("/opt/archibald-mcp"), &project, Access::Propose);
        assert_eq!(
            link.claude_code_command().unwrap(),
            r"claude mcp add archibald '--' '/opt/archibald-mcp' '/home/léa/l'\''été 1.archibald'"
        );
    }
}
