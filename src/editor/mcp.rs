//! What a client of the Model Context Protocol, such as Claude Code, can do in the
//! editor. `crate::mcp` is the server; here each of its calls is carried out on the
//! thread of the engine, between two frames, so that it meets the editor as the user
//! left it. The tools are listed in `tools`, and `docs/MCP.md` says how to connect.

mod args;
mod assets;
mod effects;
mod picture;
mod profiler;
mod scene;
mod terrain;
mod tools;

use self::args::Args;
use super::{ui::Shell, EditorState};
use crate::{
    mcp::{Call, Reply, Server, Service, PORT},
    renderer::{Grabbed, Renderer},
};
use serde_json::Value;
use std::{
    sync::mpsc::Sender,
    time::{Duration, Instant},
};

/// A picture waits for the scene to stop changing: at least this many frames and this
/// long after it is asked for, which lets an edit reach the renderer and its windows
/// open, and at most this long.
const MIN_PICTURE_FRAMES: u32 = 3;
const MIN_PICTURE_WAIT: Duration = Duration::from_millis(600);
const MAX_PICTURE_WAIT: Duration = Duration::from_secs(30);
/// How long a picture of an asset waits for the window of the Asset Library to show it.
const LIBRARY_WAIT: Duration = Duration::from_secs(5);

/// What a tool works with.
pub struct Context<'a> {
    pub state: &'a mut EditorState,
    pub shell: &'a mut Shell,
    pub renderer: &'a mut Renderer,
}

/// A call that is answered in a later frame.
pub enum Pending {
    /// A map is being generated; `installed` counts those that had come before it.
    Generation { installed: u32 },
    /// A model is being imported, to be called `name` if one was asked for.
    Import { name: Option<String> },
    Picture {
        what: Grabbed,
        width: u32,
        frames: u32,
        since: Instant,
    },
}

/// What became of a call.
pub enum Outcome {
    Done(Reply),
    Later(Pending),
}

impl Outcome {
    pub fn json(value: &Value) -> Self {
        Self::Done(Reply::json(value))
    }
}

/// What a tool returns, or why it did nothing.
pub type Answer = Result<Outcome, String>;

/// What `RG_MCP` asks for.
#[derive(Clone, Copy)]
enum Asked {
    /// Nothing: the setting of the Settings panel decides.
    Setting,
    Off,
    Port(u16),
}

impl Asked {
    fn read() -> Self {
        let Ok(value) = std::env::var("RG_MCP") else {
            return Self::Setting;
        };
        match value.trim().parse() {
            Ok(port) if port > 0 => Self::Port(port),
            _ if matches!(value.trim(), "0" | "off") => Self::Off,
            _ => {
                eprintln!("RG_MCP: {value} is neither a port nor `off`.");
                Self::Off
            }
        }
    }
}

/// The server of the editor, and the call that it has not answered yet. Calls are
/// carried out one at a time.
pub struct Mcp {
    asked: Asked,
    /// Whether the user can see this run, which one that takes a picture or measures is
    /// not: without `RG_MCP`, only such a run listens.
    interactive: bool,
    server: Option<Server>,
    /// The server could not start: it is not tried again until the setting changes.
    failed: bool,
    pending: Option<(Sender<Reply>, Pending)>,
}

impl Mcp {
    pub fn new(interactive: bool) -> Self {
        Self {
            asked: Asked::read(),
            interactive,
            server: None,
            failed: false,
            pending: None,
        }
    }

    /// Starts or stops the server, as asked.
    fn follow(&mut self, shell: &mut Shell) {
        let port = match self.asked {
            Asked::Port(port) => Some(port),
            Asked::Off => None,
            Asked::Setting => (self.interactive && shell.settings.mcp).then_some(PORT),
        };
        let Some(port) = port else {
            if self.server.take().is_some() || self.failed {
                // No client can ask for it to stop any more.
                crate::profiler::set_wanted(crate::profiler::Client::Mcp, false);
                shell.settings.mcp_status.clear();
            }
            self.failed = false;
            return;
        };
        if self.server.is_some() || self.failed {
            return;
        }
        match Server::start(port, service()) {
            Ok(server) => {
                println!("MCP server: {}", server.url());
                shell.settings.mcp_status = format!("Listening at {}", server.url());
                self.server = Some(server);
            }
            Err(error) => {
                eprintln!("MCP server: could not listen on port {port}: {error}");
                shell.settings.mcp_status = format!(
                    "Could not listen on port {port}, which another editor may have: {error}"
                );
                self.failed = true;
            }
        }
    }

    /// Answers the calls that wait. Call it between frames.
    pub fn serve(&mut self, mut context: Context) {
        self.follow(context.shell);
        self.resume(&mut context);
        while self.pending.is_none() {
            let Some(call) = self.server.as_ref().and_then(Server::next) else {
                return;
            };
            let Call {
                tool,
                arguments,
                reply,
            } = call;
            match dispatch(&mut context, &tool, &arguments) {
                // A client that has given up is not an error.
                Ok(Outcome::Done(done)) => drop(reply.send(done)),
                Ok(Outcome::Later(pending)) => self.pending = Some((reply, pending)),
                Err(why) => drop(reply.send(Reply::failure(why))),
            }
        }
    }

    /// Answers the call that waits for an import or a generation, if it has ended.
    fn resume(&mut self, context: &mut Context) {
        let done = match &self.pending {
            Some((_, Pending::Generation { installed })) => terrain::generated(context, *installed),
            Some((_, Pending::Import { name })) => assets::imported(context, name.as_deref()),
            _ => None,
        };
        if let Some(done) = done {
            if let Some((reply, _)) = self.pending.take() {
                drop(reply.send(done.unwrap_or_else(Reply::failure)));
            }
        }
    }

    /// Answers the call that waits for a picture, once a frame has been drawn and the
    /// scene has settled. `refining` says that it has not, and `visible` that the editor
    /// is on screen.
    pub fn watch(&mut self, context: Context, refining: bool, visible: bool) {
        let Some((
            _,
            Pending::Picture {
                what,
                width,
                frames,
                since,
            },
        )) = &mut self.pending
        else {
            return;
        };
        *frames += 1;
        let (what, width) = (*what, *width);
        let waited = since.elapsed();
        let window = match what {
            Grabbed::Scene => None,
            Grabbed::Patch | Grabbed::Preview => Some(&context.shell.library),
            Grabbed::Tree => Some(&context.shell.tree_editor),
        };
        let opening =
            window.is_some_and(|window| window.pane.rect.is_none()) && waited < LIBRARY_WAIT;
        let settled =
            *frames >= MIN_PICTURE_FRAMES && waited >= MIN_PICTURE_WAIT && !refining && !opening;
        if visible && !settled && waited < MAX_PICTURE_WAIT {
            return;
        }
        let shown = if !visible {
            Err("The editor window is minimised, so it draws nothing. Restore it.".into())
        } else {
            picture::take(context, what, width, !settled)
        };
        if let Some((reply, _)) = self.pending.take() {
            drop(reply.send(shown.unwrap_or_else(Reply::failure)));
        }
    }
}

fn service() -> Service {
    Service {
        name: "rustgine",
        version: env!("CARGO_PKG_VERSION"),
        instructions: tools::INSTRUCTIONS,
        tools: tools::list_all(),
    }
}

/// Refuses an edit at a moment when the editor cannot take one.
fn may_edit(context: &Context) -> Result<(), String> {
    let state = &context.state;
    if context.shell.playing.is_some() {
        return Err("The game is playing in the editor. Stop it before editing.".into());
    }
    if state.generation_running() {
        return Err("A map is being generated. Wait until it is done.".into());
    }
    if state.history.is_busy() {
        return Err("The user is in the middle of an edit. Try again in a moment.".into());
    }
    Ok(())
}

fn dispatch(context: &mut Context, tool: &str, arguments: &Value) -> Answer {
    let args = Args::new(arguments)?;
    if !tools::is_read_only(tool) {
        may_edit(context)?;
    }
    match tool {
        "get_status" => scene::status(context, args),
        "screenshot" => picture::ask(context, args),
        "set_camera" => scene::set_camera(context, args),
        "undo" => scene::undo(context, args),
        "new_map" => scene::new_map(context, args),
        "open_map" => scene::open_map(context, args),
        "save_map" => scene::save_map(context, args),
        "get_atmosphere" => scene::get_atmosphere(context, args),
        "set_atmosphere" => scene::set_atmosphere(context, args),
        "generate_terrain" => terrain::generate(context, args),
        "get_terrain" => terrain::get(context, args),
        "set_terrain" => terrain::set(context, args),
        "sculpt_terrain" => terrain::sculpt(context, args),
        "get_ground" => terrain::get_ground(context, args),
        "set_ground" => terrain::set_ground(context, args),
        "paint_ground" => terrain::paint(context, args),
        "edit_trees" => terrain::edit_trees(context, args),
        "get_biome" => assets::get_biome(context, args),
        "set_biome" => assets::set_biome(context, args),
        "list_assets" => assets::list(context, args),
        "get_asset" => assets::get(context, args),
        "show_asset" => assets::show(context, args),
        "create_asset" => assets::create(context, args),
        "update_asset" => assets::update(context, args),
        "rename_asset" => assets::rename(context, args),
        "duplicate_asset" => assets::duplicate(context, args),
        "delete_asset" => assets::delete(context, args),
        "move_asset" => assets::move_to(context, args),
        "edit_folder" => assets::edit_folder(context, args),
        "import_texture" => assets::import_texture(context, args),
        "replace_texture_picture" => assets::replace_picture(context, args),
        "import_model" => assets::import_model(context, args),
        "reimport_model" => assets::reimport_model(context, args),
        "export_tree" => assets::export_tree(context, args),
        "get_effect" => effects::get(context, args),
        "set_effect" => effects::set(context, args),
        "place_effect" => effects::place(context, args),
        "profiler" => profiler::read(context, args),
        _ => Err(format!("There is no tool named {tool}.")),
    }
}
