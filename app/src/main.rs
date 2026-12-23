#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod remind;
mod update;

use doczilla_core::engine::binder::PdfPart;
use doczilla_core::pages::Page;
use doczilla_core::scan::Reach;
use doczilla_core::{extract, native, Engine};
use doczilla_iphone::{files, Phone, Setup};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{AboutMetadata, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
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

/// Mitteilungen gibt es nur in der fertigen App.
struct Reminders(bool);

#[tauri::command]
async fn remind_status(on: State<'_, Reminders>) -> Result<&'static str, String> {
    if !on.0 { return Ok("fehlt"); }
    background(|| Ok(remind::status())).await
}

/// Zeigt eine Mitteilung zur Probe und fragt vorher, falls nötig, nach Erlaubnis.
#[tauri::command]
async fn remind_test(on: State<'_, Reminders>) -> Result<bool, String> {
    if !on.0 { return Ok(false); }
    background(|| { let ok = remind::ask(); if ok { remind::test(); } Ok(ok) }).await
}

#[tauri::command]
fn open_notification_settings(app: AppHandle) -> Result<(), String> {
    app.opener().open_url("x-apple.systempreferences:com.apple.preference.notifications", None::<&str>).map_err(|e| e.to_string())
}

/// Datei, deren Mitteilung angeklickt wurde
#[tauri::command]
fn clicked_reminder() -> Option<i64> { remind::CLICKED.lock().unwrap().take() }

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
        let across = if core.crosses(&from, &directory) { "\n\nDer Zielordner liegt auf einem anderen Laufwerk. DocZilla kopiert die Datei dorthin, prüft die Kopie und legt das Original dann in den Papierkorb." } else { "" };
        let text = format!("Die Datei wird auf der Festplatte wirklich verschoben.\n\nVon: {}\nNach: {}{note}", from.display(), directory.display()) + across;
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

/// GitHub als Quelle, sofern eingebaut und nicht abgeschaltet
fn update_repo(core: &Engine) -> Option<&'static str> {
    update::REPO.filter(|repo| !repo.is_empty() && core.setting("update_github") != Some(json!(false)))
}

/// Sucht im Ordner und auf GitHub. Liefert die höchste neuere Fassung, ihren Ordner und was bei GitHub schiefging.
fn look_for_update(core: &Engine, current: &str) -> doczilla_core::Result<(Option<(update::Update, bool)>, PathBuf, Option<String>)> {
    let cache = core.dir.join("update-github");
    let folder = match update_dir(core) { Some(dir) => update::find(&dir, current)?, None => None };
    let github = update_repo(core).map(|repo| update::fetch(repo, update::MANIFEST, &cache, Duration::from_secs(40)).and_then(|_| update::find(&cache, current)));
    let (github, error) = match github { Some(Err(error)) => (None, Some(format!("{error:#}"))), Some(Ok(found)) => (found, None), None => (None, None) };
    Ok((update::newer(folder, github), cache, error))
}

/// Aktuelle Version, Quellen und die neuere Fassung, falls es eine gibt.
#[tauri::command]
async fn update_check(app: AppHandle, core: Core<'_>) -> Result<Value, String> {
    let (core, version) = (core.inner().clone(), app.package_info().version.to_string());
    background(move || {
        let (found, _, error) = look_for_update(&core, &version)?;
        let from_github = found.as_ref().is_some_and(|(_, github)| *github);
        Ok(json!({"version": version, "dir": update_dir(&core), "repo": update::REPO.filter(|repo| !repo.is_empty()), "github": from_github, "github_error": error,
            "update": found.map(|(update, _)| update), "installable": update::bundle().is_some()}))
    }).await
}

/// Installiert die gezeigte Version und startet neu. Vorher entsteht eine Sicherung der Datenbank.
#[tauri::command]
async fn update_install(app: AppHandle, core: Core<'_>, version: String) -> Result<(), String> {
    let (core, current) = (core.inner().clone(), app.package_info().version.to_string());
    let engine = core.clone();
    background(move || {
        let bundle = update::bundle().ok_or_else(|| doczilla_core::anyhow!("Updates gehen nur, wenn DocZilla als App gestartet wurde."))?;
        let (found, cache, _) = look_for_update(&core, &current)?;
        let (found, github) = found.filter(|(found, _)| found.version == version)
            .ok_or_else(|| doczilla_core::anyhow!("Diese Version liegt nicht mehr bereit. Bitte suche noch einmal nach Updates."))?;
        let dir = if github {
            update::fetch(update_repo(&core).unwrap_or_default(), &found.file, &cache, Duration::from_secs(900))?;
            cache.clone()
        } else { update_dir(&core).unwrap_or_default() };
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
        core.snapshot_db(&core.dir.join("sicherungen").join(format!("vor-update-{version}-{stamp}.sqlite")))?;
        let done = update::install(&dir, &found, &bundle, &core.dir.join("vorige-version/DocZilla.app"));
        let _ = std::fs::remove_dir_all(&cache);
        done
    }).await?;
    engine.stop();
    app.restart();
}

/// Öffnet die Systemeinstellungen beim Festplattenvollzugriff, den macOS für das Postfach verlangt.
#[tauri::command]
fn open_disk_access(app: AppHandle) -> Result<(), String> {
    app.opener().open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles", None::<&str>).map_err(|e| e.to_string())
}

/// Belege eines Jahres als ZIP sichern. Das Ziel bestimmt der Dialog.
#[tauri::command]
async fn tax_export(app: AppHandle, core: Core<'_>, year: i32, ids: Vec<i64>) -> Result<Option<Value>, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(target) = app.dialog().file().set_title("Belege sichern").set_file_name(format!("Belege {year}.zip")).blocking_save_file() else { return Ok(None) };
        core.tax_export(&target.into_path()?, year, &ids).map(Some)
    }).await
}

/// Übersicht eines Steuerjahrs als PDF sichern
#[tauri::command]
async fn tax_pdf(app: AppHandle, core: Core<'_>, year: i32, ids: Vec<i64>) -> Result<Option<Value>, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(target) = app.dialog().file().set_title("Steuerübersicht sichern").set_file_name(format!("Steuerübersicht {year}.pdf")).blocking_save_file() else { return Ok(None) };
        core.tax_pdf(&target.into_path()?, year, &ids).map(Some)
    }).await
}

/// Seiten zu neuen PDFs zusammenstellen. Bei mehreren Teilen bestimmt der Dialog den Ordner. Vorhandenes wird nie überschrieben.
#[tauri::command]
async fn pdf_save(app: AppHandle, core: Core<'_>, sources: Vec<PdfPart>, parts: Vec<Vec<Page>>, name: String) -> Result<Option<Value>, String> {
    let core = core.inner().clone();
    background(move || {
        let name: String = name.chars().map(|c| if "/\\:".contains(c) || c.is_control() { '-' } else { c }).take(120).collect();
        let name = name.trim_start_matches('.').trim_end_matches(".pdf").to_string();
        let mut dialog = app.dialog().file();
        if let Some(home) = core.pdf_home(&sources) { dialog = dialog.set_directory(home); }
        let targets: Vec<PathBuf> = if parts.len() > 1 {
            let Some(folder) = dialog.set_title("Ordner für die neuen PDFs").blocking_pick_folder() else { return Ok(None) };
            let folder = folder.into_path()?;
            (1..=parts.len()).map(|number| folder.join(format!("{name} Teil {number}.pdf"))).collect()
        } else {
            let Some(target) = dialog.set_title("Neues PDF sichern").set_file_name(format!("{name}.pdf")).add_filter("PDF", &["pdf"]).blocking_save_file() else { return Ok(None) };
            let target = target.into_path()?;
            let ends = target.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
            vec![if ends { target } else { PathBuf::from(format!("{}.pdf", target.display())) }]
        };
        core.pdf_build(&sources, &parts, &targets).map(Some)
    }).await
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

/// Name dieses Macs im Heimnetz, zum Beispiel macbook.local
fn network_name() -> Option<String> {
    let mut command = if cfg!(target_os = "macos") { let mut c = std::process::Command::new("/usr/sbin/scutil"); c.args(["--get", "LocalHostName"]); c } else { std::process::Command::new("hostname") };
    let name = String::from_utf8(native::run(&mut command, Duration::from_secs(5))?).ok()?;
    Some(name.trim()).filter(|name| !name.is_empty()).map(|name| format!("{name}.local"))
}

fn phone_setup(app: &AppHandle, core: &Arc<Engine>, helper: Option<PathBuf>, trial: bool) -> Setup {
    let (assets, temp) = (app.clone(), core.dir.join("iphone"));
    // Beim Ausprobieren mit eigener Datenbank bleibt auch der Eingang dort.
    let inbox = match app.path().home_dir() { Ok(home) if !trial => home.join("DocZilla-Eingang"), _ => core.dir.with_file_name("DocZilla-Eingang") };
    Setup {
        dir: core.dir.join("iphone"), host: Box::new(network_name), port: if trial { doczilla_iphone::PORT + 1 } else { doczilla_iphone::PORT }, inbox,
        assets: Box::new(move |path| assets.asset_resolver().get(path.to_string()).map(|asset| asset.bytes)),
        corners: helper.filter(|_| doczilla_ocr::AVAILABLE).map(|helper| Box::new(move |photo: &[u8]| {
            static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let path = temp.join(format!("foto-{}.jpg", NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
            std::fs::write(&path, photo).ok()?;
            let mut command = std::process::Command::new(&helper);
            command.arg("--corners").arg(&path);
            let found = native::run(&mut command, Duration::from_secs(8));
            let _ = std::fs::remove_file(&path);
            serde_json::from_slice(&found?).ok()
        }) as doczilla_iphone::Corners),
    }
}

type Mobile<'a> = State<'a, Arc<Phone>>;

#[tauri::command]
async fn phone_status(phone: Mobile<'_>) -> Result<Value, String> {
    let phone = phone.inner().clone();
    background(move || Ok(phone.status())).await
}

/// Öffnet oder schließt den Zugang fürs iPhone und merkt sich das für den nächsten Start.
#[tauri::command]
async fn phone_on(phone: Mobile<'_>, core: Core<'_>, on: bool) -> Result<(), String> {
    let (phone, core) = (phone.inner().clone(), core.inner().clone());
    background(move || {
        if on { core.open_inbox(&phone.inbox())?; phone.start()?; } else { phone.stop(); }
        core.call("setting", &json!({"key": "iphone", "value": on}))?;
        Ok(())
    }).await
}

#[tauri::command]
async fn phone_pair(phone: Mobile<'_>) -> Result<Value, String> {
    let phone = phone.inner().clone();
    background(move || phone.pair()).await
}

#[tauri::command]
fn phone_pair_end(phone: Mobile<'_>) { phone.end_pairing(); }

#[tauri::command]
async fn phone_remove(phone: Mobile<'_>, id: i64) -> Result<(), String> {
    let phone = phone.inner().clone();
    background(move || phone.remove(id)).await
}

#[tauri::command]
async fn phone_renew(phone: Mobile<'_>) -> Result<(), String> {
    let phone = phone.inner().clone();
    background(move || phone.renew()).await
}

/// Reicht das Profil mit dem Zertifikat weiter: per AirDrop oder, falls das nicht geht, über den Finder.
#[tauri::command]
async fn phone_profile(app: AppHandle, phone: Mobile<'_>, airdrop: bool) -> Result<(), String> {
    let phone = phone.inner().clone();
    let path = background(move || phone.profile()).await?;
    #[cfg(target_os = "macos")]
    if airdrop {
        let (send, sent) = std::sync::mpsc::channel();
        let file = path.clone();
        app.run_on_main_thread(move || { let _ = send.send(share(&file)); }).map_err(|e| e.to_string())?;
        if background(move || Ok(sent.recv_timeout(Duration::from_secs(5)).unwrap_or(false))).await? { return Ok(()); }
    }
    let _ = airdrop;
    app.opener().reveal_item_in_dir(path).map_err(|e| e.to_string())
}

/// Öffnet das AirDrop-Fenster von macOS mit dieser Datei.
#[cfg(target_os = "macos")]
fn share(path: &Path) -> bool {
    use objc2_app_kit::{NSSharingService, NSSharingServiceNameSendViaAirDrop};
    use objc2_foundation::{NSArray, NSString, NSURL};
    let Some(path) = path.to_str() else { return false };
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    // SAFETY: läuft auf dem Haupt-Thread, die Liste enthält nur eine Datei-URL.
    unsafe {
        let items = NSArray::from_slice(&[url.as_ref() as &objc2::runtime::AnyObject]);
        match NSSharingService::sharingServiceNamed(NSSharingServiceNameSendViaAirDrop) {
            Some(service) if service.canPerformWithItems(Some(&items)) => { service.performWithItems(&items); true }
            _ => false,
        }
    }
}

/// Ordner, in dem Belege vom iPhone landen
#[tauri::command]
async fn choose_phone_inbox(app: AppHandle, core: Core<'_>) -> Result<bool, String> {
    let core = core.inner().clone();
    background(move || {
        let Some(path) = app.dialog().file().set_title("Ordner für Belege vom iPhone").blocking_pick_folder() else { return Ok(false) };
        let path = path.into_path()?;
        core.open_inbox(&path)?;
        core.call("setting", &json!({"key": "iphone_inbox", "value": path}))?;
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
            &item("export", "Liste exportieren …", None)?, &item("tax", "Steuerjahr auswerten …", None)?, &item("pdf_pages", "PDF-Seiten bearbeiten …", None)?, &item("suggestions", "Vorschläge durchsehen …", None)?, &item("validate", "Datenbank prüfen", None)?, &line()?,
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

/// Holt das Fenster nach vorn, auch wenn es geschlossen, verkleinert oder ausgeblendet ist.
fn show_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.show();
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

const TRAY: &str = "menueleiste";

/// Symbol in der Menüleiste. Die Einträge tragen das Kürzel "tray:" und holen zuerst das Fenster nach vorn.
fn tray(app: &AppHandle, visible: bool) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, format!("tray:{id}"), text, true, None::<&str>);
    let line = || PredefinedMenuItem::separator(app);
    let menu = Menu::with_items(app, &[
        &item("show", "DocZilla öffnen")?, &line()?,
        &item("find", "Suchen …")?, &item("quick_open", "Datei öffnen …")?, &line()?,
        &item("add_source", "Speicherort hinzufügen …")?, &item("scan", "Neu einlesen")?, &line()?,
        &item("update", "Nach Updates suchen …")?, &item("settings", "Einstellungen …")?, &line()?,
        &PredefinedMenuItem::quit(app, Some("DocZilla beenden"))?,
    ])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/menueleiste.png"))?;
    TrayIconBuilder::with_id(TRAY).icon_templated(icon).tooltip("DocZilla").menu(&menu).build(app)?.set_visible(visible)
}

#[tauri::command]
fn tray_visible(app: AppHandle, core: Core<'_>, visible: bool) -> Result<(), String> {
    core.call("setting", &json!({"key": "menubar", "value": visible})).map_err(|e| format!("{e:#}"))?;
    app.tray_by_id(TRAY).map_or(Ok(()), |tray| tray.set_visible(visible)).map_err(|e| e.to_string())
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
    if args.get(1).is_some_and(|a| a == "--corners") {
        if let Some(points) = args.get(2).and_then(|path| doczilla_ocr::corners(Path::new(path))) { print!("{}", json!(points)); }
        return;
    }
    // "--data ORDNER" startet mit eigener Datenbank, z. B. zum Ausprobieren.
    let data = args.iter().position(|a| a == "--data").and_then(|i| args.get(i + 1)).map(PathBuf::from);

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .menu(menu)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            let id = match id.strip_prefix("tray:") { Some(id) => { show_window(app); id } None => id };
            if id != "show" { let _ = app.emit("menu", id); }
        })
        // Schließen blendet das Fenster nur aus. Beendet wird über das Menü oder Cmd+Q.
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if cfg!(target_os = "macos") { api.prevent_close(); let _ = window.hide(); }
            }
        })
        .register_asynchronous_uri_scheme_protocol("doc", |context, request, responder| {
            let core = context.app_handle().try_state::<Arc<Engine>>().map(|core| core.inner().clone());
            std::thread::spawn(move || responder.respond(files::serve(core.as_deref(), &request)));
        })
        .invoke_handler(tauri::generate_handler![api, add_source, suggested_sources, add_suggested, open_file, open_link, save_attachment, save_as, move_original, choose_archive, update_check, update_install, choose_update_dir, tray_visible, open_disk_access, tax_export, tax_pdf, pdf_save, phone_status, phone_on, phone_pair, phone_pair_end, phone_remove, phone_renew, phone_profile, choose_phone_inbox, remind_status, remind_test, open_notification_settings, clicked_reminder])
        .setup(move |app| {
            let handle = app.handle().clone();
            let dir = match data.clone() { Some(dir) => dir, None => app.path().app_data_dir()? };
            let helper = std::env::current_exe().ok();
            let ocr = helper.clone().filter(|_| doczilla_ocr::AVAILABLE).map(|helper| Box::new(move |path: &Path| {
                let mut command = std::process::Command::new(&helper);
                command.arg("--ocr").arg(path);
                native::run(&mut command, Duration::from_secs(300)).map(|data| String::from_utf8_lossy(&data).into_owned())
            }) as extract::Ocr);
            let finder = helper.clone();
            let (changed, changes) = std::sync::mpsc::channel();
            let core = Engine::open(&dir, helper, ocr, Box::new(move |event, value| {
                if event == "changed" { let _ = changed.send(()); }
                let _ = handle.emit(event, value);
            }))
                .map_err(|error| format!("{error:#}"))?;
            app.manage(core.clone());
            let phone = Phone::new(core.clone(), phone_setup(app.handle(), &core, finder, data.is_some())).map_err(|error| format!("{error:#}"))?;
            app.manage(phone.clone());
            let reminders = remind::available(data.is_some());
            app.manage(Reminders(reminders));
            if reminders {
                let handle = app.handle().clone();
                remind::listen(Box::new(move || { show_window(&handle); let _ = handle.emit("reminder", ()); }));
                let core = core.clone();
                std::thread::spawn(move || loop {
                    remind::sync(&core.reminders());
                    // Nach einer Änderung kurz warten, bis Ruhe ist. Ohne Änderung alle sechs Stunden, damit die nächsten Fristen nachrücken.
                    if changes.recv_timeout(Duration::from_secs(6 * 3600)).is_ok() { while changes.recv_timeout(Duration::from_secs(3)).is_ok() {} }
                });
            }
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
            tray(app.handle(), core.setting("menubar") != Some(json!(false)))?;
            core.start();
            if core.setting("iphone") == Some(json!(true)) {
                let handle = app.handle().clone();
                std::thread::spawn(move || if let Err(error) = phone.start() { let _ = handle.emit("error", format!("{error:#}")); });
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("DocZilla konnte nicht starten")
        .run(|_app, _event| {
            // Klick auf das Dock-Symbol
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event { show_window(_app); }
        });
}
