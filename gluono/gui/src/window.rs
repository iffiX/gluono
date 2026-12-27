//! The window program: one window that shows the page the service serves,
//! the host the page reaches the service through, the program's own
//! screens, the tray, the one running copy, and the requests to quit an
//! install sends. Closing the window hides it, and neither the window nor
//! Quit stops the service.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use gluono::config::Theme;
use gluono::platforms::{PlatformEnvironment, QuitReason, QuitRequests, Roots};
use reqwest::Url;
use serde_json::Value;
use tauri::async_runtime::{self, JoinHandle};
use tauri::http::{Response, StatusCode, header};
use tauri::ipc::CapabilityBuilder;
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{
    AppHandle, Manager, RunEvent, Webview, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::constants::{
    HOST_CAPABILITY_ID, HOST_EVENTS_RECONNECT_PAUSE, HOST_EVENTS_SILENCE_MAX, HOST_PERMISSIONS,
    HOST_SCRIPT, HOST_URL_SCHEMES, SCREEN_RETRY_PATH, SCREEN_SCHEME, SCREEN_UNREACHABLE_PATH,
    SCREEN_WAITING_PATH, SERVICE_START_WAIT, WINDOW_DEV_IDENTIFIER_SUFFIX, WINDOW_HEIGHT,
    WINDOW_LABEL, WINDOW_MIN_HEIGHT, WINDOW_MIN_WIDTH, WINDOW_RETURN_ARGUMENT, WINDOW_TITLE,
    WINDOW_WIDTH,
};
use crate::errors::{HostRefusal, WindowStartError};
use crate::host_request::{HostAnswer, HostRequest, ServiceClient, service_origin};
use crate::platforms::{is_reopen, screen_address};
use crate::screen::{Screen, ScreenRenderer};
use crate::service_events::{ServiceEvents, StreamChange};
use crate::service_start::{ServiceReach, ServiceStarter};
use crate::tray::{add_tray, show_window};
use crate::window_return::record_hidden;
use crate::window_words::{WindowLanguage, WindowWords};

/// Runs the window program until Quit, and returns its exit code.
///
/// # Errors
///
/// * [`WindowStartError::ServiceAddress`] or
///   [`WindowStartError::ServiceClient`] when the client of the service
///   cannot be built.
/// * [`WindowStartError::Window`] when Tauri cannot build the window
///   program.
pub fn run(options: WindowOptions) -> Result<i32, WindowStartError> {
    let starter = Arc::new(ServiceStarter::new(
        options.named_port,
        options.spare_ports.clone(),
        options.roots.clone(),
        options.program.clone(),
        options.platform_environment.clone(),
        options.dev_root.clone(),
        SERVICE_START_WAIT,
    ));
    let origin = service_origin(starter.service_port())?;
    let mut origins = vec![origin.clone(), service_origin(options.named_port)?];
    for &port in &options.spare_ports {
        origins.push(service_origin(port)?);
    }
    let client = Arc::new(ServiceClient::new(
        origin.clone(),
        options.roots.config_root.clone(),
    )?);
    let screens = ScreenRenderer::new(
        options.language,
        options.theme,
        screen_address(SCREEN_RETRY_PATH),
    );
    let state = Arc::new(WindowState {
        origin: RwLock::new(origin),
        origins,
        webview_root: options.webview_root,
        client,
        starter,
        screens,
        language: options.language,
        latest_document: Mutex::new(None),
        tasks: Mutex::new(Vec::new()),
        has_tray: AtomicBool::new(false),
        is_following: AtomicBool::new(false),
        state_root: options.roots.state_root.clone(),
        is_hidden_at_start: options.is_hidden,
        quit: Mutex::new(QuitState::default()),
    });
    // Followed from the start, as a web view can take longer to start than
    // an install waits. A program whose handlers the system rejects is ended
    // at the install's deadline.
    if let Ok(requests) = async_runtime::block_on(async { QuitRequests::install() }) {
        follow_quit_requests(requests, &state);
    }
    let mut context = tauri::generate_context!();
    if options.dev_root.is_some() {
        context
            .config_mut()
            .identifier
            .push_str(WINDOW_DEV_IDENTIFIER_SUFFIX);
    }
    let setup_state = Arc::clone(&state);
    let screen_state = Arc::clone(&state);
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(
            |app, arguments, _folder| {
                // The start of a returning window leaves the running one as it is.
                if !arguments
                    .iter()
                    .any(|argument| argument == WINDOW_RETURN_ARGUMENT)
                {
                    show_window(app);
                }
            },
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(Arc::clone(&state))
        .invoke_handler(tauri::generate_handler![
            host_request,
            host_pick_folder,
            host_pick_file,
            host_open_url,
            host_quit
        ])
        .register_uri_scheme_protocol(SCREEN_SCHEME, move |_context, request| {
            let screen = if request.uri().path() == SCREEN_UNREACHABLE_PATH {
                Screen::Unreachable
            } else {
                Screen::Waiting
            };
            screen_response(screen_state.screens.render(screen))
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<Arc<WindowState>>();
                if state.has_tray.load(Ordering::SeqCst) {
                    api.prevent_close();
                    // A window the system refuses to hide stays open.
                    let _ = window.hide();
                }
            }
        })
        .setup(move |app| {
            setup(app.handle(), &setup_state)?;
            Ok(())
        })
        .build(context)?;
    Ok(app.run_return(move |app, event| {
        if is_reopen(&event) {
            show_window(app);
        }
        if let RunEvent::Exit = event {
            state.abort_tasks();
        }
    }))
}

/// What the window program runs with.
#[derive(Debug, Clone)]
pub struct WindowOptions {
    /// The port repositories name. The service listens on it unless
    /// `config.json` records another.
    pub named_port: u16,
    /// The ports the service takes when its own port is held.
    pub spare_ports: Vec<u16>,
    /// The roots: the configuration root's `secrets.json` holds the machine
    /// key, and the running service holds its lock in the state root.
    pub roots: Roots,
    /// The folder of the web view's data, in the cache root.
    pub webview_root: PathBuf,
    /// The program `gluono` beside the window program.
    pub program: PathBuf,
    /// The values the platform places the roots with.
    pub platform_environment: PlatformEnvironment,
    /// The `--dev` root, or `None` for an installed Gluono.
    pub dev_root: Option<PathBuf>,
    /// The language of the tray and the screens.
    pub language: WindowLanguage,
    /// The theme of the screens.
    pub theme: Theme,
    /// Whether the window starts hidden, the tray up. A window with no tray
    /// is shown.
    pub is_hidden: bool,
}

/// What the commands, the handlers and the tasks of the window program
/// share.
struct WindowState {
    /// The origin of this account's service, read again at each reach.
    origin: RwLock<Url>,
    /// Every origin the service can have: its port when the window opened,
    /// the port repositories name and each spare port.
    origins: Vec<Url>,
    /// The folder of the web view's data.
    webview_root: PathBuf,
    client: Arc<ServiceClient>,
    starter: Arc<ServiceStarter>,
    screens: ScreenRenderer,
    language: WindowLanguage,
    /// The last document of the stream, delivered again to a page that
    /// loads.
    latest_document: Mutex<Option<String>>,
    /// The running tasks, aborted when the program ends.
    tasks: Mutex<Vec<JoinHandle<()>>>,
    /// Whether the tray is up. Without it, closing the window ends the
    /// program.
    has_tray: AtomicBool,
    /// Whether the stream of state documents is followed.
    is_following: AtomicBool,
    /// The state root, where an upgrade's request to quit records a hidden
    /// window.
    state_root: PathBuf,
    /// Whether the window starts hidden.
    is_hidden_at_start: bool,
    /// The program's side of an install's request to quit.
    quit: Mutex<QuitState>,
}

/// The program's side of an install's request to quit.
#[derive(Default)]
struct QuitState {
    /// The program, once its window and tray are up.
    app: Option<AppHandle>,
    /// Whether a request came.
    is_requested: bool,
}

impl WindowState {
    /// Returns the origin of this account's service.
    fn origin(&self) -> Url {
        self.origin
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Reaches this account's service at an origin from now on.
    fn set_origin(&self, origin: Url) {
        self.client.set_origin(origin.clone());
        *self.origin.write().unwrap_or_else(PoisonError::into_inner) = origin;
    }

    /// Returns whether an address is on the service's origin.
    fn is_service_address(&self, url: &Url) -> bool {
        url.origin() == self.origin().origin()
    }

    /// Returns whether the webview shows the service's page.
    fn is_service_page(&self, webview: &Webview) -> bool {
        webview.url().is_ok_and(|url| self.is_service_address(&url))
    }

    /// Keeps a task, and drops the finished ones.
    fn keep_task(&self, task: JoinHandle<()>) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        tasks.retain(|task| !task.inner().is_finished());
        tasks.push(task);
    }

    /// Aborts every task.
    fn abort_tasks(&self) {
        let mut tasks = self.tasks.lock().unwrap_or_else(PoisonError::into_inner);
        for task in tasks.drain(..) {
            task.abort();
        }
    }
}

/// Gives the service's page the host's commands, opens the window on the
/// waiting screen, puts the tray up, and starts reaching the service and
/// following its stream.
fn setup(app: &AppHandle, state: &Arc<WindowState>) -> tauri::Result<()> {
    let mut capability = CapabilityBuilder::new(HOST_CAPABILITY_ID)
        .local(false)
        .window(WINDOW_LABEL);
    for origin in &state.origins {
        capability = capability.remote(format!("{origin}*"));
    }
    for permission in HOST_PERMISSIONS {
        capability = capability.permission(permission);
    }
    app.add_capability(capability)?;
    let origins: Vec<String> = state
        .origins
        .iter()
        .map(|origin| format!("\"{}\"", origin.origin().ascii_serialization()))
        .collect();
    let script = HOST_SCRIPT.replace("{origins}", &format!("[{}]", origins.join(", ")));
    let navigation_app = app.clone();
    let navigation_state = Arc::clone(state);
    let load_state = Arc::clone(state);
    let waiting = Url::parse(&screen_address(SCREEN_WAITING_PATH))
        .map_err(|_| tauri::Error::InvalidWebviewUrl("screen"))?;
    WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::CustomProtocol(waiting))
        .title(WINDOW_TITLE)
        .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
        .min_inner_size(WINDOW_MIN_WIDTH, WINDOW_MIN_HEIGHT)
        .visible(!state.is_hidden_at_start)
        .data_directory(state.webview_root.clone())
        .initialization_script(script)
        .on_navigation(move |url| on_navigation(&navigation_app, &navigation_state, url))
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .on_page_load(move |window, payload| {
            if payload.event() == PageLoadEvent::Finished
                && load_state.is_service_address(payload.url())
            {
                let latest = load_state
                    .latest_document
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                if let Some(document) = latest {
                    deliver_document(&window, &document);
                }
            }
        })
        .build()?;
    let words = WindowWords::new(state.language);
    // tray-icon panics where Linux has no AppIndicator library. The window
    // then runs without a tray, and closing it ends the program.
    let tray = catch_unwind(AssertUnwindSafe(|| add_tray(app, &words)));
    let has_tray = matches!(tray, Ok(Ok(())));
    state.has_tray.store(has_tray, Ordering::SeqCst);
    if state.is_hidden_at_start && !has_tray {
        show_window(app);
    }
    reach_service(app, state);
    let is_requested = {
        let mut quit = state.quit.lock().unwrap_or_else(PoisonError::into_inner);
        quit.app = Some(app.clone());
        quit.is_requested
    };
    if is_requested {
        app.exit(0);
    }
    Ok(())
}

/// Ends the window program at a request to quit, as the tray's Quit does.
/// At an upgrade's request it first records whether the window is hidden,
/// for the window the install starts again. A request that comes before the
/// window and the tray are up records the window as it starts, and the
/// program ends once they are up, or at the install's deadline.
fn follow_quit_requests(mut requests: QuitRequests, state: &Arc<WindowState>) {
    let task_state = Arc::clone(state);
    state.keep_task(async_runtime::spawn(async move {
        let reason = requests.next().await;
        let app = {
            let mut quit = task_state
                .quit
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            quit.is_requested = true;
            quit.app.clone()
        };
        if reason == QuitReason::Upgrade {
            let is_hidden = match &app {
                Some(app) => {
                    task_state.has_tray.load(Ordering::SeqCst)
                        && app
                            .get_webview_window(WINDOW_LABEL)
                            .is_some_and(|window| !window.is_visible().unwrap_or(true))
                }
                None => task_state.is_hidden_at_start,
            };
            // A record that cannot be written returns the window shown.
            let _ = record_hidden(&task_state.state_root, is_hidden);
        }
        if let Some(app) = app {
            app.exit(0);
        }
    }));
}

/// Follows the service's stream of state documents, once. It starts after
/// the first reach of this account's service, so the machine key goes to
/// no other program on a port the window read before.
fn follow_events(app: &AppHandle, state: &Arc<WindowState>) {
    if state.is_following.swap(true, Ordering::SeqCst) {
        return;
    }
    let events = ServiceEvents::new(
        Arc::clone(&state.client),
        HOST_EVENTS_SILENCE_MAX,
        HOST_EVENTS_RECONNECT_PAUSE,
    );
    let events_app = app.clone();
    let events_state = Arc::clone(state);
    state.keep_task(async_runtime::spawn(async move {
        events
            .follow(move |change| {
                let Some(window) = events_app.get_webview_window(WINDOW_LABEL) else {
                    return;
                };
                match change {
                    StreamChange::Document(document) => {
                        *events_state
                            .latest_document
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = Some(document.clone());
                        deliver_document(&window, &document);
                    }
                    StreamChange::Opened => show_page_again(&window, &events_state),
                    StreamChange::Unreachable => show_unreachable(&window, &events_state),
                }
            })
            .await;
    }));
}

/// Reaches the service, then shows its page, or the unreachable screen.
fn reach_service(app: &AppHandle, state: &Arc<WindowState>) {
    let app = app.clone();
    let task_state = Arc::clone(state);
    state.keep_task(async_runtime::spawn(async move {
        let reach = Arc::clone(&task_state.starter).reach().await;
        let Some(window) = app.get_webview_window(WINDOW_LABEL) else {
            return;
        };
        let address = match reach {
            ServiceReach::Reached(port) => match service_origin(port) {
                Ok(origin) => {
                    task_state.set_origin(origin.clone());
                    follow_events(&app, &task_state);
                    Some(origin)
                }
                Err(_) => Url::parse(&screen_address(SCREEN_UNREACHABLE_PATH)).ok(),
            },
            ServiceReach::Unreachable => Url::parse(&screen_address(SCREEN_UNREACHABLE_PATH)).ok(),
        };
        if let Some(address) = address {
            // A navigation the web view refuses leaves the waiting screen.
            let _ = window.navigate(address);
        }
    }));
}

/// Shows the unreachable screen in place of the service's page. A window on
/// a screen stays there.
fn show_unreachable(window: &WebviewWindow, state: &WindowState) {
    let is_on_page = window.url().is_ok_and(|url| state.is_service_address(&url));
    if is_on_page && let Ok(address) = Url::parse(&screen_address(SCREEN_UNREACHABLE_PATH)) {
        // A navigation the web view refuses leaves the page as it is.
        let _ = window.navigate(address);
    }
}

/// Shows the service's page again in place of the unreachable screen. A
/// window on the page or on the waiting screen stays there.
fn show_page_again(window: &WebviewWindow, state: &WindowState) {
    let is_on_unreachable = window
        .url()
        .is_ok_and(|url| !state.is_service_address(&url) && url.path() == SCREEN_UNREACHABLE_PATH);
    if is_on_unreachable {
        // A navigation the web view refuses leaves the screen, whose button
        // reaches the service again.
        let _ = window.navigate(state.origin());
    }
}

/// Allows a navigation to the service's page and to the program's screens,
/// and refuses every other. The screen's retry address reaches the service
/// again in its place.
fn on_navigation(app: &AppHandle, state: &Arc<WindowState>, url: &Url) -> bool {
    if state.is_service_address(url) {
        return true;
    }
    let Ok(screens) = Url::parse(&screen_address(SCREEN_WAITING_PATH)) else {
        return false;
    };
    // A custom scheme's origin is opaque and equals no other origin.
    if url.scheme() != screens.scheme()
        || url.host_str() != screens.host_str()
        || url.port_or_known_default() != screens.port_or_known_default()
    {
        return false;
    }
    if url.path() == SCREEN_RETRY_PATH {
        reach_service(app, state);
        return false;
    }
    true
}

/// Calls the page's `gluono_state` with a document, through the host.
fn deliver_document(window: &WebviewWindow, document: &str) {
    // A page that is gone takes no document. The next load gets the latest.
    let _ = window.eval(format!(
        "window.gluono_deliver_state && window.gluono_deliver_state({document});"
    ));
}

/// Returns a screen's HTML as the answer of the program's scheme.
fn screen_response(html: String) -> Response<Vec<u8>> {
    let mut response = Response::new(html.into_bytes());
    *response.status_mut() = StatusCode::OK;
    if let Ok(value) = header::HeaderValue::from_str("text/html; charset=utf-8") {
        response.headers_mut().insert(header::CONTENT_TYPE, value);
    }
    response
}

/// Forwards a request of the service's page to the service with the machine
/// key, and returns `{status, body}`.
#[tauri::command]
async fn host_request(
    app: AppHandle,
    webview: Webview,
    method: String,
    path: String,
    body: Option<Value>,
) -> HostAnswer {
    let state = Arc::clone(app.state::<Arc<WindowState>>().inner());
    let checked = if state.is_service_page(&webview) {
        HostRequest::check(&state.origin(), &method, &path, body)
    } else {
        Err(HostRefusal::RequestRefused { method, path })
    };
    match checked {
        Ok(request) => state.client.send(&request).await,
        Err(refusal) => HostAnswer {
            status: 0,
            body: refusal.to_body(),
        },
    }
}

/// Returns the folder a folder dialog opens at: the start the page gave
/// when it is an existing absolute folder, else `None`.
fn dialog_start(start: Option<String>) -> Option<PathBuf> {
    let path = PathBuf::from(start?);
    (path.is_absolute() && path.is_dir()).then_some(path)
}

/// Opens the system's folder dialog over the window, at the start folder
/// when [`dialog_start`] keeps it, and returns the folder picked, or `None`.
#[tauri::command]
async fn host_pick_folder(
    app: AppHandle,
    webview: Webview,
    start: Option<String>,
) -> Option<String> {
    let state = Arc::clone(app.state::<Arc<WindowState>>().inner());
    if !state.is_service_page(&webview) {
        return None;
    }
    let mut dialog = app.dialog().file();
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        dialog = dialog.set_parent(&window);
    }
    if let Some(start) = dialog_start(start) {
        dialog = dialog.set_directory(start);
    }
    let picked = async_runtime::spawn_blocking(move || dialog.blocking_pick_folder())
        .await
        .ok()
        .flatten()?;
    let path = picked.into_path().ok()?;
    path.to_str().map(str::to_owned)
}

/// Opens the system's file dialog over the window and returns the file
/// picked, or `None`.
#[tauri::command]
async fn host_pick_file(app: AppHandle, webview: Webview) -> Option<String> {
    let state = Arc::clone(app.state::<Arc<WindowState>>().inner());
    if !state.is_service_page(&webview) {
        return None;
    }
    let mut dialog = app.dialog().file();
    if let Some(window) = app.get_webview_window(WINDOW_LABEL) {
        dialog = dialog.set_parent(&window);
    }
    let picked = async_runtime::spawn_blocking(move || dialog.blocking_pick_file())
        .await
        .ok()
        .flatten()?;
    let path = picked.into_path().ok()?;
    path.to_str().map(str::to_owned)
}

/// Opens an `http` or `https` address in the system's browser. Returns
/// `None`, or the refusal of any other address.
#[tauri::command]
async fn host_open_url(app: AppHandle, webview: Webview, url: String) -> Option<Value> {
    let state = Arc::clone(app.state::<Arc<WindowState>>().inner());
    let is_web = Url::parse(&url).is_ok_and(|parsed| HOST_URL_SCHEMES.contains(&parsed.scheme()));
    if !is_web || !state.is_service_page(&webview) {
        return Some(HostRefusal::UrlRefused { url }.to_body());
    }
    // A system with no browser opens nothing, and the page has no other way.
    let _ = app.opener().open_url(url, None::<&str>);
    None
}

/// Ends the window program at the service's page's request, as the tray's
/// Quit does. The service runs on.
#[tauri::command]
fn host_quit(app: AppHandle, webview: Webview) {
    let state = Arc::clone(app.state::<Arc<WindowState>>().inner());
    if state.is_service_page(&webview) {
        app.exit(0);
    }
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use super::*;

    #[test]
    fn a_start_that_is_no_existing_absolute_folder_is_ignored() {
        let scratch = tempfile::tempdir().unwrap();
        let folder = scratch.path().to_path_buf();
        let file = folder.join("file.txt");
        std::fs::write(&file, "x").unwrap();
        let text = |path: &std::path::Path| Some(path.to_str().unwrap().to_owned());
        assert_eq!(dialog_start(text(&folder)), Some(folder.clone()));
        assert_eq!(dialog_start(None), None);
        assert_eq!(dialog_start(Some(String::new())), None);
        assert_eq!(dialog_start(text(&file)), None);
        assert_eq!(dialog_start(text(&folder.join("missing"))), None);
        assert_eq!(dialog_start(Some("relative/folder".to_owned())), None);
        assert_eq!(dialog_start(Some(".".to_owned())), None);
    }
}
