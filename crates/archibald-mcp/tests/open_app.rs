//! Le serveur ouvre l'application sur le projet. L'application est jouée par ce programme même,
//! copié à côté du serveur sous le nom `archibald` : d'où un `main` écrit ici, et non par le banc
//! d'essai de Rust, qui prendrait le projet pour un filtre de tests.

use archibald_core::Project;
use archibald_store::{Location, OpenProjects, Store};
use serde_json::{Value, json};
use std::{
    env::consts::EXE_SUFFIX,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const PATIENCE: Duration = Duration::from_secs(30);

fn main() {
    let program = std::env::current_exe().unwrap();
    if program.file_stem().unwrap() == "archibald" {
        return play_the_application();
    }
    the_user_sees_the_work_of_the_ai();
    a_missing_application_does_not_stop_the_ai();
    println!("open_app: ok");
}

/// Marque le projet comme ouvert, dit comment elle a été lancée, et attend le fichier `fermer`.
fn play_the_application() {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let project = PathBuf::from(&arguments[0]);
    let folder = project.parent().unwrap().to_owned();
    let marks = OpenProjects::of_this_user().unwrap();
    let mark = marks.mark_open(&Location::Sqlite(project)).unwrap();
    let launch = json!({
        "arguments": arguments,
        "folder": std::env::current_dir().unwrap(),
    });
    fs::write(folder.join("lancement.json"), launch.to_string()).unwrap();
    let start = Instant::now();
    while !folder.join("fermer").exists() && start.elapsed() < 2 * PATIENCE {
        thread::sleep(Duration::from_millis(20));
    }
    drop(mark);
    fs::write(folder.join("fermée"), "").unwrap();
}

/// Un client écrit à la main : il voit la fin des flux du serveur, ce que cachent les autres.
struct Client {
    server: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    calls: u64,
}

impl Client {
    fn connect(server: &Path, project: &Path, private: &Path) -> Self {
        let mut command = Command::new(server);
        // Les marques des projets ouverts restent dans le dossier de l'essai.
        for variable in ["TMP", "TEMP", "HOME", "XDG_CACHE_HOME"] {
            command.env(variable, private);
        }
        let mut server = command
            .arg(project)
            .current_dir(project.parent().unwrap())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = server.stdin.take().unwrap();
        let output = BufReader::new(server.stdout.take().unwrap());
        let mut client = Self {
            server,
            input,
            output,
            calls: 0,
        };
        let hello = client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "essai", "version": "1"}}),
        );
        let instructions = hello["instructions"].as_str().unwrap();
        assert!(instructions.contains("open_app"), "{instructions}");
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        client
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
        self.input.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = self.calls;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert_ne!(self.output.read_line(&mut line).unwrap(), 0, "server gone");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == id {
                return answer["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.request("tools/call", json!({"name": tool, "arguments": arguments}))
    }

    /// Ferme l'entrée du serveur, puis attend sa fin et celle de sa sortie, comme le font les
    /// clients MCP.
    fn disconnect(self) {
        let Self {
            mut server,
            input,
            mut output,
            ..
        } = self;
        drop(input);
        let (done, ended) = mpsc::channel();
        thread::spawn(move || {
            let mut rest = String::new();
            output.read_to_string(&mut rest).unwrap();
            done.send(()).unwrap();
        });
        let ended = ended.recv_timeout(Duration::from_secs(10));
        assert!(ended.is_ok(), "the application keeps the server's output");
        assert!(server.wait().unwrap().success());
    }
}

/// Un projet au nom difficile, et le serveur dans un dossier d'installation à part.
fn desk(with_application: bool) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let install = dir.path().join("Programmes à moi");
    let projects = dir.path().join("Mes projets");
    fs::create_dir(&install).unwrap();
    fs::create_dir(&projects).unwrap();
    fs::create_dir(dir.path().join("privé")).unwrap();
    let server = install.join(format!("archibald-mcp{EXE_SUFFIX}"));
    fs::copy(env!("CARGO_BIN_EXE_archibald-mcp"), &server).unwrap();
    if with_application {
        let application = install.join(format!("archibald{EXE_SUFFIX}"));
        fs::copy(std::env::current_exe().unwrap(), application).unwrap();
    }
    let project = projects.join("L'été & co 1.archibald");
    Store::create(&Location::Sqlite(project.clone()), &Project::new("Été")).unwrap();
    (dir, server, project)
}

fn reminds(answer: &Value) -> bool {
    assert_ne!(answer["isError"], true, "{answer:#}");
    let news = answer["structuredContent"]["news"].to_string();
    news.contains("open_app")
}

fn begin(client: &mut Client, title: &str) -> Value {
    client.call("begin_transaction", json!({"title": title}))
}

#[track_caller]
fn wait_for(file: &Path) {
    let start = Instant::now();
    while !file.exists() {
        assert!(start.elapsed() < PATIENCE, "{} never came", file.display());
        thread::sleep(Duration::from_millis(20));
    }
}

fn the_user_sees_the_work_of_the_ai() {
    let (dir, server, project) = desk(true);
    let folder = project.parent().unwrap();
    let mut client = Client::connect(&server, &project, &dir.path().join("privé"));
    assert!(reminds(&begin(&mut client, "Personne ne regarde")));

    let opened = client.call("open_app", json!({}));
    assert_eq!(opened["structuredContent"]["app"], "opened", "{opened:#}");
    wait_for(&folder.join("lancement.json"));
    let launch = fs::read_to_string(folder.join("lancement.json")).unwrap();
    let launch: Value = serde_json::from_str(&launch).unwrap();
    // Un seul argument, espaces, accents et apostrophe compris.
    assert_eq!(launch["arguments"], json!([project]));
    // Sous Windows, une fenêtre partie du dossier du projet empêcherait de le supprimer.
    assert_ne!(launch["folder"], json!(folder));

    assert!(!reminds(&begin(&mut client, "L'utilisateur regarde")));
    let again = client.call("open_app", json!({}));
    assert_eq!(again["structuredContent"]["app"], "already_open");

    client.disconnect();
    // La fenêtre survit à l'IA.
    assert!(!folder.join("fermée").exists());
    fs::write(folder.join("fermer"), "").unwrap();
    wait_for(&folder.join("fermée"));
    remove(dir);
}

fn a_missing_application_does_not_stop_the_ai() {
    let (dir, server, project) = desk(false);
    let mut client = Client::connect(&server, &project, &dir.path().join("privé"));
    let failed = client.call("open_app", json!({}));
    assert_eq!(failed["isError"], true);
    let why = failed["content"][0]["text"].as_str().unwrap();
    assert!(why.contains("Go on with your work"), "{why}");
    // Inutile d'insister : l'IA sait qu'elle ne peut pas.
    assert!(!reminds(&begin(&mut client, "Sans application")));
    client.disconnect();
    remove(dir);
}

/// Windows garde un instant le fichier d'un programme qui vient de finir.
fn remove(dir: tempfile::TempDir) {
    let path = dir.keep();
    for _ in 0..200 {
        if fs::remove_dir_all(&path).is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(25));
    }
    panic!("{} is still in use", path.display());
}
