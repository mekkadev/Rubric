//! The desktop shell: a window, a menu, and the library file.
//!
//! It holds no reading logic. Every command in [`commands`] is a wrapper over
//! rubric-core, and every menu selection leaves here as an event for the
//! interface to act on — the shell never decides what a menu item means. The
//! settings a reader actually uses are a screen inside the window; the menu
//! only says the same things a second way, for the hands that expect it.
//!
//! Three events reach the interface, all emitted to every window:
//!
//! | event | payload | sent when |
//! | --- | --- | --- |
//! | `rubric://menu` | the item's id, a string | a menu item is chosen |
//! | `rubric://opened` | the book's id | a book was opened from the Finder |
//! | `rubric://open-failed` | a sentence | that book could not be added |
//!
//! One thing reaches the interface that is not an event and not a command: a
//! rendered chapter, over the `rubric-audio` scheme registered below. It is
//! served rather than sent because a chapter is tens of megabytes and a player
//! wants to seek within it; see [`commands::AUDIO_SCHEME`].
//!
//! The ids carried by `rubric://menu` are exactly the `id` fields of the menu
//! tables below: `about`, `settings`, `add-book`, `add-from-address`,
//! `open-catalogue`, `stock:<name>` for each of the nine stocks in
//! `src/types.ts`, `text-larger`, `text-smaller`, `flow`, `spread`,
//! `contents`, `library`, `marks`, `reading-log`, `find`, `palette`,
//! `speech`.

mod audio;
mod commands;

use commands::Engine;
use rubric_core::narrate::neural::VOICES_FOLDER;
use rubric_core::store::Library;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::menu::{Menu, MenuBuilder, MenuEvent, MenuItemBuilder, Submenu, SubmenuBuilder};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, RunEvent, Runtime, WebviewWindow,
    WindowEvent,
};

/// The window may not be restored smaller than the page can be set at.
const MIN_WIDTH: f64 = 640.0;
const MIN_HEIGHT: f64 = 480.0;

/// How much of the title bar has to land on a screen for the window to be
/// draggable back into view.
const GRIP: f64 = 40.0;

/// A menu item was chosen. The payload is the item's id and nothing else.
const MENU_EVENT: &str = "rubric://menu";

/// A book arrived from the Finder and is now in the library. The payload is
/// its id, so the interface can go straight to it.
const OPENED_EVENT: &str = "rubric://opened";

/// A book arrived from the Finder and could not be read. The payload is the
/// sentence to show.
const OPEN_FAILED_EVENT: &str = "rubric://open-failed";

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .menu(|handle| menu(handle))
        .on_menu_event(|handle, event| announce(handle, event))
        .invoke_handler(tauri::generate_handler![
            commands::library_list,
            commands::import_url,
            commands::import_path,
            commands::remove_book,
            commands::open_book,
            commands::chapter_html,
            commands::cover_data_url,
            commands::document,
            commands::set_progress,
            commands::highlights,
            commands::add_highlight,
            commands::set_note,
            commands::remove_highlight,
            commands::bookmarks,
            commands::add_bookmark,
            commands::remove_bookmark,
            commands::reading_log,
            commands::log_reading,
            commands::catalogue,
            commands::catalogue_search,
            commands::look_up,
            commands::search,
            commands::settings,
            commands::set_settings,
            commands::set_ink,
            commands::translate,
            commands::voices,
            commands::install_voice,
            commands::narrate,
            commands::narration_status,
            commands::cancel_narration,
            commands::clear_narration,
            commands::audio_url,
            commands::timings,
            commands::export_audiobook,
            commands::set_secret,
            commands::has_secret,
        ])
        // A chapter of audio is tens of megabytes. It is served, not sent: the
        // player is handed an address and asks for the parts of it it needs.
        // See [`commands::AUDIO_SCHEME`].
        .register_asynchronous_uri_scheme_protocol(
            commands::AUDIO_SCHEME,
            |context, request, responder| {
                commands::serve_audio(context.app_handle(), request, responder);
            },
        )
        .setup(|app| {
            let dir = rubric_dir(app.handle())?;
            std::fs::create_dir_all(&dir)?;
            let file = dir.join("library.sqlite");
            app.manage(Engine::new(
                Library::open(&file)?,
                file,
                dir.join(VOICES_FOLDER),
            ));

            if let Some(window) = app.get_webview_window("main") {
                restore(app.handle(), &window);
                watch(app.handle(), &window);
                // Configured hidden so the restored geometry is in place before
                // the window is ever drawn.
                window.show()?;
            }

            // A book double-clicked in Explorer or passed on the command line.
            // macOS sends this as an event instead, handled in `run` below.
            #[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
            take_from_command_line(app.handle());

            Ok(())
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|handle, event| match &event {
            // Closing the last window is a request to exit, and it is refused
            // while a book is still being read aloud: a rendering runs for
            // hours, and a reader who puts the window away has not asked for it
            // to stop. The application stays in the Dock, and clicking it there
            // brings the window back. Quitting outright still quits.
            RunEvent::ExitRequested {
                api, code: None, ..
            } if rendering(handle) => {
                remember(handle, Patience::Wait);
                api.prevent_exit();
            }
            RunEvent::ExitRequested { .. } | RunEvent::Exit => remember(handle, Patience::Wait),
            #[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
            RunEvent::Opened { urls } => take_in(handle, urls),
            // The reader closed the window and then clicked the icon in the
            // Dock. Without this, Rubric is running with nothing to show for
            // itself.
            #[cfg(target_os = "macos")]
            RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => show_again(handle),
            _ => {}
        }),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}

/// `~/Library/Application Support/Rubric`. Named for the product rather than
/// for the bundle identifier: a reader looking for their library should find a
/// word they recognise.
fn rubric_dir<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<PathBuf> {
    Ok(app.path().data_dir()?.join("Rubric"))
}

/// Whether any book is being read aloud this instant.
fn rendering(app: &AppHandle) -> bool {
    app.try_state::<Engine>()
        .is_some_and(|engine| engine.rendering())
}

/// One line of a menu: an item, or the rule between two groups.
///
/// The id is the whole of what the shell knows about an item. It goes out as
/// the payload of `rubric://menu`, and the interface decides what it meant.
struct Line {
    /// Empty for a rule.
    id: &'static str,
    text: &'static str,
    /// Empty when the item has no shortcut.
    key: &'static str,
}

/// The rule between two groups of items.
const RULE: Line = Line {
    id: "",
    text: "",
    key: "",
};

const fn line(id: &'static str, text: &'static str, key: &'static str) -> Line {
    Line { id, text, key }
}

/// The application menu. About and Settings are ours; the rest of it is the
/// system's, and Quit has to be the real one — no event can end a process the
/// way the reader means it to.
const APP: &[Line] = &[
    line("about", "About Rubric", ""),
    RULE,
    line("settings", "Settings…", "CmdOrCtrl+Comma"),
];

const FILE: &[Line] = &[
    line("add-book", "Add Book…", "CmdOrCtrl+O"),
    line("add-from-address", "Add from Address…", "CmdOrCtrl+L"),
    RULE,
    line("open-catalogue", "Open Catalogue…", ""),
];

/// The nine stocks, in the order `STOCKS` gives them in `src/types.ts`, then
/// the two sizes, then the three things that decide how the book is set out:
/// a page or a column, one leaf or an open spread, and whether the contents
/// stand along the leading edge.
///
/// Larger is Cmd and the key the plus sign sits on, which is what Cmd-plus has
/// always meant on a Mac keyboard.
///
/// Spread and Contents are toggles, and they carry no check mark, for the same
/// reason Flow carries none: whether the spread is set and whether the contents
/// are showing is the interface's to know. The shell would have to be told, and
/// a check mark that lags what is on screen is worse than no check mark. The
/// item says the name of the thing; choosing it turns that thing over.
///
/// Contents used to sit in Go, when it was a page to travel to. It is a panel
/// that stands open now, so it belongs with the other decisions about how the
/// book is laid out. The id it emits has not changed, so neither has the
/// interface. `Ctrl+Cmd+S` is what macOS has meant by a sidebar since Mail, and
/// an accelerator is physics, not visual language.
const VIEW: &[Line] = &[
    line("stock:auto", "Automatic", ""),
    line("stock:paper", "Paper", ""),
    line("stock:linen", "Linen", ""),
    line("stock:newsprint", "Newsprint", ""),
    line("stock:sepia", "Sepia", ""),
    line("stock:dusk", "Dusk", ""),
    line("stock:slate", "Slate", ""),
    line("stock:night", "Night", ""),
    line("stock:ink", "Ink", ""),
    RULE,
    line("text-larger", "Larger", "CmdOrCtrl+Equal"),
    line("text-smaller", "Smaller", "CmdOrCtrl+Minus"),
    RULE,
    line("flow", "Flow", "CmdOrCtrl+R"),
    line("spread", "Spread", ""),
    line("contents", "Contents", CONTENTS_KEY),
];

/* `Ctrl+Cmd+S` is what macOS has meant by a sidebar since Mail. Elsewhere
 * there is no Command key — muda reads `Cmd` as the Windows key, and
 * `Ctrl+Win+S` is the system's, not ours. */
#[cfg(target_os = "macos")]
const CONTENTS_KEY: &str = "Ctrl+Cmd+S";
#[cfg(not(target_os = "macos"))]
const CONTENTS_KEY: &str = "CmdOrCtrl+Shift+C";

const GO: &[Line] = &[
    line("library", "Library", "CmdOrCtrl+1"),
    line("marks", "Marks", "CmdOrCtrl+2"),
    line("reading-log", "Reading Log", "CmdOrCtrl+3"),
    RULE,
    line("find", "Find", "CmdOrCtrl+F"),
    line("palette", "Palette", "CmdOrCtrl+K"),
];

/// Speaking is one item, because the interface knows whether it is speaking
/// and the shell does not. The studio is the other: it is where a book is
/// turned into an audiobook, and a reader looking for that looks in a menu.
const SPEECH: &[Line] = &[
    line("speech", "Start or Stop Speaking", "CmdOrCtrl+Shift+S"),
    line("audiobook", "Audiobook…", ""),
];

/// Answered here rather than by the interface: a reader looking for help wants
/// a page, and the shell can open one without waking the webview to ask.
const HELP: &[Line] = &[line("help-repository", "Rubric on GitHub", "")];

/// Where `help-repository` goes.
const REPOSITORY: &str = "https://github.com/mekkadev/Rubric";

/* Off a Mac there is no menu named after the program, so the two items it
 * would have held go where that platform keeps them: Settings at the foot of
 * File, above Exit, and About at the foot of Help. Appended to the same lists
 * the Mac uses rather than written out again, so a change to File is a change
 * to File everywhere. The ids are unchanged, so the interface answers them
 * exactly as before. */
#[cfg(not(target_os = "macos"))]
const FILE_TAIL: &[Line] = &[RULE, line("settings", "Settings…", "CmdOrCtrl+Comma")];

#[cfg(not(target_os = "macos"))]
const HELP_TAIL: &[Line] = &[RULE, line("about", "About Rubric", "")];

/// Every menu Rubric owns, so an id can be recognised on its way back.
const MENUS: &[&[Line]] = &[APP, FILE, VIEW, GO, SPEECH];

/* The two platforms disagree about where the application's own items live, and
 * each is emphatic about it. A Mac puts About, Settings and Quit in a menu
 * named after the program, before File. Windows has no such menu: About
 * belongs under Help, Settings and Exit under File, and Services and Hide do
 * not exist at all — muda accepts them and then does nothing, which is worse
 * than leaving them out, because a menu item that never responds reads as a
 * broken program rather than an absent feature. */

#[cfg(target_os = "macos")]
fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let rubric = fill(SubmenuBuilder::new(app, "Rubric"), app, APP)?
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .separator()
        .quit()
        .build()?;

    let file = submenu(app, "File", FILE)?;

    // Nothing here is ours: without these items the system shortcuts for
    // pasting an address into the import field do not reach the webview.
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let view = submenu(app, "View", VIEW)?;
    let go = submenu(app, "Go", GO)?;
    let speech = submenu(app, "Speech", SPEECH)?;

    /* Window and Help are the system's, not ours, and every Mac application
     * has them. Nothing here emits an event: the items below are the ones
     * macOS implements itself, and Full Screen belongs here rather than in
     * View because that is where a reader has looked for it since Lion. */
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .fullscreen()
        .separator()
        .close_window()
        .build()?;

    let help = fill(SubmenuBuilder::new(app, "Help"), app, HELP)?.build()?;

    MenuBuilder::new(app)
        .items(&[&rubric, &file, &edit, &view, &go, &speech, &window, &help])
        .build()
}

#[cfg(not(target_os = "macos"))]
fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    // File carries what the Mac keeps in its application menu, and ends the
    // way every Windows File menu ends.
    let file = fill(SubmenuBuilder::new(app, "File"), app, FILE)?;
    let file = fill(file, app, FILE_TAIL)?.separator().quit().build()?;

    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;

    let view = submenu(app, "View", VIEW)?;
    let go = submenu(app, "Go", GO)?;
    let speech = submenu(app, "Speech", SPEECH)?;

    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .fullscreen()
        .separator()
        .close_window()
        .build()?;

    let help = fill(SubmenuBuilder::new(app, "Help"), app, HELP)?;
    let help = fill(help, app, HELP_TAIL)?.build()?;

    MenuBuilder::new(app)
        .items(&[&file, &edit, &view, &go, &speech, &window, &help])
        .build()
}

fn submenu<R: Runtime>(
    app: &AppHandle<R>,
    title: &str,
    lines: &[Line],
) -> tauri::Result<Submenu<R>> {
    fill(SubmenuBuilder::new(app, title), app, lines)?.build()
}

fn fill<'m, R: Runtime>(
    mut builder: SubmenuBuilder<'m, R, AppHandle<R>>,
    app: &AppHandle<R>,
    lines: &[Line],
) -> tauri::Result<SubmenuBuilder<'m, R, AppHandle<R>>> {
    for line in lines {
        if line.id.is_empty() {
            builder = builder.separator();
            continue;
        }
        let mut item = MenuItemBuilder::with_id(line.id, line.text);
        if !line.key.is_empty() {
            item = item.accelerator(line.key);
        }
        builder = builder.item(&item.build(app)?);
    }
    Ok(builder)
}

/// Say what was chosen and stop. What it means is the interface's business.
fn announce<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let chosen = event.id().0.as_str();

    // The one item the shell answers by itself. A failure here is a browser
    // that would not open, which is nothing the reader can act on.
    if chosen == "help-repository" {
        use tauri_plugin_opener::OpenerExt as _;
        let _ = app.opener().open_url(REPOSITORY, None::<&str>);
        return;
    }

    if MENUS
        .iter()
        .any(|group| group.iter().any(|line| line.id == chosen))
    {
        let _ = app.emit(MENU_EVENT, chosen);
    }
}

/// Books handed to Rubric by the Finder: a double click, or Open With.
///
/// Each is imported in turn and announced by id. Importing a book the library
/// already holds is a no-op in the engine, so a reader who double-clicks one
/// they already have is taken to the copy they have.
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "android"))]
fn take_in(app: &AppHandle, urls: &[tauri::Url]) {
    let paths: Vec<PathBuf> = urls
        .iter()
        .filter_map(|url| url.to_file_path().ok())
        .collect();
    take_paths(app, paths);
}

/// The same books, arriving the way the rest of the world sends them: as
/// arguments. macOS delivers a double click as an event to a running
/// application; Windows and Linux start the program with the path on its
/// command line, and a file association that nothing reads is an association
/// that does nothing.
///
/// Anything that is not a file that exists is skipped without comment — the
/// list also holds the program's own name, and whatever flags it was given.
#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "android")))]
fn take_from_command_line(app: &AppHandle) {
    let paths: Vec<PathBuf> = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file())
        .collect();
    take_paths(app, paths);
}

/// Import each path in turn, telling the interface how each one went.
fn take_paths(app: &AppHandle, paths: Vec<PathBuf>) {
    use rubric_core::import::{self, Source};

    if paths.is_empty() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        for path in paths {
            let handle = app.clone();
            let added = tauri::async_runtime::spawn_blocking(move || {
                let engine = handle.state::<Engine>();
                let mut library = engine.library();
                // The sentence is made here, on the thread that has the error,
                // for the same reason every command makes it there.
                import::import(&mut library, Source::Path(path)).map_err(|error| error.to_string())
            })
            .await;
            match added {
                Ok(Ok(book)) => {
                    let _ = app.emit(OPENED_EVENT, book.id);
                }
                Ok(Err(message)) => {
                    let _ = app.emit(OPEN_FAILED_EVENT, message);
                }
                Err(_) => {}
            }
        }
    });
}

/// Watch a window for the two moments worth writing the geometry down at.
fn watch(app: &AppHandle, window: &WebviewWindow) {
    let handle = app.clone();
    window.on_window_event(move |event| match event {
        // Closing is the last chance to write, so it waits for the library if
        // an import is holding it.
        WindowEvent::CloseRequested { .. } => remember(&handle, Patience::Wait),
        // Losing focus is only an opportunity, taken if the library happens to
        // be free. Nothing here may make a window pause.
        WindowEvent::Focused(false) => remember(&handle, Patience::Skip),
        _ => {}
    });
}

/// The reader clicked the icon in the Dock with no window on screen.
///
/// Normally that means the window is only hidden. It can also mean there is no
/// window at all: closing the last one while a book is being read aloud keeps
/// the application running, and then this is the way back in. The window is
/// built again from the same configuration the first one came from, so it is
/// the same window in every respect the reader can see.
#[cfg(target_os = "macos")]
fn show_again(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.set_focus();
        return;
    }
    let Some(config) = app.config().app.windows.first().cloned() else {
        return;
    };
    let built = tauri::WebviewWindowBuilder::from_config(app, &config).and_then(|window| {
        let window = window.build()?;
        restore(app, &window);
        watch(app, &window);
        window.show()?;
        window.set_focus()?;
        Ok(())
    });
    if let Err(error) = built {
        eprintln!("{error}");
    }
}

/// Where the window was when the reader last left it.
///
/// Kept in the library's settings table under [`commands::WINDOW_KEY`], so the
/// application has one file and not two.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Geometry {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Geometry {
    fn is_usable(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|measure| measure.is_finite())
            && self.width >= MIN_WIDTH
            && self.height >= MIN_HEIGHT
    }
}

/// Whether remembering the window may wait for the library.
#[derive(Debug, Clone, Copy)]
enum Patience {
    /// Wait for the lock: this is the last chance to write.
    Wait,
    /// Take the lock if it is free, and otherwise let it go.
    Skip,
}

fn restore(app: &AppHandle, window: &WebviewWindow) {
    let Some(geometry) = stored_geometry(app) else {
        return;
    };
    let _ = window.set_size(LogicalSize::new(geometry.width, geometry.height));
    if on_screen(window, &geometry) {
        let _ = window.set_position(LogicalPosition::new(geometry.x, geometry.y));
    }
}

fn stored_geometry(app: &AppHandle) -> Option<Geometry> {
    let engine = app.try_state::<Engine>()?;
    let text = engine
        .library()
        .setting(commands::WINDOW_KEY)
        .ok()
        .flatten()?;
    serde_json::from_str::<Geometry>(&text)
        .ok()
        .filter(Geometry::is_usable)
}

fn remember(app: &AppHandle, patience: Patience) {
    let (Some(geometry), Some(engine)) = (current_geometry(app), app.try_state::<Engine>()) else {
        return;
    };
    let Ok(text) = serde_json::to_string(&geometry) else {
        return;
    };
    let library = match patience {
        Patience::Wait => Some(engine.library()),
        Patience::Skip => engine.try_library(),
    };
    if let Some(mut library) = library {
        let _ = library.set_setting(commands::WINDOW_KEY, &text);
    }
}

fn current_geometry(app: &AppHandle) -> Option<Geometry> {
    let window = app.get_webview_window("main")?;
    let scale = window.scale_factor().ok()?;
    let position = window.outer_position().ok()?.to_logical::<f64>(scale);
    let size = window.inner_size().ok()?.to_logical::<f64>(scale);
    let geometry = Geometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    geometry.is_usable().then_some(geometry)
}

/// A position is only restored if enough of the title bar would land on a
/// screen that still exists. Displays get unplugged.
fn on_screen(window: &WebviewWindow, geometry: &Geometry) -> bool {
    let Ok(monitors) = window.available_monitors() else {
        return false;
    };
    monitors.iter().any(|monitor| {
        let scale = monitor.scale_factor();
        let area = monitor.work_area();
        let left = f64::from(area.position.x) / scale;
        let top = f64::from(area.position.y) / scale;
        let right = left + f64::from(area.size.width) / scale;
        let bottom = top + f64::from(area.size.height) / scale;
        geometry.x + geometry.width > left + GRIP
            && geometry.x + GRIP < right
            && geometry.y + GRIP < bottom
            && geometry.y >= top - 1.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(x: f64, y: f64, width: f64, height: f64) -> Geometry {
        Geometry {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn a_saved_window_round_trips_through_the_settings_table() {
        let written = geometry(120.0, 64.0, 1100.0, 760.0);
        let text = serde_json::to_string(&written).expect("geometry serialise");
        let read: Geometry = serde_json::from_str(&text).expect("geometry parse");
        assert_eq!(read.x, 120.0);
        assert_eq!(read.y, 64.0);
        assert_eq!(read.width, 1100.0);
        assert_eq!(read.height, 760.0);
        assert!(read.is_usable());
    }

    #[test]
    fn a_window_smaller_than_the_page_is_not_restored() {
        assert!(!geometry(0.0, 0.0, 320.0, 760.0).is_usable());
        assert!(!geometry(0.0, 0.0, 1100.0, 200.0).is_usable());
        assert!(geometry(0.0, 0.0, MIN_WIDTH, MIN_HEIGHT).is_usable());
    }

    #[test]
    fn nonsense_in_the_setting_is_not_a_window() {
        assert!(!geometry(f64::NAN, 0.0, 1100.0, 760.0).is_usable());
        assert!(!geometry(0.0, f64::INFINITY, 1100.0, 760.0).is_usable());
        assert!(serde_json::from_str::<Geometry>("{\"x\":1}").is_err());
        assert!(serde_json::from_str::<Geometry>("not json").is_err());
    }

    /// The id is the whole message. Two items sharing one would make the
    /// interface do the wrong thing, and neither the compiler nor the menu
    /// would say so.
    #[test]
    fn no_two_menu_items_carry_the_same_id() {
        let mut seen = std::collections::HashSet::new();
        // HELP is not in MENUS — it is answered by the shell and must not be
        // emitted — but its id shares the same space, and `announce` reads it
        // first, so a collision there would quietly swallow another item.
        for line in MENUS.iter().chain(&[HELP]).flat_map(|menu| menu.iter()) {
            if line.id.is_empty() {
                assert!(line.text.is_empty() && line.key.is_empty(), "a rule speaks");
                continue;
            }
            assert!(!line.text.is_empty(), "{} has no words on it", line.id);
            assert!(seen.insert(line.id), "{} appears twice", line.id);
        }
    }

    /// The spread and the contents are decisions about how the book is set
    /// out, so they are in View; and Contents is in one menu only, because an
    /// id is the whole message and the same message may be sent from one place
    /// or it is two items pretending to be one.
    #[test]
    fn the_view_menu_carries_the_spread_and_the_contents() {
        let in_view = |wanted: &str| VIEW.iter().any(|line| line.id == wanted);
        assert!(in_view("spread"), "the spread cannot be turned on");
        assert!(in_view("contents"), "the contents cannot be put away");
        assert!(
            !GO.iter().any(|line| line.id == "contents"),
            "Contents is still in Go as well"
        );
    }

    /// Every stock the interface offers has to be reachable from the menu, or
    /// the two lists have drifted apart.
    #[test]
    fn the_view_menu_offers_all_nine_stocks() {
        let stocks: Vec<&str> = VIEW
            .iter()
            .filter_map(|line| line.id.strip_prefix("stock:"))
            .collect();
        assert_eq!(
            stocks,
            [
                "auto",
                "paper",
                "linen",
                "newsprint",
                "sepia",
                "dusk",
                "slate",
                "night",
                "ink"
            ]
        );
    }
}
