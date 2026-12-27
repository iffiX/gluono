//! Every constant of the crate `gluono_gui`.

use std::time::Duration;

// --- window ---

/// The label of the one window.
pub const WINDOW_LABEL: &str = "main";

/// The window's title.
pub const WINDOW_TITLE: &str = "Gluono";

/// The window's width when it opens, in logical pixels.
pub const WINDOW_WIDTH: f64 = 440.0;

/// The window's height when it opens, in logical pixels.
pub const WINDOW_HEIGHT: f64 = 760.0;

/// The narrowest the window gets, in logical pixels.
pub const WINDOW_MIN_WIDTH: f64 = 380.0;

/// The shortest the window gets, in logical pixels.
pub const WINDOW_MIN_HEIGHT: f64 = 480.0;

/// The ending of the application's identifier under `--dev`. A checkout's
/// window then runs beside an installed one.
pub const WINDOW_DEV_IDENTIFIER_SUFFIX: &str = ".dev";

/// The folder of the web view's data in the cache root.
pub const WINDOW_WEBVIEW_DIR_NAME: &str = "webview";

/// The argument that runs the window program against the `--dev` root.
pub const WINDOW_DEV_ARGUMENT: &str = "--dev";

/// The argument of the start of a window that an upgrade asked to quit. It
/// starts hidden when the state root holds `WINDOW_HIDDEN_FILE_NAME`.
pub const WINDOW_RETURN_ARGUMENT: &str = "--return";

/// The file in the state root of a window that was hidden when an upgrade
/// asked it to quit.
pub const WINDOW_HIDDEN_FILE_NAME: &str = "window_hidden";

// --- screen ---

/// The URI scheme of the window program's own screens.
pub const SCREEN_SCHEME: &str = "gluono";

/// The path of the screen shown while the service is being reached.
pub const SCREEN_WAITING_PATH: &str = "/";

/// The path of the screen of a service that does not answer.
pub const SCREEN_UNREACHABLE_PATH: &str = "/unreachable";

/// The path the unreachable screen's button navigates to. The window program
/// cancels the navigation and reaches the service again.
pub const SCREEN_RETRY_PATH: &str = "/retry";

/// The template of the window program's screens.
pub const SCREEN_TEMPLATE: &str = include_str!("../data/screen.html");

/// The page's style sheet, which the screens use.
pub const SCREEN_STYLE: &str = include_str!("../../frontend/style.css");

// --- host ---

/// The script the window program gives the service's page before the
/// page's own scripts run. `{origins}` is the list of the origins the service
/// can have.
pub const HOST_SCRIPT: &str = include_str!("../data/host.js");

/// The start of every path a page's request may name.
pub const HOST_API_PREFIX: &str = "/api/";

/// The stream of state documents.
pub const HOST_EVENTS_PATH: &str = "/api/events";

/// The event of the stream that carries a state document.
pub const HOST_STATE_EVENT: &str = "state";

/// How long a connection to the service takes before a request fails.
pub const HOST_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// How long a page's request to the service takes before it fails.
pub const HOST_REQUEST_TIMEOUT: Duration = Duration::from_secs(120);

/// How long the stream waits for its next line before it connects again.
/// The service sends a line at least every 15 seconds.
pub const HOST_EVENTS_SILENCE_MAX: Duration = Duration::from_secs(45);

/// The pause before the stream connects again after it ended.
pub const HOST_EVENTS_RECONNECT_PAUSE: Duration = Duration::from_secs(2);

/// The identifier of the capability that lets the service's page call the
/// host's commands.
pub const HOST_CAPABILITY_ID: &str = "service_page";

/// The permissions of the host's five commands, as `tauri-build` names
/// them.
pub const HOST_PERMISSIONS: [&str; 5] = [
    "allow-host-request",
    "allow-host-pick-folder",
    "allow-host-pick-file",
    "allow-host-open-url",
    "allow-host-quit",
];

/// The schemes `open_url` opens.
pub const HOST_URL_SCHEMES: [&str; 2] = ["http", "https"];

// --- service ---

/// How long the window program waits for the service it started to answer.
pub const SERVICE_START_WAIT: Duration = Duration::from_secs(20);

/// The pause between two probes of a service that is starting.
pub const SERVICE_PROBE_STEP: Duration = Duration::from_millis(250);

/// How long one probe of the service waits for its answer.
pub const SERVICE_PROBE_TIMEOUT: Duration = Duration::from_secs(1);

// --- tray ---

/// The tray icon's identifier.
pub const TRAY_ID: &str = "main";

/// The menu item that shows the window.
pub const TRAY_OPEN_ID: &str = "open";

/// The menu item that ends the window program.
pub const TRAY_QUIT_ID: &str = "quit";
