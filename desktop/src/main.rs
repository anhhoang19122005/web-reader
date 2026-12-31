#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ambient;
mod app;
mod atmosphere;
mod epub;
mod library;
mod panels;
mod prefs;
mod reader;
mod remote;
mod store;
mod text;
mod theme;
mod tts;

use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use eframe::egui;

const APP_NAME: &str = "Gác Sách Reader";
const ENDPOINT_VARIABLE: &str = "READER_DESKTOP_API_ENDPOINT";
const TOKEN_VARIABLE: &str = "READER_DESKTOP_API_TOKEN";

fn main() {
    // reader-desktop.ps1 starts the API and passes both values to this process only.
    let endpoint = std::env::var(ENDPOINT_VARIABLE).ok();
    let mut launch = remote::Launch::new(endpoint.clone(), std::env::var(TOKEN_VARIABLE).ok());
    // Opened directly, for example from the Start menu: connect, or let the script do it.
    let offline = std::env::args().any(|argument| argument == "--offline");
    if let (None, false, Some(root)) = (endpoint, offline, repository()) {
        if let Some(running) = remote::Launch::running(&root.join(".reader-deploy")) {
            launch = Ok(running);
        } else if start_with_script(&root.join("reader-desktop.ps1")) {
            return;
        }
    }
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

/// The checkout this executable was built in.
fn repository() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let root = program
        .ancestors()
        .find(|folder| folder.join("reader-desktop.ps1").is_file())?;
    Some(root.to_owned())
}

/// The script opens the app again, with `--offline` when the API cannot start.
fn start_with_script(script: &Path) -> bool {
    const CREATE_NEW_CONSOLE: u32 = 0x10;
    Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .is_ok()
}
