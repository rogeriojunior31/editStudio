//! `editstudio`: the command line agents use to run visual reviews.
//!
//! Every command prints exactly one JSON object to stdout (one line, or
//! indented with `--pretty`), including argument errors. Only `--help` and
//! `--version` print text. See docs/AGENT-CLI.md.

use editstudio_cli::{capture, notes, out, rounds};

use clap::{ArgGroup, Args, Parser, Subcommand};
use editstudio_core::project::update_project;
use editstudio_core::{Point, Rect, Review};
use out::{Failure, Outcome};
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

const DEFAULT_TIMEOUT_SECS: u64 = 1800;

const AFTER_HELP: &str = "\
A review round:
  editstudio capture --window \"My App\" --output shots/home.png
  editstudio new .editstudio/review --title Landing --page home=shots/home.png
  editstudio review .editstudio/review --output .editstudio/round-1
  (then read the feedback path in the response)

Every command prints one JSON object: {\"ok\": true, \"command\": ...} or
{\"ok\": false, \"error\": {\"code\", \"message\"}}. Exit codes: 0 ok, 2 arguments,
3 UI/capture unavailable, 4 busy/no session, 5 file/project, 6 cancelled,
7 timeout, 9 not exportable. Coordinates are pixels of the page image.";

#[derive(Parser)]
#[command(name = "editstudio", bin_name = "editstudio", version, about = "Visual review rounds between people and AI agents", after_help = AFTER_HELP)]
struct Cli {
    /// Indent the JSON response for people.
    #[arg(long, global = true)]
    pretty: bool,
    #[command(subcommand)]
    command: Command,
}

fn timeout_parser() -> clap::builder::RangedU64ValueParser {
    clap::value_parser!(u64).range(1..=86400)
}

/// Animated pages. A .gif becomes an animation by itself.
#[derive(Args)]
struct SheetArgs {
    /// The image is a sprite sheet of WxH frames: each row is an animation, empty cells are skipped.
    #[arg(long, value_name = "WxH", value_parser = parse_cell)]
    grid: Option<(u32, u32)>,
    /// Frames per second for --grid sheets.
    #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(1..=60))]
    fps: u32,
    /// Names of the animations, row by row (or the GIF's): "idle,walk,attack".
    #[arg(long, value_name = "NAMES")]
    clips: Option<String>,
}

impl SheetArgs {
    fn sheet(self) -> rounds::Sheet {
        let clips = self.clips.map(|c| c.split(',').map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()).collect());
        rounds::Sheet { cell: self.grid, fps: self.fps, clips: clips.unwrap_or_default() }
    }
}

fn parse_cell(text: &str) -> Result<(u32, u32), String> {
    let (w, h) = text.split_once(['x', 'X']).ok_or("expected WxH, e.g. 64x64")?;
    let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| "bad width")?, h.trim().parse().map_err(|_| "bad height")?);
    if w == 0 || h == 0 {
        return Err("frames need a size".into());
    }
    Ok((w, h))
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum ThemeArg {
    /// Whatever this computer uses.
    System,
    Light,
    Dark,
}

/// How web pages are loaded and taken: `capture --url`, and URLs given to `new`/`add`.
#[derive(Args)]
struct WebArgs {
    /// Browser window for web pages, in CSS pixels.
    #[arg(long, value_name = "WxH", value_parser = parse_cell, default_value = "1280x800")]
    viewport: (u32, u32),
    /// Only the first screen of a web page, not the whole page.
    #[arg(long)]
    viewport_only: bool,
    /// Device pixels per CSS pixel for web pages (1 to 4; default 1, or the device's); 2 is sharp like a HiDPI screen.
    #[arg(long)]
    scale: Option<f64>,
    /// Take each web page on these screens, one page each (`home-mobile`, `home-desktop`):
    /// mobile (390x844 at 2x), tablet (820x1180 at 2x), desktop (1440x900) or WxH.
    #[arg(long, value_name = "DEVICE,...", value_delimiter = ',', value_parser = editstudio_cli::web::Device::parse)]
    devices: Vec<editstudio_cli::web::Device>,
    /// Color scheme web pages are asked for (prefers-color-scheme).
    #[arg(long, value_enum, default_value = "system")]
    theme: ThemeArg,
    /// Extra milliseconds to wait after a web page loads (fonts, animations).
    #[arg(long, value_name = "MS", default_value_t = 500)]
    wait: u64,
    /// Browser for web pages (Firefox, Edge, Chrome...). Default: the default browser, else an installed one.
    #[arg(long, env = "EDITSTUDIO_BROWSER")]
    browser: Option<PathBuf>,
    /// Do this on the page before taking it, in order (repeat): click:SELECTOR, hover:SELECTOR
    /// (real mouse input), wait:MS or eval:JAVASCRIPT. Opens menus, dialogs, hover states.
    #[arg(long = "do", value_name = "STEP", value_parser = editstudio_cli::web::Step::parse)]
    steps: Vec<editstudio_cli::web::Step>,
}

impl WebArgs {
    /// The settings, checked.
    fn settings(self) -> Result<editstudio_cli::web::Settings, Failure> {
        let (devices, scale) = (self.devices.clone(), self.scale);
        Ok(editstudio_cli::web::Settings { page: self.page(String::new())?, devices, scale })
    }

    /// The page settings, checked; `url` is filled in per page.
    fn page(self, url: String) -> Result<editstudio_cli::web::Page, Failure> {
        use editstudio_cli::web::Theme;
        if !url.is_empty() && !editstudio_cli::web::is_url(&url) {
            return Err(Failure::invalid(format!("--url must start with http://, https:// or file:// (got {url:?})")));
        }
        let scale = self.scale.unwrap_or(1.0);
        if !(1.0..=4.0).contains(&scale) {
            return Err(Failure::invalid("--scale must be between 1 and 4"));
        }
        let (w, h) = self.viewport;
        if !(200..=4000).contains(&w) || !(200..=4000).contains(&h) {
            return Err(Failure::invalid("--viewport must be between 200x200 and 4000x4000"));
        }
        Ok(editstudio_cli::web::Page {
            url,
            viewport: self.viewport,
            full: !self.viewport_only,
            scale,
            wait: std::time::Duration::from_millis(self.wait.min(60_000)),
            browser: self.browser,
            steps: self.steps,
            mobile: false,
            device: None,
            theme: match self.theme {
                ThemeArg::System => Theme::System,
                ThemeArg::Light => Theme::Light,
                ThemeArg::Dark => Theme::Dark,
            },
        })
    }
}

#[derive(Subcommand)]
enum Command {
    /// Create a review project from screenshots.
    New {
        /// Project folder to create (must not exist, or be empty).
        project: PathBuf,
        #[arg(long, default_value = "Review")]
        title: String,
        /// A screenshot `[ID=]PATH[#TITLE]`, or a web page `[ID=]URL` loaded now (title and context
        /// from the page). Repeat in page order. The id defaults to the file name or the URL's route.
        #[arg(long = "page", value_name = "[ID=]PATH[#TITLE]|[ID=]URL", required = true)]
        pages: Vec<String>,
        /// Image pixels per logical (CSS) pixel of the screenshots, e.g. 2 on HiDPI.
        #[arg(long)]
        pixel_ratio: Option<f64>,
        /// The pages are options for the person to pick one of: name the decision, e.g. "Header layout".
        #[arg(long, value_name = "NAME")]
        choice: Option<String>,
        /// With --choice: the pages are together one option of it (the same design on several pages).
        #[arg(long, value_name = "NAME", requires = "choice")]
        option: Option<String>,
        #[command(flatten)]
        sheet: SheetArgs,
        #[command(flatten)]
        web: WebArgs,
    },
    /// Add a page, or replace a page's screenshot for the next round (--replace).
    Add {
        project: PathBuf,
        /// A screenshot, or a web page URL (http, https, file) loaded now, with its title and context.
        image: String,
        /// Page id (default: from the file name, or the URL's route: / is "home").
        #[arg(long)]
        id: Option<String>,
        #[arg(long)]
        title: Option<String>,
        /// Swap the screenshot of page --id. Its notes and moves are cleared; id, title and position stay.
        #[arg(long, requires = "id")]
        replace: bool,
        /// Insert after this page instead of at the end.
        #[arg(long, value_name = "ID", conflicts_with = "replace")]
        after: Option<String>,
        /// Capture context as JSON, e.g. {"url": "...", "route": "..."}. Data for the agent.
        #[arg(long, value_name = "JSON")]
        context: Option<String>,
        /// Image pixels per logical (CSS) pixel, e.g. 2 on HiDPI (--replace keeps the old one by default).
        #[arg(long)]
        pixel_ratio: Option<f64>,
        /// The page is an option of this choice: pages with the same NAME are alternatives the person picks one of.
        #[arg(long, value_name = "NAME")]
        choice: Option<String>,
        /// The page belongs to this option of --choice: pages with the same option are picked together.
        #[arg(long, value_name = "NAME")]
        option: Option<String>,
        #[command(flatten)]
        sheet: SheetArgs,
        #[command(flatten)]
        web: WebArgs,
    },
    /// Load again the pages that came from URLs, the way they were taken, for the next round.
    /// Each keeps the version last reviewed to compare with, like `add --replace`.
    Recapture {
        project: PathBuf,
        /// Only these pages (repeat). Default: every page that came from a URL.
        #[arg(long = "page", value_name = "ID")]
        pages: Vec<String>,
        /// Browser to use (default: the default browser, else an installed one).
        #[arg(long, env = "EDITSTUDIO_BROWSER")]
        browser: Option<PathBuf>,
        /// Extra milliseconds to wait after each page loads.
        #[arg(long, value_name = "MS", default_value_t = 500)]
        wait: u64,
    },
    /// Sign in for web captures: opens URL in a normal browser window, on editStudio's own
    /// profile, and waits until the person signs in and closes it. Later captures with that
    /// browser are signed in. The person's everyday browser profile is never touched.
    Login {
        /// The page to sign in on.
        #[arg(required_unless_present = "forget")]
        url: Option<String>,
        /// Delete the kept sign-ins instead.
        #[arg(long, conflicts_with = "url")]
        forget: bool,
        /// Browser to sign in with: captures use the same one (default: the default browser).
        #[arg(long, env = "EDITSTUDIO_BROWSER")]
        browser: Option<PathBuf>,
        /// Seconds to wait for the window to be closed.
        #[arg(long, default_value_t = 900)]
        timeout: u64,
    },
    /// Remove a page.
    Remove { project: PathBuf, id: String },
    /// Pick a page as the option of its choice, as the review UI does (for scripts and tests).
    Choose {
        project: PathBuf,
        /// The option's page id.
        page: String,
        /// Unpick it instead.
        #[arg(long)]
        unpick: bool,
    },
    /// Pages, note counts and the review session.
    Status { project: PathBuf },
    /// Regions editStudio offers for selection in an image.
    Detect { image: PathBuf },
    /// Annotate a page (what the review UI does, for scripts and tests).
    #[command(subcommand)]
    Note(NoteCommand),
    /// Move and/or resize a block of a page, as dragging it in the UI does.
    #[command(group(ArgGroup::new("source").required(true).args(["from", "region_at"])))]
    #[command(group(ArgGroup::new("destination").required(true).args(["to", "by"])))]
    Move {
        project: PathBuf,
        #[command(flatten)]
        page: PageArg,
        /// The block to move: X,Y,W,H.
        #[arg(long, value_name = "X,Y,W,H", value_parser = parse_rect)]
        from: Option<Rect>,
        /// Or the detected region under X,Y.
        #[arg(long, value_name = "X,Y", value_parser = parse_point)]
        region_at: Option<Point>,
        /// With --region-at: 1 = smallest region, 2 = the next enclosing one...
        #[arg(long, default_value_t = 1, requires = "region_at")]
        level: usize,
        /// Where it goes: X,Y,W,H (a different size resizes it).
        #[arg(long, value_name = "X,Y,W,H", value_parser = parse_rect)]
        to: Option<Rect>,
        /// Or an offset from where it is: DX,DY.
        #[arg(long, value_name = "DX,DY", value_parser = parse_point, allow_hyphen_values = true)]
        by: Option<Point>,
        /// With --by: size factor (1.5 = 50% larger).
        #[arg(long, requires = "by")]
        scale: Option<f64>,
        /// What the person says about the move (optional).
        #[arg(long, default_value = "")]
        comment: String,
    },
    /// Open the review UI and wait until the person finishes or cancels.
    Review {
        project: PathBuf,
        /// Folder for this round's feedback (must not exist).
        #[arg(long)]
        output: PathBuf,
        /// Seconds to wait (1-86400).
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS, value_parser = timeout_parser())]
        timeout: u64,
        #[command(flatten)]
        ui: UiArg,
        /// Launch no UI: start the session and wait while the person opens it.
        #[arg(long)]
        no_launch: bool,
    },
    /// Keep waiting on the open session (after the agent's own tool call timed out).
    Wait {
        project: PathBuf,
        #[arg(long, default_value_t = DEFAULT_TIMEOUT_SECS, value_parser = timeout_parser())]
        timeout: u64,
    },
    /// Open the project in the review UI without starting a session.
    Open {
        project: PathBuf,
        #[command(flatten)]
        ui: UiArg,
    },
    /// Export the saved project as feedback, without waiting for anyone.
    Export {
        project: PathBuf,
        /// Folder to write (must not exist).
        #[arg(long)]
        output: PathBuf,
    },
    /// For review UIs: finish the open session with the project as saved.
    Submit { project: PathBuf },
    /// For review UIs: cancel the open session.
    Cancel { project: PathBuf },
    /// Screenshot a monitor, a window or a web page to a PNG.
    #[command(group(ArgGroup::new("subject").args(["window", "monitor", "url"])))]
    Capture {
        /// A window: its id, or part of its title or app name (see `windows`).
        #[arg(long)]
        window: Option<String>,
        /// A monitor by index (see `windows`). Default: the primary monitor.
        #[arg(long)]
        monitor: Option<usize>,
        /// A web page (http, https or file URL), loaded in a headless browser (Firefox or Chromium) and taken whole.
        #[arg(long)]
        url: Option<String>,
        #[command(flatten)]
        web: WebArgs,
        /// Keep only this part of the capture: X,Y,W,H.
        #[arg(long, value_name = "X,Y,W,H", value_parser = parse_rect)]
        crop: Option<Rect>,
        /// PNG to write (must not exist unless --overwrite).
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// Monitors and windows that `capture` can take.
    Windows,
    /// Make this installation ready for agents: put `editstudio` on the user's PATH and the
    /// agent skill where Claude Code finds it (the installer runs this). --remove undoes both.
    Setup {
        /// Undo: take the folder off PATH, remove the skill and the MCP client entries.
        #[arg(long)]
        remove: bool,
        /// Leave PATH alone.
        #[arg(long)]
        no_path: bool,
        /// Leave the skill alone.
        #[arg(long)]
        no_skill: bool,
        /// Leave the MCP clients' config alone (Claude Desktop, Cursor, Windsurf, VS Code, Codex).
        #[arg(long)]
        no_mcp: bool,
        /// Let Codex show skill descriptions to its model (omit_skill_descriptions = false
        /// under [features] in ~/.codex/config.toml), so it uses the skill on its own.
        /// Without it, setup asks when run in a terminal.
        #[arg(long, conflicts_with = "no_codex_skill_descriptions")]
        codex_skill_descriptions: bool,
        /// Leave Codex's skill descriptions setting alone, without asking.
        #[arg(long)]
        no_codex_skill_descriptions: bool,
    },
    /// Serve the Model Context Protocol over stdin/stdout, for agents that use MCP tools
    /// (Claude Desktop, Cursor, VS Code, Codex...): start_review, wait_for_feedback, next_round...
    Mcp,
    /// Update editStudio the way it was installed (installer, zip, Scoop, Cargo), once
    /// every editStudio window and command has closed. A copy built from source prints
    /// its command instead.
    Update {
        /// Only report whether a newer version is out, and how this copy updates.
        #[arg(long)]
        check: bool,
    },
    /// Check the installation: review UI, agent skill, screen capture.
    Doctor {
        #[command(flatten)]
        ui: UiArg,
    },
}

#[derive(Subcommand)]
enum NoteCommand {
    /// Add a note: a point, a box, a detected region, an arrow, a freehand line, the whole page, or the whole review.
    #[command(group(ArgGroup::new("spot").required(true).args(["at", "rect", "region_at", "arrow", "stroke", "whole_page", "review"])))]
    Add {
        project: PathBuf,
        #[command(flatten)]
        page: PageArg,
        /// A point: X,Y.
        #[arg(long, value_name = "X,Y", value_parser = parse_point)]
        at: Option<Point>,
        /// A box: X,Y,W,H.
        #[arg(long, value_name = "X,Y,W,H", value_parser = parse_rect)]
        rect: Option<Rect>,
        /// The detected region under X,Y (what clicking selects).
        #[arg(long, value_name = "X,Y", value_parser = parse_point)]
        region_at: Option<Point>,
        /// With --region-at: 1 = smallest region, 2 = the next enclosing one...
        #[arg(long, default_value_t = 1, requires = "region_at")]
        level: usize,
        /// An arrow from X1,Y1 to X2,Y2 ("this goes there").
        #[arg(long, value_name = "X1,Y1,X2,Y2", value_parser = parse_arrow)]
        arrow: Option<(Point, Point)>,
        /// A freehand line through points: "X,Y;X,Y;..." (circling, crossing out).
        #[arg(long, value_name = "X,Y;X,Y;...", value_parser = parse_stroke)]
        stroke: Option<StrokeArg>,
        /// About the whole page.
        #[arg(long)]
        whole_page: bool,
        /// About the whole review (all pages).
        #[arg(long)]
        review: bool,
        #[arg(long)]
        comment: String,
        /// The box belongs to the moved block it overlaps.
        #[arg(long, conflicts_with = "standalone")]
        child: bool,
        /// The box is separate from the moved block it overlaps.
        #[arg(long)]
        standalone: bool,
    },
    /// List notes with their on-screen numbers.
    List {
        project: PathBuf,
        #[command(flatten)]
        page: PageArg,
    },
    /// Change a note's comment. ID: a note id (or its first 4+ characters) or review-N.
    Edit {
        project: PathBuf,
        id: String,
        #[command(flatten)]
        page: PageArg,
        #[arg(long)]
        comment: String,
    },
    /// Put a note somewhere else, or reshape it, keeping its words: a point moves (--at), a box
    /// moves or resizes (--rect), an arrow's ends move (--arrow), a line moves (--stroke).
    /// A note keeps its kind; moves are changed with `move`.
    #[command(group(ArgGroup::new("spot").required(true).args(["at", "rect", "arrow", "stroke"])))]
    Place {
        project: PathBuf,
        id: String,
        #[command(flatten)]
        page: PageArg,
        #[arg(long, value_name = "X,Y", value_parser = parse_point)]
        at: Option<Point>,
        #[arg(long, value_name = "X,Y,W,H", value_parser = parse_rect)]
        rect: Option<Rect>,
        #[arg(long, value_name = "X1,Y1,X2,Y2", value_parser = parse_arrow)]
        arrow: Option<(Point, Point)>,
        #[arg(long, value_name = "X,Y;X,Y;...", value_parser = parse_stroke)]
        stroke: Option<StrokeArg>,
        /// The box belongs to the moved block it now overlaps.
        #[arg(long, conflicts_with = "standalone")]
        child: bool,
        /// The box is separate from the moved block it now overlaps.
        #[arg(long)]
        standalone: bool,
    },
    /// Delete a note. Deleting a move puts the block back.
    Remove {
        project: PathBuf,
        id: String,
        #[command(flatten)]
        page: PageArg,
    },
}

#[derive(Args)]
struct PageArg {
    /// Page id (optional when the project has one page).
    #[arg(long = "page", value_name = "ID")]
    page: Option<String>,
}

#[derive(Args)]
struct UiArg {
    /// Review UI executable, run as `<ui> <project>`. Default: $EDITSTUDIO_UI, else the
    /// editStudio app installed beside this command, else `editstudio-app` on PATH.
    #[arg(long, env = "EDITSTUDIO_UI")]
    ui: Option<PathBuf>,
}

fn numbers<const N: usize>(text: &str) -> Result<[i32; N], String> {
    let parts: Vec<&str> = text.split(',').map(str::trim).collect();
    if parts.len() != N {
        return Err(format!("expected {N} comma-separated integers, got {text:?}"));
    }
    let mut out = [0; N];
    for (slot, part) in out.iter_mut().zip(parts) {
        *slot = part.parse().map_err(|_| format!("{part:?} is not an integer"))?;
    }
    Ok(out)
}

fn parse_point(text: &str) -> Result<Point, String> {
    let [x, y] = numbers::<2>(text)?;
    Ok(Point::new(x, y))
}

fn parse_arrow(text: &str) -> Result<(Point, Point), String> {
    let [x1, y1, x2, y2] = numbers::<4>(text)?;
    Ok((Point::new(x1, y1), Point::new(x2, y2)))
}

/// `--stroke` points (a wrapper: clap would read a bare `Vec` as repeated flags).
#[derive(Clone)]
struct StrokeArg(Vec<Point>);

fn parse_stroke(text: &str) -> Result<StrokeArg, String> {
    let points = text.split(';').filter(|p| !p.trim().is_empty()).map(parse_point).collect::<Result<Vec<_>, _>>()?;
    if points.len() < 2 {
        return Err("a stroke needs at least two points: X,Y;X,Y".into());
    }
    Ok(StrokeArg(points))
}

fn parse_rect(text: &str) -> Result<Rect, String> {
    let [x, y, w, h] = numbers::<4>(text)?;
    if w <= 0 || h <= 0 {
        return Err("width and height must be positive".into());
    }
    Ok(Rect::new(x, y, w, h))
}

fn main() -> ExitCode {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let pretty = args.iter().any(|a| a == "--pretty");
    let (name, result) = match Cli::try_parse_from(&args) {
        // The protocol owns stdout until the client disconnects.
        Ok(Cli { command: Command::Mcp, .. }) => {
            return match editstudio_cli::mcp::serve() {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        Ok(cli) => run(cli.command),
        Err(e) if matches!(e.kind(), clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion) => {
            let _ = e.print();
            return ExitCode::SUCCESS;
        }
        Err(e) => (command_name(&args), Err(usage_failure(&e))),
    };
    let (response, exit) = out::render(&name, result);
    if pretty {
        println!("{}", serde_json::to_string_pretty(&response).expect("JSON values serialize"));
    } else {
        println!("{response}");
    }
    ExitCode::from(exit)
}

/// The subcommand named on the command line, for errors before parsing ends.
fn command_name(args: &[std::ffi::OsString]) -> String {
    let mut words = args.iter().skip(1).map(|a| a.to_string_lossy().into_owned()).filter(|a| !a.starts_with('-'));
    match words.next() {
        Some(note) if note == "note" => words.next().map_or(note.clone(), |sub| format!("note {sub}")),
        Some(word) => word,
        None => String::new(),
    }
}

/// clap's message without colour or help footer, plus the usage line.
fn usage_failure(e: &clap::Error) -> Failure {
    let text = e.render().to_string();
    let message = text.lines().next().unwrap_or("invalid arguments").trim_start_matches("error: ").to_owned();
    let usage = text.lines().find_map(|l| l.trim().strip_prefix("Usage: ")).map(str::to_owned);
    match usage {
        Some(usage) => Failure::invalid(message).with("usage", usage),
        None => Failure::invalid(message),
    }
}

/// Runs a change on the project under its lock: load, change, save.
fn change(project: &Path, f: impl FnOnce(&mut Review) -> Outcome) -> Outcome {
    update_project(project, f)
}

/// `add`: one page, or for a URL on several devices one page each
/// (`<id>-<device>`), all loaded before the project is locked.
fn add_pages(project: &Path, target: &str, sheet: &rounds::Sheet, web: &editstudio_cli::web::Settings, args: rounds::AddArgs) -> Outcome {
    let variants = if editstudio_cli::web::is_url(target) { web.pages_for(target) } else { vec![web.page.clone()] };
    if let [page] = variants.as_slice() {
        let loaded = rounds::load(target, sheet, page)?;
        return change(project, |r| rounds::add(project, r, target, loaded, args));
    }
    let jobs: Vec<(String, editstudio_cli::web::Page)> = variants.iter().map(|p| (target.to_owned(), p.clone())).collect();
    let loaded = rounds::load_many(&jobs, sheet).into_iter().collect::<Result<Vec<_>, Failure>>()?;
    let base = match &args.id {
        Some(id) => id.clone(),
        None => rounds::id_from_url(target, &[]),
    };
    change(project, |r| {
        let mut after = args.after.clone();
        let mut added = Vec::new();
        for (page, mut loaded) in variants.iter().zip(loaded) {
            let device = page.device.clone().unwrap_or_default();
            let id = format!("{base}-{device}");
            loaded.title = Some(format!("{} · {device}", loaded.title.take().or(args.title.clone()).unwrap_or_else(|| base.clone())));
            let one = rounds::AddArgs { id: Some(id.clone()), title: None, after: after.clone(), ..args.clone() };
            added.push(rounds::add(project, r, target, loaded, one)?);
            if after.is_some() {
                after = Some(id);
            }
        }
        Ok(serde_json::json!({ "pages": added }))
    })
}

/// When the person last finished a review of `project`, if ever.
fn last_review(project: &Path) -> Option<String> {
    editstudio_core::session::read_session(project)
        .ok()
        .flatten()
        .filter(|s| s.status == editstudio_core::session::SessionStatus::Submitted)
        .map(|s| s.updated_at)
}

/// Loads the URL pages again (outside the project lock: pages take seconds),
/// then swaps them in. A page that fails to load keeps its screenshot.
fn recapture(project: &Path, ids: &[String], browser: Option<PathBuf>, wait: u64) -> Outcome {
    let base = WebArgs {
        viewport: (1280, 800),
        viewport_only: false,
        scale: None,
        devices: Vec::new(),
        theme: ThemeArg::System,
        wait,
        browser,
        steps: Vec::new(),
    }
    .page(String::new())?;
    let review = editstudio_core::project::load_project(project).map_err(Failure::from)?;
    let targets = rounds::web_pages(&review, ids, &base)?;
    let jobs: Vec<(String, editstudio_cli::web::Page)> = targets.iter().map(|(_, web)| (web.url.clone(), web.clone())).collect();
    let mut loaded = Vec::new();
    let mut failed = Vec::new();
    for ((id, web), result) in targets.into_iter().zip(rounds::load_many(&jobs, &rounds::Sheet::default())) {
        match result {
            Ok(page) => loaded.push((id, web.url, page)),
            Err(e) => failed.push(serde_json::json!({ "page": id, "url": web.url, "error": e.message })),
        }
    }
    if loaded.is_empty() {
        return Err(Failure::new("page_failed", 3, "no page could be loaded again (is the site running?)").with("failed", failed));
    }
    let last_review = last_review(project);
    change(project, |r| {
        let mut recaptured = Vec::new();
        for (id, url, page) in loaded {
            let args = rounds::AddArgs {
                id: Some(id),
                title: None,
                replace: true,
                context: None,
                after: None,
                pixel_ratio: None,
                choice: None,
                option: None,
                last_review: last_review.clone(),
            };
            recaptured.push(rounds::add(project, r, &url, page, args)?);
        }
        Ok(serde_json::json!({ "recaptured": recaptured, "failed": failed }))
    })
}

fn run(command: Command) -> (String, Outcome) {
    use Command as C;
    let (name, result) = match command {
        C::New { project, title, pages, pixel_ratio, choice, option, sheet, web } => {
            let result =
                web.settings().and_then(|web| rounds::new(&project, title, &pages, pixel_ratio, choice, option, &sheet.sheet(), &web));
            ("new", result)
        }
        C::Add { project, image, id, title, replace, after, context, pixel_ratio, choice, option, sheet, web } => {
            let last_review = last_review(&project);
            let args = rounds::AddArgs { id, title, replace, context, after, pixel_ratio, choice, option, last_review };
            ("add", web.settings().and_then(|web| add_pages(&project, &image, &sheet.sheet(), &web, args)))
        }
        C::Login { url, forget, browser, timeout } => {
            let result = match url {
                _ if forget => editstudio_cli::web::forget(browser),
                Some(url) if editstudio_cli::web::is_url(&url) => {
                    editstudio_cli::web::login(&url, browser, std::time::Duration::from_secs(timeout))
                }
                Some(url) => Err(Failure::invalid(format!("expected an http, https or file URL (got {url:?})"))),
                None => unreachable!("clap requires a URL"),
            };
            ("login", result)
        }
        C::Recapture { project, pages, browser, wait } => ("recapture", recapture(&project, &pages, browser, wait)),
        C::Remove { project, id } => ("remove", change(&project, |r| rounds::remove(r, &id))),
        C::Choose { project, page, unpick } => ("choose", change(&project, |r| rounds::set_chosen(r, &page, !unpick))),
        C::Status { project } => ("status", rounds::status(&project)),
        C::Detect { image } => ("detect", rounds::detect(&image)),
        C::Note(note) => return run_note(note),
        C::Move { project, page, from, region_at, level, to, by, scale, comment } => {
            let source = match (from, region_at) {
                (Some(r), _) => notes::Source::Rect(r),
                (None, Some(p)) => notes::Source::RegionAt(p, level),
                (None, None) => unreachable!("clap requires a source"),
            };
            let destination = match (to, by) {
                (Some(r), _) => notes::Destination::Rect(r),
                (None, Some(d)) => notes::Destination::By(d, scale),
                (None, None) => unreachable!("clap requires a destination"),
            };
            ("move", change(&project, |r| notes::move_block(r, page.page.as_deref(), source, destination, &comment)))
        }
        C::Review { project, output, timeout, ui, no_launch } => ("review", rounds::review(&project, &output, timeout, ui.ui, no_launch)),
        C::Wait { project, timeout } => ("wait", rounds::wait(&project, timeout)),
        C::Open { project, ui } => ("open", rounds::open(&project, ui.ui)),
        C::Export { project, output } => ("export", rounds::export(&project, &output)),
        C::Submit { project } => ("submit", rounds::submit(&project)),
        C::Cancel { project } => ("cancel", rounds::cancel(&project)),
        C::Capture { window, monitor, url, web, crop, output, overwrite } => {
            let subject = match (window, url) {
                (Some(w), _) => Ok(capture::Subject::Window(w)),
                (None, Some(url)) => web.settings().and_then(|web| match web.pages_for(&url).as_slice() {
                    [_] if !editstudio_cli::web::is_url(&url) => {
                        Err(Failure::invalid(format!("--url must start with http://, https:// or file:// (got {url:?})")))
                    }
                    [page] => Ok(capture::Subject::Url(page.clone())),
                    _ => Err(Failure::invalid("capture takes one device (one file); new and add take several")),
                }),
                (None, None) => Ok(capture::Subject::Monitor(monitor)),
            };
            ("capture", subject.and_then(|subject| capture::capture(subject, crop, &output, overwrite)))
        }
        C::Windows => ("windows", capture::windows()),
        C::Setup { remove, no_path, no_skill, no_mcp, codex_skill_descriptions, no_codex_skill_descriptions } => {
            let codex = (codex_skill_descriptions || no_codex_skill_descriptions).then_some(codex_skill_descriptions);
            ("setup", editstudio_cli::setup::setup(remove, !no_path, !no_skill, !no_mcp, codex))
        }
        C::Doctor { ui } => ("doctor", rounds::doctor(ui.ui)),
        C::Update { check } => ("update", editstudio_cli::update::update(check)),
        C::Mcp => unreachable!("main serves MCP before running commands"),
    };
    (name.to_owned(), result)
}

fn run_note(command: NoteCommand) -> (String, Outcome) {
    use NoteCommand as N;
    let (name, result) = match command {
        N::Add { project, page, at, rect, region_at, level, arrow, stroke, whole_page, review, comment, child, standalone } => {
            let spot = if let Some(p) = at {
                Some(notes::Spot::Point(p))
            } else if let Some(r) = rect {
                Some(notes::Spot::Rect(r))
            } else if let Some(p) = region_at {
                Some(notes::Spot::RegionAt(p, level))
            } else if let Some((from, to)) = arrow {
                Some(notes::Spot::Arrow(from, to))
            } else if let Some(StrokeArg(points)) = stroke {
                Some(notes::Spot::Stroke(points, None))
            } else if whole_page {
                Some(notes::Spot::WholePage)
            } else {
                None
            };
            let ownership = match (child, standalone) {
                (true, _) => notes::Ownership::Child,
                (_, true) => notes::Ownership::Standalone,
                _ => notes::Ownership::Ask,
            };
            if review && page.page.is_some() {
                return ("note add".into(), Err(Failure::invalid("--review notes belong to no page: drop --page")));
            }
            ("note add", change(&project, |r| notes::add(r, page.page.as_deref(), spot, &comment, ownership)))
        }
        N::List { project, page } => ("note list", notes::list(&project, page.page.as_deref())),
        N::Edit { project, id, page, comment } => ("note edit", change(&project, |r| notes::edit(r, page.page.as_deref(), &id, &comment))),
        N::Place { project, id, page, at, rect, arrow, stroke, child, standalone } => {
            let spot = match (at, rect, arrow, stroke) {
                (Some(p), ..) => notes::Spot::Point(p),
                (_, Some(r), ..) => notes::Spot::Rect(r),
                (_, _, Some((from, to)), _) => notes::Spot::Arrow(from, to),
                (_, _, _, Some(StrokeArg(points))) => notes::Spot::Stroke(points, None),
                _ => unreachable!("clap requires one"),
            };
            let ownership = match (child, standalone) {
                (true, _) => notes::Ownership::Child,
                (_, true) => notes::Ownership::Standalone,
                _ => notes::Ownership::Ask,
            };
            ("note place", change(&project, |r| notes::place_note(r, page.page.as_deref(), &id, spot, ownership)))
        }
        N::Remove { project, id, page } => ("note remove", change(&project, |r| notes::remove(r, page.page.as_deref(), &id))),
    };
    (name.to_owned(), result)
}
