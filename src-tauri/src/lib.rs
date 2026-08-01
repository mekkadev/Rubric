//! The desktop shell: a window, a menu, and the library file.
//!
//! It holds no reading logic. Every command in [`commands`] is a wrapper over
//! rubric-core, and every menu selection leaves here as an event for the
//! interface to act on — the shell never decides what a menu item means.
//!
//! The events, all emitted to every window:
//!
//! | event | payload | menu item |
//! | --- | --- | --- |
//! | `menu:colophon` | none | Rubric ▸ Colophon |
//! | `menu:add-book` | none | File ▸ Add Book |
//! | `menu:add-from-address` | none | File ▸ Add from Address |
//! | `menu:remove` | none | File ▸ Remove |
//! | `menu:stock` | `"paper"` \| `"dusk"` \| `"night"` | View ▸ the three stocks |
//! | `menu:text-size` | `1` or `-1`, a step | View ▸ Larger / Smaller Text |
//! | `menu:library` | none | Go ▸ Library |
//! | `menu:quotations` | none | Go ▸ Quotations |
//! | `menu:find` | none | Go ▸ Find in Book |
//! | `menu:palette` | none | Go ▸ Command Palette |

mod commands;

use commands::Engine;
use rubric_core::store::Library;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tauri::menu::{Menu, MenuBuilder, MenuEvent, MenuItem, MenuItemBuilder, SubmenuBuilder};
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
            commands::set_progress,
            commands::highlights,
            commands::add_highlight,
            commands::set_note,
            commands::remove_highlight,
            commands::search,
            commands::settings,
            commands::set_settings,
        ])
        .setup(|app| {
            let dir = rubric_dir(app.handle())?;
            std::fs::create_dir_all(&dir)?;
            app.manage(Engine::new(Library::open(&dir.join("library.sqlite"))?));

            if let Some(window) = app.get_webview_window("main") {
                restore(&window, &dir);
                let handle = app.handle().clone();
                window.on_window_event(move |event| {
                    if matches!(
                        event,
                        WindowEvent::CloseRequested { .. } | WindowEvent::Focused(false)
                    ) {
                        remember(&handle);
                    }
                });
                // Configured hidden so the restored geometry is in place before
                // the window is ever drawn.
                window.show()?;
            }
            Ok(())
        })
        .build(tauri::generate_context!());

    match app {
        Ok(app) => app.run(|handle, event| {
            if matches!(event, RunEvent::ExitRequested { .. } | RunEvent::Exit) {
                remember(handle);
            }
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

fn menu<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<Menu<R>> {
    let colophon = item(app, "colophon", "Colophon", "CmdOrCtrl+Comma")?;
    let add_book = item(app, "add-book", "Add Book…", "CmdOrCtrl+O")?;
    let add_address = item(app, "add-from-address", "Add from Address…", "CmdOrCtrl+L")?;
    // Cmd and the key the plus sign sits on, which is what Cmd-plus has always
    // meant on a Mac keyboard.
    let larger = item(app, "text:larger", "Larger Text", "CmdOrCtrl+Equal")?;
    let smaller = item(app, "text:smaller", "Smaller Text", "CmdOrCtrl+Minus")?;
    let library = item(app, "library", "Library", "CmdOrCtrl+1")?;
    let quotations = item(app, "quotations", "Quotations", "CmdOrCtrl+2")?;
    let find = item(app, "find", "Find in Book", "CmdOrCtrl+F")?;
    let palette = item(app, "palette", "Command Palette", "CmdOrCtrl+K")?;

    let rubric = SubmenuBuilder::new(app, "Rubric")
        .about(None)
        .separator()
        .item(&colophon)
        .separator()
        .quit()
        .build()?;

    let file = SubmenuBuilder::new(app, "File")
        .item(&add_book)
        .item(&add_address)
        .separator()
        .text("remove", "Remove")
        .build()?;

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

    let view = SubmenuBuilder::new(app, "View")
        .text("stock:paper", "Paper")
        .text("stock:dusk", "Dusk")
        .text("stock:night", "Night")
        .separator()
        .item(&larger)
        .item(&smaller)
        .build()?;

    let go = SubmenuBuilder::new(app, "Go")
        .item(&library)
        .item(&quotations)
        .separator()
        .item(&find)
        .item(&palette)
        .build()?;

    MenuBuilder::new(app)
        .items(&[&rubric, &file, &edit, &view, &go])
        .build()
}

fn item<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
    text: &str,
    accelerator: &str,
) -> tauri::Result<MenuItem<R>> {
    MenuItemBuilder::with_id(id, text)
        .accelerator(accelerator)
        .build(app)
}

/// Say what was chosen and stop. What it means is the interface's business.
fn announce<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let _ = match event.id().0.as_str() {
        "colophon" => app.emit("menu:colophon", ()),
        "add-book" => app.emit("menu:add-book", ()),
        "add-from-address" => app.emit("menu:add-from-address", ()),
        "remove" => app.emit("menu:remove", ()),
        "stock:paper" => app.emit("menu:stock", "paper"),
        "stock:dusk" => app.emit("menu:stock", "dusk"),
        "stock:night" => app.emit("menu:stock", "night"),
        "text:larger" => app.emit("menu:text-size", 1i32),
        "text:smaller" => app.emit("menu:text-size", -1i32),
        "library" => app.emit("menu:library", ()),
        "quotations" => app.emit("menu:quotations", ()),
        "find" => app.emit("menu:find", ()),
        "palette" => app.emit("menu:palette", ()),
        _ => Ok(()),
    };
}

/// Where the window was when the reader last left it.
///
/// Kept in its own file beside the library rather than inside it: where a
/// window sits is not part of anyone's library, and writing it must never wait
/// on an import that holds the library lock.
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

fn geometry_file(dir: &Path) -> PathBuf {
    dir.join("window.json")
}

fn restore(window: &WebviewWindow, dir: &Path) {
    let Some(geometry) = std::fs::read_to_string(geometry_file(dir))
        .ok()
        .and_then(|text| serde_json::from_str::<Geometry>(&text).ok())
        .filter(Geometry::is_usable)
    else {
        return;
    };
    let _ = window.set_size(LogicalSize::new(geometry.width, geometry.height));
    if on_screen(window, &geometry) {
        let _ = window.set_position(LogicalPosition::new(geometry.x, geometry.y));
    }
}

fn remember(app: &AppHandle) {
    let (Some(window), Ok(dir)) = (app.get_webview_window("main"), rubric_dir(app)) else {
        return;
    };
    let Ok(scale) = window.scale_factor() else {
        return;
    };
    let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size()) else {
        return;
    };
    let position = position.to_logical::<f64>(scale);
    let size = size.to_logical::<f64>(scale);
    let geometry = Geometry {
        x: position.x,
        y: position.y,
        width: size.width,
        height: size.height,
    };
    if !geometry.is_usable() {
        return;
    }
    if let Ok(text) = serde_json::to_string(&geometry) {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(geometry_file(&dir), text);
    }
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
    fn a_saved_window_round_trips_through_its_file() {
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
    fn nonsense_in_the_file_is_not_a_window() {
        assert!(!geometry(f64::NAN, 0.0, 1100.0, 760.0).is_usable());
        assert!(!geometry(0.0, f64::INFINITY, 1100.0, 760.0).is_usable());
        assert!(serde_json::from_str::<Geometry>("{\"x\":1}").is_err());
        assert!(serde_json::from_str::<Geometry>("not json").is_err());
    }
}
