#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod epub;
mod web;

use eframe::egui;

const APP_NAME: &str = "Gác Sách Reader";
const ORIGIN_VARIABLE: &str = "READER_DESKTOP_WEB_ORIGIN";
const SESSION_VARIABLE: &str = "READER_DESKTOP_SESSION";

fn main() {
    // Reader menu 8 starts the API and web, then passes both values to this process only.
    let session = std::env::var(SESSION_VARIABLE).ok();
    // No other thread is running yet; child processes must not inherit the session.
    std::env::remove_var(SESSION_VARIABLE);
    if let Ok(origin) = std::env::var(ORIGIN_VARIABLE) {
        if let Err(error) = web::run(origin, session) {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Warning)
                .set_title(APP_NAME)
                .set_description(format!(
                    "Không mở được giao diện web, chuyển sang trình đọc EPUB offline. Hãy cài Microsoft Edge WebView2 Runtime rồi mở lại.\n\n{error}"
                ))
                .show();
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([640.0, 420.0]),
        centered: true,
        ..Default::default()
    };
    let result = eframe::run_native(
        APP_NAME,
        options,
        Box::new(|cc| Ok(Box::new(app::ReaderApp::new(cc)))),
    );
    if let Err(error) = result {
        // Release builds have no console, so report startup failures in a dialog.
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(APP_NAME)
            .set_description(format!("Không thể mở cửa sổ ứng dụng: {error}"))
            .show();
        std::process::exit(1);
    }
}
