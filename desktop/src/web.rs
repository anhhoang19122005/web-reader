//! Shows the web reader served on this machine, so the app always has every web feature.

use std::path::PathBuf;

use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::WindowBuilder,
};
use wry::{cookie::Cookie, PageLoadEvent, WebContext, WebViewBuilder};

use crate::APP_NAME;

const SESSION_COOKIE: &str = "gac-sach-session";
const PAPER: (u8, u8, u8, u8) = (0xf4, 0xef, 0xe7, 0xff);

/// The first page landed on the login form.
struct NeedsLogin;

/// `origin` has no trailing slash. Only returns when the window cannot be created.
pub fn run(origin: String, session: Option<String>) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoopBuilder::<NeedsLogin>::with_user_event().build();
    let window = WindowBuilder::new()
        .with_title(APP_NAME)
        .with_inner_size(LogicalSize::new(1200.0, 820.0))
        .with_min_inner_size(LogicalSize::new(400.0, 480.0))
        .with_background_color(PAPER)
        .build(&event_loop)?;

    // The default folder sits beside the .exe, inside the build output.
    let data = std::env::var_os("LOCALAPPDATA")
        .map(|directory| PathBuf::from(directory).join("GacSachReader"));
    let mut context = WebContext::new(data);
    let library = format!("{origin}/library");
    let inside = format!("{origin}/");
    let login = format!("{origin}/login");
    let proxy = event_loop.create_proxy();
    let first_page = std::cell::Cell::new(true);
    let webview = WebViewBuilder::new_with_web_context(&mut context)
        .with_background_color(PAPER)
        .with_navigation_handler(move |url| url.starts_with(&inside))
        .with_on_page_load_handler(move |event, url| {
            // Later visits to the login form are deliberate: signing out or switching account.
            if matches!(event, PageLoadEvent::Finished)
                && first_page.replace(false)
                && url.starts_with(&login)
            {
                let _ = proxy.send_event(NeedsLogin);
            }
        })
        .with_url(&library)
        .build(&window)?;

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _ = (&window, &context);
        match event {
            Event::UserEvent(NeedsLogin) => {
                if let Some(session) = &session {
                    let cookie = Cookie::build((SESSION_COOKIE, session.as_str()))
                        .domain("127.0.0.1")
                        .path("/")
                        .http_only(true)
                        .secure(true)
                        .max_age(wry::cookie::time::Duration::days(7));
                    if webview.set_cookie(&cookie.build()).is_ok() {
                        let _ = webview.load_url(&library);
                    }
                }
            }
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => *control_flow = ControlFlow::Exit,
            _ => {}
        }
    })
}
