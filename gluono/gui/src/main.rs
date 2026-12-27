//! Gluono's window program: the page the service serves, in the system's
//! web view, and the tray. `gluono gui` starts it.

// The program opens a window and no console on Windows.
#![windows_subsystem = "windows"]

mod constants;
mod entry;
mod errors;
mod host_request;
mod platforms;
mod screen;
mod service_events;
mod service_start;
mod tray;
mod window;
mod window_return;
mod window_words;

fn main() -> std::process::ExitCode {
    entry::entry()
}
