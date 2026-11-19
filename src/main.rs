//! DocZilla – finds documents and local e-mails where they already are.

mod app;
mod extract;
mod indexer;
mod mail;
mod model;
mod search;
mod theme;
mod thumbs;
mod util;

use eframe::egui;
use std::path::PathBuf;

fn main() -> eframe::Result {
    let mut shot: Option<PathBuf> = None;
    let mut data_dir: Option<PathBuf> = None;
    let mut index_now = false;
    let mut query: Option<String> = None;
    let mut mails = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--screenshot" => shot = args.next().map(PathBuf::from),
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            "--index-now" => index_now = true,
            "--query" => query = args.next(),
            "--mails" => mails = true,
            "--export-icon" => {
                if let Some(p) = args.next() {
                    let n = 1024;
                    let img = image::RgbaImage::from_raw(n, n, theme::icon_rgba(n as usize)).expect("icon");
                    img.save(&p).expect("save icon");
                }
                return Ok(());
            }
            _ => {}
        }
    }
    let store = model::Store::new(data_dir);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("DocZilla")
        .with_inner_size([1320.0, 820.0])
        .with_min_inner_size([960.0, 600.0])
        .with_icon(theme::icon_data());
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    #[cfg(target_os = "macos")]
    if shot.is_some() {
        options.event_loop_builder = Some(Box::new(|b| {
            use winit::platform::macos::EventLoopBuilderExtMacOS;
            b.with_activate_ignoring_other_apps(false);
        }));
    }

    eframe::run_native(
        "DocZilla",
        options,
        Box::new(move |cc| Ok(Box::new(app::DocApp::new(cc, store, shot, index_now, query, mails)))),
    )
}
