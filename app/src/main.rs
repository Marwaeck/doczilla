#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod files;
mod update;

use doczilla_core::scan::Reach;
use doczilla_core::{extract, native, Engine};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};
use tauri_plugin_opener::OpenerExt;

type Core<'a> = State<'a, Arc<Engine>>;

/// Führt Arbeit außerhalb des Oberflächen-Threads aus.
async fn background<T: Send + 'static>(work: impl FnOnce() -> doczilla_core::Result<T> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())?.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn api(core: Core<'_>, command: String, args: Value) -> Result<Value, String> {
    // Diese Befehle erhalten Pfade und laufen nur über die Dialoge unten.
    if ["backup", "export", "source_add"].contains(&command.as_str()) {
        return Err("Dieser Befehl braucht einen Dialog.".into());
    }
    let core = core.inner().clone();
    background(move || core.call(&command, &args)).await
}

/// Ordner auswählen und als Speicherort aufnehmen.
#[tauri::command]
async fn add_source(app: AppHandle, core: Core<'_>) -> Result<bool, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(paths) = app.dialog().file().set_title("Speicherort hinzufügen").blocking_pick_folders() else { return Ok(false) };
        for path in paths {
            core.add_source(&path.into_path()?.to_string_lossy())?;
        }
        Ok(true)
    }).await
}

/// Ordner für die zentrale Ablage auswählen.
#[tauri::command]
async fn choose_archive(app: AppHandle, core: Core<'_>) -> Result<bool, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(path) = app.dialog().file().set_title("Ordner für die zentrale Ablage").blocking_pick_folder() else { return Ok(false) };
        core.call("filing_setup", &json!({"path": path.into_path()?}))?;
        Ok(true)
    }).await
}

/// Vorschläge für den ersten Start.
#[tauri::command]
fn suggested_sources(app: AppHandle) -> Vec<Value> {
    let paths = app.path();
    [("Dokumente", paths.document_dir()), ("Schreibtisch", paths.desktop_dir()), ("Downloads", paths.download_dir())].into_iter()
        .filter_map(|(name, path)| Some(json!({"name": name, "path": path.ok()?})))
        .collect()
}

#[tauri::command]
async fn add_suggested(app: AppHandle, core: Core<'_>, names: Vec<String>) -> Result<(), String> {
    let core = core.inner().clone();
    background(move || {
        for entry in suggested_sources(app) {
            if names.iter().any(|name| entry["name"] == name.as_str()) {
                core.add_source(entry["path"].as_str().unwrap_or_default())?;
            }
        }
        Ok(())
    }).await
}

#[tauri::command]
async fn open_file(app: AppHandle, core: Core<'_>, id: i64, reveal: bool) -> Result<(), String> {
    let path = core.path_of(id).map_err(|e| e.to_string())?;
    if reveal {
        app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
    } else {
        app.opener().open_path(path.to_string_lossy(), None::<&str>).map_err(|e| e.to_string())
    }
}

/// Öffnet Links aus Dokumenten und E-Mails im Browser, nach Rückfrage mit dem echten Ziel.
#[tauri::command]
async fn open_link(app: AppHandle, url: String) -> Result<(), String> {
    if !["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme)) {
        return Err("Dieser Link kann nicht geöffnet werden.".into());
    }
    background(move || {
        let ok = app.dialog().message(url.clone()).title("Link im Browser öffnen?")
            .buttons(MessageDialogButtons::OkCancelCustom("Öffnen".into(), "Abbrechen".into())).blocking_show();
        if ok { app.opener().open_url(url, None::<&str>)?; }
        Ok(())
    }).await
}

#[tauri::command]
async fn save_attachment(app: AppHandle, core: Core<'_>, id: i64, index: usize) -> Result<Option<String>, String> {
    let core = core.inner().clone();
    background(move || {
        let (name, data) = core.attachment(id, index)?;
        let Some(target) = app.dialog().file().set_title("Anhang sichern").set_file_name(name).blocking_save_file() else { return Ok(None) };
        let target = target.into_path()?;
        std::fs::write(&target, data)?;
        Ok(Some(target.to_string_lossy().into_owned()))
    }).await
}

/// what: "backup" oder "export"
#[tauri::command]
async fn save_as(app: AppHandle, core: Core<'_>, what: String) -> Result<Option<String>, String> {
    let (title, name) = match what.as_str() {
        "backup" => ("Datenbank sichern", "DocZilla-Sicherung.sqlite"),
        "export" => ("Liste exportieren", "DocZilla-Liste.csv"),
        _ => return Err("Unbekannte Ausgabe".into()),
    };
    let core = core.inner().clone();
    background(move || {
        let Some(target) = app.dialog().file().set_title(title).set_file_name(name).blocking_save_file() else { return Ok(None) };
        let target = target.into_path()?;
        // VACUUM INTO verlangt eine neue Datei. Das Ersetzen hat der Dialog schon bestätigt.
        if what == "backup" && target.exists() { std::fs::remove_file(&target)?; }
        core.call(&what, &json!({"path": target}))?;
        Ok(Some(target.to_string_lossy().into_owned()))
    }).await
}

/// Einziger Weg, ein Original zu verschieben: Zielordner wählen, dann ausdrücklich bestätigen.
#[tauri::command]
async fn move_original(app: AppHandle, core: Core<'_>, id: i64) -> Result<Option<String>, String> {
    let core = core.inner().clone();
    background(move || {
        let from = core.path_of(id)?;
        let Some(directory) = app.dialog().file().set_title("Original verschieben nach").blocking_pick_folder() else { return Ok(None) };
        let directory: PathBuf = directory.into_path()?;
        let reach = core.reach(&directory)?;
        let note = match reach {
            Reach::Visible => "",
            Reach::Outside => "\n\nDer Zielordner gehört nicht zu deinen Speicherorten. Ohne ihn verschwindet die Datei aus DocZilla. Auf der Festplatte bleibt sie erhalten.",
            Reach::Skipped => "\n\nDocZilla liest diesen Zielordner nicht ein. Die Datei verschwindet deshalb aus DocZilla. Auf der Festplatte bleibt sie erhalten.",
        };
        let text = format!("Die Datei wird auf der Festplatte wirklich verschoben.\n\nVon: {}\nNach: {}{note}", from.display(), directory.display());
        const ADOPT: &str = "Verschieben und Ordner aufnehmen";
        const MOVE: &str = "Nur verschieben";
        let buttons = if reach == Reach::Outside {
            MessageDialogButtons::YesNoCancelCustom(ADOPT.into(), MOVE.into(), "Abbrechen".into())
        } else {
            MessageDialogButtons::OkCancelCustom("Original verschieben".into(), "Abbrechen".into())
        };
        let answer = app.dialog().message(text).title("Originaldatei verschieben?").kind(MessageDialogKind::Warning).buttons(buttons).blocking_show_with_result();
        let adopt = match answer {
            MessageDialogResult::Custom(choice) if choice == ADOPT => true,
            MessageDialogResult::Custom(choice) if choice == MOVE || choice == "Original verschieben" => false,
            MessageDialogResult::Yes => true,
            MessageDialogResult::No | MessageDialogResult::Ok => false,
            _ => return Ok(None),
        };
        Ok(Some(core.move_original(id, &directory, adopt)?.to_string_lossy().into_owned()))
    }).await
}

fn update_dir(core: &Engine) -> Option<PathBuf> {
    core.setting("update_dir").and_then(|dir| dir.as_str().map(PathBuf::from)).or(update::DEFAULT_DIR.map(PathBuf::from))
}

/// Aktuelle Version, Update-Ordner und die neuere Fassung, falls es eine gibt.
#[tauri::command]
async fn update_check(app: AppHandle, core: Core<'_>) -> Result<Value, String> {
    let (core, version) = (core.inner().clone(), app.package_info().version.to_string());
    background(move || {
        let dir = update_dir(&core);
        let found = match &dir { Some(dir) => update::find(dir, &version)?, None => None };
        Ok(json!({"version": version, "dir": dir, "update": found, "installable": update::bundle().is_some()}))
    }).await
}

/// Installiert die gezeigte Version und startet neu. Vorher entsteht eine Sicherung der Datenbank.
#[tauri::command]
async fn update_install(app: AppHandle, core: Core<'_>, version: String) -> Result<(), String> {
    let (core, current) = (core.inner().clone(), app.package_info().version.to_string());
    let engine = core.clone();
    background(move || {
        let dir = update_dir(&core).ok_or_else(|| doczilla_core::anyhow!("Es ist kein Update-Ordner festgelegt."))?;
        let bundle = update::bundle().ok_or_else(|| doczilla_core::anyhow!("Updates gehen nur, wenn DocZilla als App gestartet wurde."))?;
        let found = update::find(&dir, &current)?.filter(|found| found.version == version)
            .ok_or_else(|| doczilla_core::anyhow!("Diese Version liegt nicht mehr bereit. Bitte suche noch einmal nach Updates."))?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
        core.snapshot_db(&core.dir.join("sicherungen").join(format!("vor-update-{version}-{stamp}.sqlite")))?;
        update::install(&dir, &found, &bundle, &core.dir.join("vorige-version/DocZilla.app"))
    }).await?;
    engine.stop();
    app.restart();
}

#[tauri::command]
async fn choose_update_dir(app: AppHandle, core: Core<'_>) -> Result<bool, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(path) = app.dialog().file().set_title("Ordner mit neuen DocZilla-Versionen").blocking_pick_folder() else { return Ok(false) };
        core.call("setting", &json!({"key": "update_dir", "value": path.into_path()?}))?;
        Ok(true)
    }).await
}

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, keys: Option<&str>| MenuItem::with_id(app, id, text, true, keys);
    let line = || PredefinedMenuItem::separator(app);
    Menu::with_items(app, &[
        &Submenu::with_items(app, "DocZilla", true, &[
            &PredefinedMenuItem::about(app, Some("Über DocZilla"), Some(AboutMetadata::default()))?, &item("update", "Nach Updates suchen …", None)?, &line()?,
            &item("settings", "Einstellungen …", Some("CmdOrCtrl+,"))?, &line()?,
            &PredefinedMenuItem::hide(app, Some("DocZilla ausblenden"))?, &PredefinedMenuItem::hide_others(app, Some("Andere ausblenden"))?, &line()?,
            &PredefinedMenuItem::quit(app, Some("DocZilla beenden"))?,
        ])?,
        &Submenu::with_items(app, "Ablage", true, &[
            &item("add_source", "Speicherort hinzufügen …", Some("CmdOrCtrl+O"))?, &item("scan", "Neu einlesen", Some("CmdOrCtrl+R"))?, &line()?,
            &item("new_folder", "Neuer Ordner", Some("CmdOrCtrl+N"))?, &item("new_rule", "Neue Regel", Some("CmdOrCtrl+Shift+N"))?, &line()?,
            &item("export", "Liste exportieren …", None)?, &item("validate", "Datenbank prüfen", None)?, &line()?,
            &item("close_tab", "Tab schließen", Some("CmdOrCtrl+W"))?,
        ])?,
        &Submenu::with_items(app, "Bearbeiten", true, &[
            &item("undo", "Rückgängig", Some("CmdOrCtrl+Z"))?, &line()?,
            &PredefinedMenuItem::cut(app, Some("Ausschneiden"))?, &PredefinedMenuItem::copy(app, Some("Kopieren"))?,
            &PredefinedMenuItem::paste(app, Some("Einsetzen"))?, &item("select_all", "Alles auswählen", Some("CmdOrCtrl+A"))?, &line()?,
            &item("find", "Suchen", Some("CmdOrCtrl+Shift+F"))?, &item("find_in", "Im Dokument suchen", Some("CmdOrCtrl+F"))?,
        ])?,
        &Submenu::with_items(app, "Darstellung", true, &[
            &item("palette", "Befehlspalette …", Some("CmdOrCtrl+Shift+P"))?, &item("quick_open", "Datei öffnen …", Some("CmdOrCtrl+P"))?, &line()?,
            &item("sidebar", "Seitenleiste", Some("CmdOrCtrl+B"))?, &item("inspector", "Eigenschaften", Some("CmdOrCtrl+I"))?,
            &item("panel", "Unterer Bereich", Some("CmdOrCtrl+J"))?, &item("split", "Ansicht teilen", Some("CmdOrCtrl+Alt+S"))?, &line()?,
            &item("focus_mode", "Nur Dokument zeigen", Some("CmdOrCtrl+Shift+D"))?, &PredefinedMenuItem::fullscreen(app, Some("Vollbild"))?,
        ])?,
        &Submenu::with_items(app, "Fenster", true, &[
            &PredefinedMenuItem::minimize(app, Some("Im Dock ablegen"))?, &PredefinedMenuItem::maximize(app, Some("Zoomen"))?,
        ])?,
    ])
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    // Hilfsprozess: liest genau ein PDF und endet. Stürzt er ab, läuft die App weiter.
    if args.get(1).is_some_and(|a| a == "--extract-pdf") {
        match args.get(2).and_then(|path| extract::pdf_text(Path::new(path))) {
            Some(text) => { use std::io::Write; let _ = std::io::stdout().write_all(text.as_bytes()); }
            None => std::process::exit(1),
        }
        return;
    }
    if args.get(1).is_some_and(|a| a == "--ocr") {
        if let Some(text) = args.get(2).and_then(|path| doczilla_ocr::recognize(Path::new(path))) { print!("{text}"); }
        return;
    }
    // "--data ORDNER" startet mit eigener Datenbank, z. B. zum Ausprobieren.
    let data = args.iter().position(|a| a == "--data").and_then(|i| args.get(i + 1)).map(PathBuf::from);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .menu(menu)
        .on_menu_event(|app, event| { let _ = app.emit("menu", event.id().as_ref()); })
        .register_asynchronous_uri_scheme_protocol("doc", |context, request, responder| {
            let core = context.app_handle().try_state::<Arc<Engine>>().map(|core| core.inner().clone());
            std::thread::spawn(move || responder.respond(files::serve(core.as_deref(), &request)));
        })
        .invoke_handler(tauri::generate_handler![api, add_source, suggested_sources, add_suggested, open_file, open_link, save_attachment, save_as, move_original, choose_archive, update_check, update_install, choose_update_dir])
        .setup(move |app| {
            let handle = app.handle().clone();
            let dir = match data.clone() { Some(dir) => dir, None => app.path().app_data_dir()? };
            let helper = std::env::current_exe().ok();
            let ocr = helper.clone().filter(|_| doczilla_ocr::AVAILABLE).map(|helper| Box::new(move |path: &Path| {
                let mut command = std::process::Command::new(&helper);
                command.arg("--ocr").arg(path);
                native::run(&mut command, Duration::from_secs(300)).map(|data| String::from_utf8_lossy(&data).into_owned())
            }) as extract::Ocr);
            let core = Engine::open(&dir, helper, ocr, Box::new(move |event, value| { let _ = handle.emit(event, value); }))
                .map_err(|error| format!("{error:#}"))?;
            app.manage(core.clone());
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("DocZilla").inner_size(1480.0, 920.0).min_inner_size(900.0, 560.0)
                // Ziehen und Ablegen innerhalb der Oberfläche
                .disable_drag_drop_handler();
            #[cfg(target_os = "macos")]
            let window = window.title_bar_style(tauri::TitleBarStyle::Overlay).hidden_title(true);
            #[cfg(debug_assertions)]
            let window = match std::env::var("DOCZILLA_DRIVE") {
                Ok(script) => window.initialization_script(std::fs::read_to_string(script)?),
                Err(_) => window,
            };
            window.build()?;
            core.start();
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("DocZilla konnte nicht starten");
}
