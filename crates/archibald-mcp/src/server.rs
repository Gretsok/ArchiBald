//! Interface MCP : outils, ressources et consignes. Les textes sont en anglais, car ils
//! s'adressent à l'IA.

use crate::{
    ResultForAi, guidance,
    ops::{CommitArgs, explicit_null, text_or_null},
    refs::{Aliases, Kind, path_of, resolve_reference, system_of},
    schema::lightened,
    session::{Reply, Session, ToolOutput},
    text::quoted,
    view,
};
use archibald_core::{EntityId, Project, Resolution, SystemId};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::common::schema_for_input,
    model::*,
    schemars::{self, JsonSchema},
    service::RequestContext,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, PoisonError};

const OVERVIEW: &str = "\
Tree of the nodes (with their kind), metadata fields and classes of the project with their ids, \
short descriptions and dependencies, and the current revision. Cheap: call it first. Members of \
classes are only counted; use get_specs to read them.";

const SPECS: &str = "\
Complete specs of a system and everything it contains, with their context: responsibilities, \
comments, links, metadata, dependencies, inputs and outputs, classes, members and types, and what \
is imposed or left open (strict dependencies, exhaustive lists). Markdown is made to be read \
before implementing; json has the same information with all ids, useful before modifying.";

const SEARCH: &str = "\
Find elements of any kind whose name, description, comment, route or destination contains all the \
given words (case-insensitive). Returns kind, id, path and description, best matches first.";

const ENTRY_POINTS: &str = "\
All the entry points (tasks and HTTP endpoints) of the project or of one system, shown under the \
systems that contain them, with their schedule or their method and route.";

const EXIT_POINTS: &str = "\
All the exit points (HTTP calls, files, messages and notifications) of the project or of one \
system, shown under the systems that contain them, with their method and address or their \
destination.";

const REFERENCES: &str = "\
Where a system is referenced from other graphs: each reference with its id and the system whose \
graph shows it. Given a reference, answers for its target.";

const DIAGNOSTICS: &str = "\
Inconsistencies in the specs, most severe first: missing or duplicate names, missing descriptions \
or required metadata, undeclared or undescribed dependencies, dependency cycles, entry points \
without schedule, route or input and output, exit points without address, destination or content, \
empty enumerations. They are advice and never block a change.";

const GUIDE: &str = "\
How to write good specs: what each kind of node means and when to use it, actions, inputs and \
outputs, data structures, and a complete example to imitate. Read it once, before your first \
commit_changes.";

const HISTORY: &str = "\
Commits with author, message and changed elements: those of the main version, most recent first, \
or those of one transaction, oldest first.";

const OPEN_APP: &str = "\
Open the project in the ArchiBald application on the user's computer, so that they see what \
you talk about and follow your work as it happens. Call it first, as soon as you use ArchiBald, \
even only to read; it does nothing if the project is already open there. Do not call it if the user \
closed the window or asked you not to open it.";

const BEGIN: &str = "\
Open a transaction from the current main version and make it current: reads show it and \
commit_changes writes in it. A previous current transaction stays open.";

const LIST: &str = "Open and submitted transactions, most recently modified first.";

const SWITCH: &str = "\
Resume an open transaction, or go back to reading the main version. Nothing is lost: the \
transaction you leave stays open. Only write in a transaction opened by the user if they ask.";

const DIFF: &str = "\
What applying a transaction would change in the current main version, field by field, and the \
conflicts: elements that the main version and the transaction changed in incompatible ways since \
it was opened. \"base\" is the original value, \"main\" and \"transaction\" the two current ones.";

const SUBMIT: &str = "\
First make sure with get_entry_points and get_exit_points that every entry and exit point the work \
needs is there. Then mark a transaction as complete so that the user reviews and applies it in ArchiBald; then tell \
them. A later commit reopens it: submit again.";

const DISCARD: &str = "\
Abandon a transaction opened by an AI: its commits will never reach the main version. Only do it \
when the user asks or when you opened it by mistake.";

const APPLY: &str = "\
Merge a transaction opened by an AI into the current main version, as one commit the user can \
revert from the history. Changes to different fields combine; if the same fields were changed on \
both sides, nothing is applied and the conflicts are returned, to be resolved one by one with \
\"resolutions\".";

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OverviewArgs {
    /// Id or path of the system to show. Default: the whole project.
    scope: Option<String>,
    /// How many levels of systems to open. Default: all. 0 shows the scope alone.
    depth: Option<usize>,
}

#[derive(Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Format {
    #[default]
    Markdown,
    Json,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SpecsArgs {
    /// Id or path of a system, e.g. "Billing" or "Billing/Invoicing". Default: the whole project.
    scope: Option<String>,
    /// Default: markdown.
    format: Option<Format>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SearchArgs {
    /// Words to find, all of them.
    query: String,
    /// Maximum number of results. Default: 30.
    limit: Option<usize>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct PointsArgs {
    /// Id or path of a system, to only list what it contains. Default: the whole project.
    scope: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReferencesArgs {
    /// Id or path of the system.
    system: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DiagnosticsArgs {
    /// Id or path of a system, to only check it and its content. Default: the whole project.
    scope: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct HistoryArgs {
    /// Id of a transaction, or title of an open one. Default: the main version.
    transaction: Option<String>,
    /// Main version only: show the commits before this revision.
    before: Option<i64>,
    /// Main version only: maximum number of commits. Default: 20.
    limit: Option<usize>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BeginArgs {
    /// What the transaction is for, in a few words. The user reads it.
    title: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ListArgs {
    /// Also list the applied and discarded transactions.
    #[serde(default)]
    include_closed: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SwitchArgs {
    /// Id or title of an open transaction; null for the main version.
    #[serde(deserialize_with = "explicit_null")]
    #[schemars(required, schema_with = "text_or_null")]
    transaction: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct TransactionArgs {
    /// Id or title of an open transaction. Default: the current one.
    transaction: Option<String>,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ApplyArgs {
    /// Id or title of an open transaction. Default: the current one.
    transaction: Option<String>,
    /// One choice per conflict, after get_diff or a refused call showed them.
    #[serde(default)]
    resolutions: Vec<Choice>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Choice {
    /// The "conflict" value of the conflict, copied as is.
    conflict: String,
    /// Which side wins for the disputed fields of this element.
    keep: Side,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
enum Side {
    Main,
    Transaction,
}

const SPECS_URI: &str = "archibald://specs";

/// Ce que l'utilisateur permet à l'IA, au lancement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    /// Écrire dans des transactions, que l'utilisateur applique.
    Propose,
    /// Les appliquer aussi.
    Apply,
}

/// La session est synchrone : elle ne sert que dans les fils bloquants, un appel à la fois.
#[derive(Clone)]
pub struct Server {
    session: Arc<Mutex<Session>>,
    access: Access,
    tools: Arc<Vec<Tool>>,
}

impl Server {
    pub fn new(session: Arc<Mutex<Session>>, access: Access) -> Result<Self, String> {
        Ok(Self {
            session,
            access,
            tools: Arc::new(declare_tools(access)?),
        })
    }

    /// Donne la session à `work`, au nom du client qui demande.
    async fn with_session<T: Send + 'static>(
        &self,
        context: &RequestContext<RoleServer>,
        work: impl FnOnce(&mut Session) -> T + Send + 'static,
    ) -> Result<T, ErrorData> {
        let client = context.client_info();
        let author = client.map_or_else(String::new, |c| c.title.unwrap_or(c.name));
        let session = Arc::clone(&self.session);
        let locked = move || {
            // Une panique n'a pas pu abîmer la session : elle se recale sur la base à chaque
            // appel.
            let mut session = session.lock().unwrap_or_else(PoisonError::into_inner);
            session.set_author(&author);
            work(&mut session)
        };
        tokio::task::spawn_blocking(locked)
            .await
            .map_err(|e| ErrorData::internal_error(format!("internal failure: {e}"), None))
    }
}

fn declare_tools(access: Access) -> Result<Vec<Tool>, String> {
    fn tool<T: JsonSchema + 'static>(
        name: &'static str,
        title: &str,
        description: &'static str,
        hints: ToolAnnotations,
    ) -> Result<Tool, String> {
        let hints = hints.open_world(false);
        Ok(
            Tool::new(name, description, lightened(schema_for_input::<T>()?))
                .with_title(title)
                .with_annotations(hints),
        )
    }
    let read = || ToolAnnotations::new().read_only(true).idempotent(true);
    // Écrire dans une transaction n'abîme rien : la version principale et l'historique restent.
    let add = || ToolAnnotations::new().read_only(false).destructive(false);
    let end = || ToolAnnotations::new().read_only(false).destructive(true);
    let mut tools = vec![
        tool::<NoArgs>(
            "open_app",
            "Open ArchiBald",
            OPEN_APP,
            add().idempotent(true),
        )?,
        tool::<OverviewArgs>("get_overview", "Project overview", OVERVIEW, read())?,
        tool::<SpecsArgs>("get_specs", "Read specs", SPECS, read())?,
        tool::<SearchArgs>("search", "Search the project", SEARCH, read())?,
        tool::<PointsArgs>("get_entry_points", "Entry points", ENTRY_POINTS, read())?,
        tool::<PointsArgs>("get_exit_points", "Exit points", EXIT_POINTS, read())?,
        tool::<ReferencesArgs>("get_references", "References", REFERENCES, read())?,
        tool::<DiagnosticsArgs>("get_diagnostics", "Check the specs", DIAGNOSTICS, read())?,
        tool::<HistoryArgs>("get_history", "History", HISTORY, read())?,
    ];
    if access == Access::ReadOnly {
        return Ok(tools);
    }
    tools.extend([
        tool::<NoArgs>("get_guide", "How to write specs", GUIDE, read())?,
        tool::<BeginArgs>("begin_transaction", "Open a transaction", BEGIN, add())?,
        tool::<CommitArgs>("commit_changes", "Commit changes", guidance::COMMIT, add())?,
        tool::<TransactionArgs>("get_diff", "Review a transaction", DIFF, read())?,
        tool::<TransactionArgs>(
            "submit_transaction",
            "Submit for review",
            SUBMIT,
            add().idempotent(true),
        )?,
        tool::<ListArgs>("list_transactions", "List transactions", LIST, read())?,
        tool::<SwitchArgs>("switch_transaction", "Switch transaction", SWITCH, read())?,
        tool::<TransactionArgs>("discard_transaction", "Discard", DISCARD, end())?,
    ]);
    if access == Access::Apply {
        tools.push(tool::<ApplyArgs>(
            "apply_transaction",
            "Apply to the main version",
            APPLY,
            end(),
        )?);
    }
    Ok(tools)
}

fn find_system(project: &Project, scope: Option<&str>) -> Result<SystemId, String> {
    let Some(text) = scope else {
        return Ok(project.root());
    };
    let none = Aliases::new();
    match resolve_reference(project, &none, text, &[Kind::System]) {
        Ok(EntityId::System(id)) => Ok(id),
        Ok(_) => Err(format!("\"{text}\" is not a system.")),
        Err(e) => {
            // Viser une classe est naturel : dire aussitôt quel système la contient.
            let inner = resolve_reference(project, &none, text, &[Kind::Class]);
            let system = inner.ok().and_then(|id| system_of(project, id));
            Err(match system {
                Some(s) => {
                    let path = path_of(project, EntityId::System(s));
                    format!("{e} Ask for the system that contains it: \"{path}\".")
                }
                None => e,
            })
        }
    }
}

fn parse_arguments<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    serde_json::from_value(arguments).map_err(|e| format!("Invalid arguments: {e}."))
}

fn transaction_argument(arguments: Value) -> ResultForAi<Option<String>> {
    Ok(parse_arguments::<TransactionArgs>(arguments)?.transaction)
}

/// Lit les arguments puis répond ; une erreur de forme n'atteint pas la session.
fn answer_tool_call(
    session: &mut Session,
    tool: &str,
    arguments: Value,
) -> ResultForAi<ToolOutput> {
    let lang = session.lang();
    match tool {
        "get_overview" => {
            let args: OverviewArgs = parse_arguments(arguments)?;
            let project = session.project();
            let scope = find_system(project, args.scope.as_deref())?;
            Ok(ToolOutput::Text(view::overview(project, scope, args.depth)))
        }
        "get_specs" => {
            let args: SpecsArgs = parse_arguments(arguments)?;
            let project = session.project();
            let scope = find_system(project, args.scope.as_deref())?;
            let specs = match args.format.unwrap_or_default() {
                Format::Markdown => archibald_export::to_markdown(project, scope, lang),
                Format::Json => archibald_export::to_json(project, scope),
            };
            if specs.len() > view::READABLE_SPECS {
                return Err(format!(
                    "These specs are too large to read at once ({} KB, the limit is {}). Find a \
                     smaller system with get_overview or search, and give it as \"scope\"; \
                     markdown is shorter than json.",
                    specs.len() / 1000,
                    view::READABLE_SPECS / 1000
                ));
            }
            Ok(ToolOutput::Text(specs))
        }
        "search" => {
            let args: SearchArgs = parse_arguments(arguments)?;
            if args.query.trim().is_empty() {
                return Err("\"query\" must contain at least one word.".into());
            }
            let limit = args.limit.unwrap_or(30);
            let found = view::search(session.project(), &args.query, limit);
            Ok(ToolOutput::Json(found))
        }
        "get_entry_points" | "get_exit_points" => {
            let args: PointsArgs = parse_arguments(arguments)?;
            let project = session.project();
            let scope = find_system(project, args.scope.as_deref())?;
            Ok(ToolOutput::Text(match tool {
                "get_entry_points" => view::entry_points(project, scope),
                _ => view::exit_points(project, scope),
            }))
        }
        "get_references" => {
            let args: ReferencesArgs = parse_arguments(arguments)?;
            let project = session.project();
            let system = find_system(project, Some(&args.system))?;
            Ok(ToolOutput::Json(view::references_json(project, system)))
        }
        "get_diagnostics" => {
            let args: DiagnosticsArgs = parse_arguments(arguments)?;
            let project = session.project();
            let scope = find_system(project, args.scope.as_deref())?;
            Ok(ToolOutput::Json(view::diagnostics_json(
                project, scope, lang,
            )))
        }
        "get_history" => {
            let args: HistoryArgs = parse_arguments(arguments)?;
            let limit = args.limit.unwrap_or(20);
            session.describe_history(args.transaction.as_deref(), args.before, limit)
        }
        "get_guide" => {
            parse_arguments::<NoArgs>(arguments)?;
            let text = format!("{}```json\n{}\n```", guidance::GUIDE, guidance::EXAMPLE);
            Ok(ToolOutput::Text(text))
        }
        "open_app" => {
            parse_arguments::<NoArgs>(arguments)?;
            session.open_app()
        }
        "begin_transaction" => {
            session.begin_transaction(&parse_arguments::<BeginArgs>(arguments)?.title)
        }
        "commit_changes" => session.commit_operations(&parse_arguments(arguments)?),
        "list_transactions" => {
            session.list_transactions(parse_arguments::<ListArgs>(arguments)?.include_closed)
        }
        "switch_transaction" => session.switch_transaction(
            parse_arguments::<SwitchArgs>(arguments)?
                .transaction
                .as_deref(),
        ),
        "get_diff" => session.diff_transaction(transaction_argument(arguments)?.as_deref()),
        "submit_transaction" => {
            session.submit_transaction(transaction_argument(arguments)?.as_deref())
        }
        "discard_transaction" => {
            session.discard_transaction(transaction_argument(arguments)?.as_deref())
        }
        "apply_transaction" => {
            let args: ApplyArgs = parse_arguments(arguments)?;
            let choices = args.resolutions.into_iter().map(|c| {
                let resolution = match c.keep {
                    Side::Main => Resolution::KeepTarget,
                    Side::Transaction => Resolution::TakeIncoming,
                };
                (c.conflict, resolution)
            });
            let choices: Vec<_> = choices.collect();
            session.apply_transaction(args.transaction.as_deref(), &choices)
        }
        other => Err(format!("Unknown tool \"{other}\".")),
    }
}

/// Le contenu d'abord, seul dans son bloc : un JSON doit rester lisible par un programme.
fn to_tool_result(reply: Reply<ToolOutput>) -> CallToolResult {
    let mut result = match reply.result {
        Ok(ToolOutput::Text(text)) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Ok(ToolOutput::Json(mut value)) => {
            // Certains clients ne montrent que le contenu structuré.
            value["viewing"] = reply.viewed_version.as_str().into();
            if !reply.news.is_empty() {
                value["news"] = json!(reply.news);
            }
            return CallToolResult::structured(value);
        }
        Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
    };
    if !reply.viewed_version.is_empty() {
        let viewing = format!("Viewing {}.", reply.viewed_version);
        result.content.push(ContentBlock::text(viewing));
    }
    result
        .content
        .extend(reply.news.into_iter().map(ContentBlock::text));
    result
}

/// `archibald://specs` ou `archibald://specs/<id>`.
fn read_specs_resource(session: &Session, uri: &str) -> ResultForAi<String> {
    let scope = match uri.strip_prefix(SPECS_URI) {
        Some("") => None,
        Some(rest) if rest.starts_with('/') => Some(&rest[1..]),
        _ => return Err(format!("unknown resource \"{uri}\"")),
    };
    let project = session.project();
    let scope = find_system(project, scope)?;
    Ok(archibald_export::to_markdown(
        project,
        scope,
        session.lang(),
    ))
}

fn list_specs_resources(project: &Project) -> Vec<Resource> {
    let resource = |uri: String, name: &str, description: String| {
        Resource::new(uri, name)
            .with_description(description)
            .with_mime_type("text/markdown")
    };
    let whole = resource(
        SPECS_URI.into(),
        &view::display_name(project.name()),
        "Complete specs of the project.".into(),
    );
    let parts = project.child_systems(project.root()).map(|s| {
        let uri = format!("{SPECS_URI}/{}", s.id);
        let name = view::display_name(&s.name);
        resource(
            uri,
            &name,
            format!("Specs of the system {}.", quoted(&name)),
        )
    });
    std::iter::once(whole).chain(parts).collect()
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .build();
        let instructions = guidance::instructions(self.access);
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new(
                env!("CARGO_PKG_NAME"),
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(instructions)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.to_vec()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = request.name.into_owned();
        // Un outil non permis n'existe pas, même pour qui devine son nom.
        if !self.tools.iter().any(|t| t.name == name) {
            let message = format!("unknown tool \"{name}\"");
            return Err(ErrorData::invalid_params(message, None));
        }
        let arguments = Value::Object(request.arguments.unwrap_or_default());
        let reply = self
            .with_session(&context, move |session| {
                session.answer(|session| answer_tool_call(session, &name, arguments))
            })
            .await?;
        Ok(to_tool_result(reply).into())
    }

    async fn list_resources(
        &self,
        _: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let list = |session: &mut Session| {
            session.answer_without_news(|s| Ok(list_specs_resources(s.project())))
        };
        let reply = self.with_session(&context, list).await?;
        let resources = reply.result;
        let resources = resources.map_err(|e| ErrorData::internal_error(e, None))?;
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn list_resource_templates(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        let template = ResourceTemplate::new(format!("{SPECS_URI}/{{system_id}}"), "system-specs")
            .with_description("Specs of one system and its content, by system id.")
            .with_mime_type("text/markdown");
        Ok(ListResourceTemplatesResult::with_all_items(vec![template]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let uri = request.uri.clone();
        let read = move |session: &mut Session| {
            session.answer_without_news(|s| read_specs_resource(s, &uri))
        };
        let reply = self.with_session(&context, read).await?;
        let specs = reply
            .result
            .map_err(|e| ErrorData::resource_not_found(e, None))?;
        let text = format!("> Version: {}.\n\n{specs}", reply.viewed_version);
        let contents = ResourceContents::text(text, request.uri).with_mime_type("text/markdown");
        Ok(ReadResourceResult::new(vec![contents]).into())
    }
}
