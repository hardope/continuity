//! The Continuity window on Linux and Windows — the app's main window, with
//! the same pages as the macOS app (apps/macos/ContinuitySettings), written
//! once as an HTML page (`settings_window/page.html`) and shown by the
//! system's own webview — WebKitGTK on Linux, WebView2 on Windows — in a
//! window of this process. (Still named "settings" in the code, after what
//! it started as.)
//!
//! The page talks to `control.rs` through the webview rather than the local
//! socket the macOS app uses. It posts requests — JSON with an `id` and an
//! `op`, most of them `ControlOp`s — which reach the event loop as
//! `Message::Request`; the answers, and a fresh status whenever anything
//! changes (from a `ControlState::watch` thread), go back into the page as
//! calls to `window.continuity.receive`.
//!
//! A webview takes a few seconds to start, so the window is made hidden a
//! few seconds after Continuity starts, and closing it only hides it again:
//! Open Continuity then just shows it.

use crate::control::{ControlOp, ControlState};
use crate::share::ConnectedPeers;
use continuity_daemon::EngineCommand;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Icon, Theme, Window, WindowBuilder, WindowId};
use tokio::sync::mpsc::UnboundedSender;
use wry::{DragDropEvent, NewWindowResponse, WebContext, WebView, WebViewBuilder};

const PAGE: &str = include_str!("settings_window/page.html");

/// The only place the page's links go — in the browser, never in this
/// window.
const PROJECT_URL: &str = "https://github.com/hardope/continuity";

pub enum Message {
    /// A request the page posted.
    Request(String),
    /// A status line for the page, from its watch thread.
    Status(String),
    /// Files being dragged over the page, at this point of it in the
    /// webview's own pixels.
    DragOver { files: Option<usize>, at: (i32, i32) },
    DragLeft,
    Dropped { paths: Vec<PathBuf>, at: (i32, i32) },
    /// What Send Files… chose, once its dialog closes (see
    /// file_chooser_linux.rs for why that's later, not in the request).
    #[cfg(target_os = "linux")]
    FilesChosen { device: String, paths: Vec<PathBuf> },
    /// The same for the received-files folder's Change….
    #[cfg(target_os = "linux")]
    FolderChosen { path: PathBuf },
}

/// What the event loop needs to route the page's messages back to it.
pub struct Route<T: 'static> {
    pub proxy: EventLoopProxy<T>,
    pub wrap: fn(Message) -> T,
}

impl<T: 'static> Clone for Route<T> {
    fn clone(&self) -> Self {
        Self { proxy: self.proxy.clone(), wrap: self.wrap }
    }
}

/// What a request can change.
pub struct Context<'a> {
    pub control: &'a Arc<ControlState>,
    pub commands: &'a UnboundedSender<EngineCommand>,
    pub connected: &'a ConnectedPeers,
}

pub struct SettingsWindow {
    // Fields drop in order: the webview before the window it's in, and the
    // webview's context last.
    webview: WebView,
    window: Window,
    _context: WebContext,
    /// Bumped when the window closes or the page loads again, which stops
    /// the watch thread feeding the page that was there before.
    watch_generation: Arc<AtomicU64>,
    /// The files last dropped on the page, until it says which device they
    /// landed on. It only ever hears how many there are.
    dropped: Vec<PathBuf>,
}

impl SettingsWindow {
    /// `visible: false` prepares the window without showing it.
    pub fn open<T: Send + 'static>(target: &EventLoopWindowTarget<T>, route: Route<T>, icon: Option<Icon>, visible: bool) -> anyhow::Result<Self> {
        let window = WindowBuilder::new();
        // Windows keeps two: the window icon is only the title bar's and the
        // hover preview's, and without this one the taskbar button shows a
        // generic program.
        #[cfg(target_os = "windows")]
        let window = tao::platform::windows::WindowBuilderExtWindows::with_taskbar_icon(window, icon.clone());
        let window = window
            .with_title("Continuity")
            .with_inner_size(LogicalSize::new(880.0, 620.0))
            .with_min_inner_size(LogicalSize::new(680.0, 460.0))
            .with_window_icon(icon)
            .with_visible(visible)
            .build(target)?;
        // The page paints its own background; this is the color before it
        // does, so a dark desktop doesn't get a white flash.
        let background = if window.theme() == Theme::Dark { (32, 32, 32, 255) } else { (243, 243, 243, 255) };
        // WebView2's default place for its data is beside the executable,
        // which in Program Files can't be written to.
        let mut context = WebContext::new(webview_data_dir());
        let drags = route.clone();
        let dragged_to = std::cell::Cell::new((0, 0));
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_html(PAGE.replace("__PLATFORM__", platform_name()))
            .with_background_color(background)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_navigation_handler(|url| !(url.starts_with("http:") || url.starts_with("https:")))
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_drag_drop_handler(move |event| {
                let message = match event {
                    DragDropEvent::Enter { paths, position } => Message::DragOver { files: Some(paths.len()), at: position },
                    // Windows repeats this while the mouse rests.
                    DragDropEvent::Over { position } if dragged_to.replace(position) == position => return true,
                    DragDropEvent::Over { position } => Message::DragOver { files: None, at: position },
                    DragDropEvent::Drop { paths, position } => Message::Dropped { paths, at: position },
                    _ => Message::DragLeft,
                };
                let _ = drags.proxy.send_event((drags.wrap)(message));
                // Never the webview's own way with a file: opening it here.
                true
            })
            .with_ipc_handler(move |request| {
                let _ = route.proxy.send_event((route.wrap)(Message::Request(request.into_body())));
            });
        #[cfg(target_os = "linux")]
        let webview = {
            use tao::platform::unix::WindowExtUnix;
            use wry::WebViewBuilderExtUnix;
            let container = window.default_vbox().ok_or_else(|| anyhow::anyhow!("the window has no container for the webview"))?;
            builder.build_gtk(container)?
        };
        #[cfg(not(target_os = "linux"))]
        let webview = builder.build(&window)?;
        Ok(Self { webview, window, _context: context, watch_generation: Arc::new(AtomicU64::new(0)), dropped: Vec::new() })
    }

    pub fn window_id(&self) -> WindowId {
        self.window.id()
    }

    /// Shows the window, or brings it back to the front.
    pub fn show(&self) {
        self.window.set_visible(true);
        self.window.set_minimized(false);
        self.window.set_focus();
    }

    /// What closing the window does: it stays ready for next time. The page
    /// drops any dialog it had open, so it doesn't come back with it.
    pub fn hide(&self) {
        self.window.set_visible(false);
        if let Err(e) = self.webview.evaluate_script("window.continuity && window.continuity.hidden && window.continuity.hidden()") {
            tracing::debug!("couldn't tell the Continuity page it was closed: {e}");
        }
    }

    pub fn handle<T: Send + 'static>(&mut self, message: Message, context: &Context, route: &Route<T>) {
        match message {
            Message::Status(line) => self.deliver(&line),
            Message::DragOver { files, at } => self.drag(json!({ "phase": "over", "files": files }), at),
            Message::DragLeft => self.drag(json!({ "phase": "left" }), (0, 0)),
            Message::Dropped { paths, at } => {
                let files = paths.len();
                self.dropped = paths;
                self.drag(json!({ "phase": "drop", "files": files }), at);
            }
            // No `id`: the page shows it as a notice of its own.
            #[cfg(target_os = "linux")]
            Message::FilesChosen { device, paths } => {
                let sent = crate::share::dispatch(&device, &paths, context.commands, context.connected);
                self.deliver(&json!({ "ok": sent.ok, "message": sent.message }).to_string());
            }
            #[cfg(target_os = "linux")]
            Message::FolderChosen { path } => {
                let (ok, message) = match set_received_files_dir(path, context) {
                    Ok(message) => (true, message),
                    Err(message) => (false, message),
                };
                self.deliver(&json!({ "ok": ok, "message": message }).to_string());
            }
            Message::Request(body) => {
                let request: Value = match serde_json::from_str(&body) {
                    Ok(request) => request,
                    Err(e) => {
                        tracing::warn!("the Continuity page sent something that isn't JSON: {e}");
                        return;
                    }
                };
                let id = request.get("id").cloned().unwrap_or(Value::Null);
                let answer = self.answer(request, context, route);
                let reply = match answer {
                    Ok(message) => json!({ "id": id, "ok": true, "message": message }),
                    Err(message) => json!({ "id": id, "ok": false, "message": message }),
                };
                self.deliver(&reply.to_string());
            }
        }
    }

    /// Carries out one request. `Ok` may carry a line for the page to show.
    fn answer<T: Send + 'static>(&mut self, request: Value, context: &Context, route: &Route<T>) -> Result<Option<String>, String> {
        let text = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_string);
        match request.get("op").and_then(Value::as_str) {
            Some("watch") => {
                self.watch(context.control, route.clone());
                Ok(None)
            }
            // The page can't see file paths, so the file dialog is ours.
            Some("send_files") => {
                let device = text("device").ok_or("Which device?")?;
                #[cfg(target_os = "linux")]
                {
                    use gtk::prelude::*;
                    use tao::platform::unix::WindowExtUnix;
                    let route = route.clone();
                    let parent: &gtk::Window = self.window.gtk_window().upcast_ref();
                    crate::file_chooser_linux::choose_files(Some(parent), "Send Files", true, move |paths| {
                        let _ = route.proxy.send_event((route.wrap)(Message::FilesChosen { device: device.clone(), paths }));
                    });
                    Ok(None)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let Some(paths) = rfd::FileDialog::new().set_title("Send Files").set_parent(&self.window).pick_files() else {
                        return Ok(None);
                    };
                    let sent = crate::share::dispatch(&device, &paths, context.commands, context.connected);
                    if sent.ok {
                        Ok(Some(sent.message))
                    } else {
                        Err(sent.message)
                    }
                }
            }
            // Where the files just dropped on the page are to go.
            Some("send_dropped") => {
                let device = text("device").ok_or("Which device?")?;
                let paths = std::mem::take(&mut self.dropped);
                let sent = crate::share::dispatch(&device, &paths, context.commands, context.connected);
                if sent.ok {
                    Ok(Some(sent.message))
                } else {
                    Err(sent.message)
                }
            }
            // The same for the folder received files go to.
            Some("choose_received_files_dir") => {
                let current = PathBuf::from(context.control.status().received_files_dir);
                #[cfg(target_os = "linux")]
                {
                    use gtk::prelude::*;
                    use tao::platform::unix::WindowExtUnix;
                    let route = route.clone();
                    let parent: &gtk::Window = self.window.gtk_window().upcast_ref();
                    crate::file_chooser_linux::choose_folder(Some(parent), "Save Received Files In", Some(&current), move |path| {
                        let _ = route.proxy.send_event((route.wrap)(Message::FolderChosen { path }));
                    });
                    Ok(None)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    let mut dialog = rfd::FileDialog::new().set_title("Save Received Files In").set_parent(&self.window);
                    if current.is_dir() {
                        dialog = dialog.set_directory(&current);
                    }
                    let Some(path) = dialog.pick_folder() else {
                        return Ok(None);
                    };
                    set_received_files_dir(path, context).map(Some)
                }
            }
            Some("show_log") => {
                let log = context.control.status().about.log_file.ok_or("There's no log file.")?;
                crate::reveal_in_folder(&log).map(|_| None).map_err(|e| format!("Couldn't show {log}: {e}"))
            }
            Some("open_link") => {
                let page = match text("page").as_deref() {
                    Some("issues") => format!("{PROJECT_URL}/issues/new"),
                    Some("releases") => format!("{PROJECT_URL}/releases/latest"),
                    Some("license") => format!("{PROJECT_URL}/blob/master/LICENSE"),
                    _ => PROJECT_URL.to_string(),
                };
                crate::open_path(&page).map(|_| None).map_err(|e| format!("Couldn't open the browser: {e}"))
            }
            _ => match serde_json::from_value::<ControlOp>(request) {
                // Only for the socket: the page sends neither paths nor a
                // second watch through here, and it's already the window.
                Ok(
                    ControlOp::Status
                    | ControlOp::Watch
                    | ControlOp::SendFiles { .. }
                    | ControlOp::SetReceivedFilesDir { .. }
                    | ControlOp::OpenWindow,
                ) => Err("Not available here.".to_string()),
                Ok(op) => context.control.apply(op, context.commands).map(|_| None),
                Err(e) => Err(format!("Unknown request: {e}")),
            },
        }
    }

    /// Feeds the page a status now and on every change, for as long as this
    /// page is the one in the window.
    fn watch<T: Send + 'static>(&self, control: &Arc<ControlState>, route: Route<T>) {
        let generation = self.watch_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current = Arc::clone(&self.watch_generation);
        let control = Arc::clone(control);
        std::thread::spawn(move || {
            control.watch(|status| {
                if current.load(Ordering::SeqCst) != generation {
                    return Err(std::io::Error::other("the page went away"));
                }
                let line = json!({ "ok": true, "status": status }).to_string();
                route.proxy.send_event((route.wrap)(Message::Status(line))).map_err(|_| std::io::Error::other("Continuity is quitting"))
            });
        });
    }

    /// Tells the page about a drag at `at`, in the page's own units: the
    /// webview reports physical pixels on Windows, and GTK's, which are the
    /// page's, on Linux.
    fn drag(&self, mut event: Value, at: (i32, i32)) {
        let scale = if cfg!(target_os = "windows") { self.window.scale_factor() } else { 1.0 };
        event["x"] = json!(f64::from(at.0) / scale);
        event["y"] = json!(f64::from(at.1) / scale);
        if let Err(e) = self.webview.evaluate_script(&format!("window.continuity && window.continuity.drag({event})")) {
            tracing::debug!("couldn't tell the Continuity page about a drag: {e}");
        }
    }

    fn deliver(&self, line: &str) {
        // JSON is a JavaScript expression, except that these two may appear
        // raw in a JSON string but not in an older engine's string literal.
        let line = line.replace('\u{2028}', "\\u2028").replace('\u{2029}', "\\u2029");
        if let Err(e) = self.webview.evaluate_script(&format!("window.continuity && window.continuity.receive({line})")) {
            tracing::warn!("couldn't update the Continuity window: {e}");
        }
    }
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        self.watch_generation.fetch_add(1, Ordering::SeqCst);
    }
}

/// Where Change… sends the folder it picked: checked, saved and passed to
/// the engine by `control.rs`, and the page told how that went either way.
fn set_received_files_dir(path: PathBuf, context: &Context) -> Result<String, String> {
    let shown = path.display().to_string();
    context
        .control
        .apply(ControlOp::SetReceivedFilesDir { path }, context.commands)
        .map(|()| format!("Received files will be saved in {shown}"))
}

fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "other"
    }
}

/// Next to the log and settings, in the user's local data folder.
fn webview_data_dir() -> Option<PathBuf> {
    let dirs = directories::ProjectDirs::from("app", "continuity", "continuity")?;
    Some(dirs.data_local_dir().join("webview"))
}

