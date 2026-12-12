//! Fuji's sign-in window: icloud.com in the system's own web view (WebView2
//! on Windows, WebKitGTK on Linux), so Apple's sign-in page runs as it does
//! in a browser, with its checks, two-factor codes, passkeys and security
//! keys.
//!
//! Fuji runs this as a separate program, so Fuji itself never loads a web
//! engine (or needs WebKitGTK installed to start). Once iCloud's session
//! cookies appear, they're written to stdout as JSON, as Fuji saves cookies
//! (`[{"host": .., "set_cookie": ..}]`), and the window closes. Closing the
//! window first ends it with nothing written and exit code 2.
//!
//!   fuji-signin --data-dir <dir>   keep the web view's data there (Apple's
//!                                  "trust this browser" lasts between runs)
//!   fuji-signin --forget --data-dir <dir>   delete it, for signing out
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::io::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::Serialize;
use tao::dpi::LogicalSize;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::WindowBuilder;
use wry::{WebContext, WebView, WebViewBuilder};

const START: &str = "https://www.icloud.com/";
/// The iCloud web session: present once the sign-in is complete.
const SESSION_COOKIE: &str = "X-APPLE-WEBAUTH-TOKEN";
const POLL: Duration = Duration::from_millis(500);
/// Cookies keep arriving for a moment after the session's: wait this long
/// with no change before handing them over.
const SETTLE: Duration = Duration::from_millis(1500);

#[derive(Serialize)]
struct Entry {
    host: String,
    set_cookie: String,
}

fn main() {
    let mut data_dir = None;
    let mut forget = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data-dir" => data_dir = args.next().map(PathBuf::from),
            "--forget" => forget = true,
            _ => {}
        }
    }
    if forget {
        if let Some(dir) = data_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
        return;
    }
    std::process::exit(run(data_dir));
}

fn run(data_dir: Option<PathBuf>) -> i32 {
    let event_loop = EventLoopBuilder::new().build();
    let mut builder = WindowBuilder::new()
        .with_title("Sign in to iCloud")
        .with_inner_size(LogicalSize::new(560.0, 760.0))
        .with_min_inner_size(LogicalSize::new(420.0, 560.0));
    // For checking the window without it showing on screen.
    if std::env::var_os("FUJI_SIGNIN_OFFSCREEN").is_some() {
        builder = builder.with_position(tao::dpi::PhysicalPosition::new(-6000, 0));
    }
    let window = match builder.build(&event_loop) {
        Ok(window) => window,
        Err(err) => {
            eprintln!("fuji-signin: no window: {err}");
            return 1;
        }
    };
    let mut context = WebContext::new(data_dir);
    let builder = WebViewBuilder::new_with_web_context(&mut context).with_url(START);
    #[cfg(target_os = "linux")]
    let webview = {
        use tao::platform::unix::WindowExtUnix as _;
        use wry::WebViewBuilderExtUnix as _;
        match window.default_vbox() {
            Some(vbox) => builder.build_gtk(vbox),
            None => {
                eprintln!("fuji-signin: no GTK container");
                return 1;
            }
        }
    };
    #[cfg(not(target_os = "linux"))]
    let webview = builder.build(&window);
    let webview = match webview {
        Ok(webview) => webview,
        Err(err) => {
            eprintln!("fuji-signin: no web view: {err}");
            return 1;
        }
    };

    // A session left from before (perhaps expired) would be taken as a new
    // sign-in: start from Apple's page. The other cookies stay, so a
    // browser Apple trusts isn't asked for a code again.
    if let Ok(cookies) = webview.cookies() {
        for cookie in cookies.iter().filter(|c| c.name() == SESSION_COOKIE) {
            let _ = webview.delete_cookie(cookie);
        }
    }
    let _ = webview.load_url(START);

    let mut found: Option<(usize, Instant)> = None;
    let mut code = 2;
    event_loop.run(move |event, _, control| {
        *control = ControlFlow::WaitUntil(Instant::now() + POLL);
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                *control = ControlFlow::ExitWithCode(code);
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                if let Some(entries) = poll(&webview, &mut found) {
                    let json = serde_json::to_string(&entries).unwrap_or_default();
                    let mut out = std::io::stdout().lock();
                    let written = out
                        .write_all(json.as_bytes())
                        .and_then(|()| out.flush())
                        .is_ok();
                    code = if written { 0 } else { 1 };
                    *control = ControlFlow::ExitWithCode(code);
                }
            }
            _ => {}
        }
    })
}

/// The cookies to hand over, once the session's have arrived and settled.
fn poll(webview: &WebView, found: &mut Option<(usize, Instant)>) -> Option<Vec<Entry>> {
    let cookies = webview.cookies().ok()?;
    if !cookies.iter().any(|c| c.name() == SESSION_COOKIE) {
        *found = None;
        return None;
    }
    let count = cookies.len();
    match found {
        Some((seen, since)) if *seen == count => {
            if since.elapsed() < SETTLE {
                return None;
            }
        }
        _ => {
            *found = Some((count, Instant::now()));
            return None;
        }
    }
    Some(
        cookies
            .iter()
            .filter_map(|cookie| {
                let domain = cookie.domain()?.trim_start_matches('.').to_string();
                let apple = domain == "icloud.com"
                    || domain.ends_with(".icloud.com")
                    || domain == "apple.com"
                    || domain.ends_with(".apple.com");
                apple.then(|| Entry {
                    host: domain,
                    set_cookie: cookie.to_string(),
                })
            })
            .collect(),
    )
}
