#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod epub;
mod remote;

use eframe::egui;

const APP_NAME: &str = "Gác Sách Reader";
const ENDPOINT_VARIABLE: &str = "READER_DESKTOP_API_ENDPOINT";
const TOKEN_VARIABLE: &str = "READER_DESKTOP_API_TOKEN";

fn main() {
    // Reader menu 8 starts the API and passes both values to this process only.
    let launch = remote::Launch::new(
        std::env::var(ENDPOINT_VARIABLE).ok(),
        std::env::var(TOKEN_VARIABLE).ok(),
    );
    // No other thread is running yet; child processes must not inherit the token.
    std::env::remove_var(TOKEN_VARIABLE);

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
        Box::new(move |cc| Ok(Box::new(app::ReaderApp::new(cc, launch)))),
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
