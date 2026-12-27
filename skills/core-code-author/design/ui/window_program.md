# The window program

The window program is `gluono_gui`, the crate in `gluono/gui/` on Tauri 2. It shows
the service's page in a window, gives that page one host object, and puts
Gluono in the tray. The service it shows is the program `gluono serve`, which
the system's service manager starts at login. The page itself is
[window.md](window.md), and the API it calls is the service's.

## Two programs

| Rule | Reason |
| --- | --- |
| `gluono_gui` depends on the library `gluono`. `gluono` never depends on `gluono_gui` and links no web view. | git starts `gluono` on every credential request, on machines with no display ([repository_tree.md](../general/repository_tree.md)). |
| `gluono gui` starts `gluono_gui` from the directory of its own program, as a process that outlives it. A missing program is refused with `window_program_missing`. Under `--dev` it passes `--dev`, `GLUONO_DEV_ROOT`, `GLUONO_DEV_SERVICE_PORT` and `GLUONO_DEV_SERVICE_SPARE_PORTS`. | The two programs are installed side by side, and a checkout's window shows the checkout's service. |
| `gluono_gui` starts `gluono` from its own directory too, and reads the configuration through the library, with the roots of `cli::read_window_invocation`. | One set of roots and one port for both programs. |
| One copy runs per account: a second start shows the first copy's window and exits (`tauri-plugin-single-instance`). A second start with `--return` leaves the first copy's window as it is. Under `--dev` the program's identifier ends in `.dev`. | A checkout's window and an installed one then run side by side. |
| An install's request to quit ends the window program as the tray's **Quit** does: `SIGTERM`, or `SIGUSR2` at an upgrade, on Linux and macOS, and the word `quit` or `upgrade` on the pipe `\\.\pipe\gluono_quit_<pid>` on Windows. It follows the requests from its start, before its web view starts. At an upgrade's request the program first writes `window_hidden` in the state root when the window is hidden, and removes it when it is shown. | An install replaces the program's files, and starts the window again as it was ([packaging.md](../general/packaging.md), "A running Gluono at an upgrade and a removal"). |
| `gluono_gui --return` deletes `window_hidden` and starts with the window hidden when the file was there and the tray is up. Every other start deletes the file and shows the window. | A record that a failed upgrade leaves hides no window a person starts. |
| Closing the window hides it while the tray is up, and ends the window program without a tray. The tray's **Quit** ends the window program, and the service keeps running. | git needs the service whether a window is open or not. |
| The window program does not start at login. | The service is the part a login needs: git reaches it with no window open. |

## The window

The window opens at 440 by 760 pixels on the waiting screen, an empty page in
the page's background. It gets no narrower than 380 pixels and no shorter
than 480: the bar's three entries fit in 380 on every web view. The program then reaches this account's service and
shows `http://127.0.0.1:<port>/`, with the port `config.json` records as
`service_port`, else 23245.

1. It checks the service's lock `service.lock` of the state root
   ([files.md](../general/files.md)).
1. When the lock is free, it starts the service through the service manager
   when the service is registered, else as the detached process `gluono
   serve`, which outlives the window program and has no manager to restart
   it. On macOS and Windows a registration with start at login off counts
   as none here: launchd loads no disabled service, and Windows starts no
   `Run` value that its `StartupApproved` data turns off. Under `--dev` the start is always the detached
   process `gluono --dev serve`.
1. Once the lock is held at two checks in a row, 250 ms apart, it reads the
   port from `config.json` and probes it (`service::probe_service`).
1. When Gluono's service answers on the port, the window shows its page.
1. When another program answers there, the window shows the unreachable
   screen.
1. While nothing listens, or a program takes the connection and sends no
   whole answer within 1 s, it checks and probes every 250 ms for 20 s, then
   shows the unreachable screen.

The unreachable screen is one line, `service_unreachable` in the window's
language, and one button, **Try again**, drawn with `gluono/frontend/style.css`.
The button reaches the service again.

| Rule | Reason |
| --- | --- |
| The screens are served by the program on its own scheme: `gluono://localhost/` on Linux and macOS, `http://gluono.localhost/` on Windows, where WebView2 serves a custom scheme. | A screen needs no service, and a file on disk is a file a person can change. |
| The window navigates to the service's origin and to the screens alone. Every other navigation and every new window is refused. | The host object is given to one origin, and a page that moves elsewhere leaves it. |
| The service's origin is read again at each reach of the service. The host object and Tauri's capability `service_page` list every origin the service can have: its port when the window opened, 23245 and each spare port. | A service the window starts moves when its port is held, and its origin is then known only after its start. A program on another account's port is no origin the window navigates to. |
| The window takes the port from the lock and `config.json`, and never from the answer of a probe alone. | Another account's service answers `/api/version` as Gluono too, on the port of an account whose service is stopped. A check of the lock tells this account's service from it, and sends nothing. |
| A probe with no whole answer, a closed connection included, is no other program's answer. | The service binds its port before it accepts connections, and its first answer comes after its state is read from the cache. A machine busy after a login delays that answer past 1 s, and the window showed the unreachable screen while the service answered on its port. |
| The window's language and theme are read from `config.json` before the first screen, and fall back to the system's. | The screens appear before the service is reached. |

## The host

The program gives the page this object before the page's own scripts run:

```js
window.gluono_host = { request(method, path, body), pick_folder(start), pick_file(), open_url(url), quit() };
window.gluono_state = function (document) {};
```

- `request` sends one request to the service and resolves `{status, body}`.
  An unreachable service resolves `{status: 0, body: {code:
  "service_unreachable", parameters: {}}}`.
- `pick_folder` opens the system's folder dialog over the window and resolves
  a path, or `null`. The dialog opens at `start`, a folder path, when it is
  an existing absolute folder, and at the system's default place for any
  other value.
- `pick_file` opens the system's file dialog over the window and resolves
  a path, or `null`. It opens at the system's default place.
- `open_url` opens an http or https address in the system's browser and
  resolves `null`. Any other address resolves the body of `host_url_refused`.
- `quit` ends the window program, as the tray's **Quit** does, and the
  service runs on. The init dialog's **退出** calls it
  ([window.md](window.md), "Init").
- The page sets `gluono_state`. The program calls it with each state
  document, and at once with the latest one when the page sets it late.

| Rule | Reason |
| --- | --- |
| The object is defined on the service's origin alone. The script checks `location.origin`, and Tauri's capability `service_page` lets that origin alone call the five commands. | The service's page is the one page trusted with the machine key's use. |
| `request` takes `GET` with no body and `POST` with a JSON body. The path starts with `/api/`, and still does after the address is resolved: `/api/../x` is refused. Every other call resolves `{status: 0, body: {code: "host_request_refused", parameters: {method, path}}}`. | The page reaches the API and nothing else of the service. |
| The program reads the machine key from `secrets.json` at each request and sends it as the password of Basic authorization, user `gluono`. A key that cannot be read is left out, and the service returns 401. The program puts the key in no value it returns to the page, and in no log. | A key the page holds is a key any script of the page can read ([misc/config.md](../../misc/config.md), "Secrets"). |
| A response body that is not JSON reaches the page as `null`. | The page draws from JSON alone. |
| The commands reach Rust through Tauri's IPC, which works under the page's `default-src 'self'` policy. | The page's content security policy stays strict. |

## The stream

The program holds `GET /api/events` open with the machine key. The service
sends each state document as an event `state` with one `data:` line, and a
comment at least every 15 s.

| Rule | Reason |
| --- | --- |
| The stream is followed from the first reach of this account's service on. | The port the window reads before the reach can be another account's, and the stream sends the machine key. |
| A document is checked as JSON and handed to `gluono_state` whole, in the order it arrived. | The page draws from one whole document ([window.md](window.md), "One state, pushed"). |
| A stream that ends, fails or stays silent for 45 s is opened again after 2 s, for as long as the program runs. | A service restarted by its manager is followed with no action of the person's. |
| A stream that cannot be opened turns the service's page into the unreachable screen. A stream that opens again turns that screen back into the page. | A page drawn from a stopped service shows a state nobody holds, and **Try again** is the one action that helps. |
| The latest document is kept and handed again after each load of the page. | A reload draws at once, before the next document. |

## The tray

The tray icon has a menu of **Open** and **Quit**, in the window's
language. A press of the icon's left button shows the window, on the
systems that report one. On Linux the tray needs the AppIndicator library.
Without it the program runs with no tray, and closing the window ends the
program.

## The service's registration

The service is registered with the account's own service manager, and its
start at login is that manager's on and off.

| System | Manager | Registration | On and off | Start | Removal |
| --- | --- | --- | --- | --- | --- |
| Linux | systemd, user manager | `~/.config/systemd/user/gluono.service` (`$XDG_CONFIG_HOME` first) | `systemctl --user enable` and `disable` | `systemctl --user start` | `stop`, `disable`, delete, `daemon-reload` |
| macOS | launchd, domain `gui/<uid>` | `~/Library/LaunchAgents/com.gluono.service.plist` | `launchctl enable` and `disable` | `bootstrap`, or `kickstart` when loaded | `bootout`, delete |
| Windows | the account's `Run` key, which Windows starts at its log on | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` | the value `Gluono` of `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run`, as Windows' Settings writes it, through `reg` | the value's command, started detached | `taskkill` of the `gluono` or `gluonow` that listens on the port, then both values deleted |

The unit files are templates in `gluono/core/data/services/`. The pure
`platforms::ServiceUnitRenderer` fills in the program's path, and on Windows
renders the `Run` value's command line. `Platform::register_service` and the functions beside it apply
the result, and every manager runs through `system/`.

| Rule | Reason |
| --- | --- |
| The manager restarts the service after a crash and after nothing else: `Restart=on-abnormal`, and `KeepAlive` with `Crashed`. | A service that exits because another copy holds the port is not started again in a loop. |
| On Windows the service's registration is the account's `Run` value, and no scheduled task. | Microsoft Defender flagged and quarantined `gluono.exe` as `Behavior:Win32/Persistence.A!ml` in 3 of 13 installs from the MSI that registered a scheduled task, and in 0 of 9 that wrote the `Run` value. |
| On Windows the `Run` value is `"<install folder>\gluonow.exe" serve`, which Windows starts at the account's log on, in its session, as the account, with no time limit. `gluonow.exe` is `gluono.exe` linked for the Windows subsystem, and the pair is named as `python.exe` and `pythonw.exe` are. | A console program started at log on opens a window, and a windowed program started with pipes and no console loses its pipes, so one program cannot be both. A terminal, a script and git, which runs `gluono.exe credential` with pipes, take `gluono.exe`. |
| On Windows a detached start, the service's and the window program's, is `Start-Process` of the program run by `powershell -NoProfile -NonInteractive`, which exits once the program has started. `system::run_launcher` runs it with `CREATE_NO_WINDOW` and stops it after 30 s. | A program the standard library starts receives a copy of every handle its caller lets a child inherit, the pipe of `gluono init \| more` among them, and the reader of that pipe then waits until the service exits. `Start-Process` starts the program through the shell, which hands it no handle of `powershell`. The standard library's switch for inheritance is unstable in the pinned toolchain, and `gluono` forbids `unsafe`. |
| On Windows every start of the service starts `gluonow.exe`: the `Run` value at log on, the window program, and `gluono init`. `Platform::service_program` names it beside `gluono.exe`. `gluono serve` typed in a terminal runs `gluono.exe`, with its lines in the terminal. A service that `gluono init` or `gluono serve` starts in a session of OpenSSH's server ends when the session closes, and the `Run` value starts it at the account's next log on. | A service started apart from the log on opens no console either. OpenSSH's server ends every process of a session at its close. |
| `gluonow.exe` prints nothing, whatever its command. What `gluonow.exe serve` prints is in `service.log` as well, its refusal at the start among it ([lfs.md](../repository/lfs.md), "The log"). | A windowed program has no standard output or error, as `pythonw.exe` has none. |
| On Windows every program Gluono runs and reads, git and `reg` among them, runs with `CREATE_NO_WINDOW`. A program run on the person's terminal, the package manager's install, keeps the terminal. | A console program that `gluonow.exe` or the window program starts opens a console window of its own, since neither has a console to lend it. |
| On Windows a service that did not quit at `gluono deinit`'s request is stopped with the registration's removal: the `gluono` or `gluonow` process of this account that listens on `127.0.0.1` at the account's port. `netstat -ano` names the listener's process, a query of PowerShell names its program and its owner's SID from `Win32_Process`, the owner must be the SID `whoami /user` reads from this process's token, and `taskkill` ends it. In a session of OpenSSH's server of an account outside Administrators, Windows refuses the query, and that service keeps running. | Windows keeps no handle of what a `Run` value starts, so the listener is the service, whoever started it: the log on, the window program or `gluono serve` in a terminal. Another account's service can listen on the port of an account whose service is stopped. The account's name from `USERDOMAIN` and `USERNAME` is wrong in a session of OpenSSH's server, and a filter by that name matches no process. Windows lets such a session query no process through WMI, and `tasklist` and `taskkill` use WMI too. |
| An account with no session of its service manager, systemd's user manager or launchd's GUI domain, gets no registration. `gluono init` starts the service once, a start at login set on is refused with `service_manager_missing`, and after a restart nothing starts the service until the person runs `gluono serve`. | A container, a system without systemd, an account entered by `su` or ssh alone has no such session, and git setup works with the service started by hand. |
| `--dev` registers nothing. | A checkout changes nothing outside `gluono_dev_root/` ([development.md](../general/development.md)). |

## Init and deinit

`gluono init`, after git setup ([git_setup.md](../general/git_setup.md)):

1. It prints the registration's place with the rendered unit as `+` and
   `-` lines, and the start at login's place with `enabled` or
   `disabled`, from `is_start_at_login` of `config.json`
   ([git_setup.md](../general/git_setup.md), "The plan").
1. It writes the registration and turns start at login on or off, each
   when the plan changes it.
1. When this account's service does not hold its lock, it starts the
   service as the window program does.

The window's **初始化** ([window.md](window.md), "Init") is the action
`init` of the service: the same plan and the same apply, as a job of the
service. The service that applies it holds its lock, so it keeps serving
and nothing is started, as `gluono init` does when the service runs. The
plan names the console program `gluono.exe` on Windows, also when
`gluonow.exe` runs the service (`Platform::console_program`).

A `service_manager_missing` refusal in the second step writes no
registration. The init starts the service as in the third step, prints
that it runs now and does not start at login on this machine, with the
refusal, and exits 0.

`gluono deinit` prints the registration it removes with the rest. When
this account's service holds its lock, the deinit first sends the process
the lock's holder recorded in `service.pid` ([files.md](../general/files.md))
the request to quit a removal sends ([packaging.md](../general/packaging.md),
"A running Gluono at an upgrade and a removal"): `SIGTERM` on Linux and
macOS, the word `quit` on the pipe `\\.\pipe\gluono_quit_<pid>` on Windows.
It waits up to 35 s for the lock's release, the service's own 30 s for
running requests and 5 s to exit ([lfs.md](../repository/lfs.md), "Starting
and stopping"). A pipe that refuses this account is another account's
service, which is not asked. Then it stops what did not quit and removes the
registration. The deinit asks no window to quit: the window program keeps
running and finds no service. A registration it cannot
reach for `service_manager_missing` stays: the deinit removes git setup,
prints the refusal and exits 1. A service that cannot be stopped keeps
running, and its registration is removed all the same: the deinit prints
`failure.service_stop` and exits 1. With no registration, the deinit
asks the service the same way when this account's service holds its lock,
and when it did not quit it ends the `gluono` of this account that listens
on `127.0.0.1` at the account's port: on Linux the one whose socket
`/proc/net/tcp` names and whose `status` has this account's user id, on
macOS the one `lsof -u <uid>` names, each ended by the shell's `kill`. A service it cannot stop prints
`failure.service_process_stop` and exits 1. `gluono settings show` prints the
registration's place and whether it starts at login, or `none`, with the
missing service manager when the account has none.

## Where each part is checked

| Part | Check |
| --- | --- |
| The rendered units | Unit tests of `service_unit.rs`, as text. |
| The registration on each system | Unit tests in `platforms/` against a fake `systemctl`, `launchctl` and `reg`: registered, on, off, read back, removed, removed twice, no session. The stop of a service with none against a fake process directory, `lsof` and shell. |
| A real init and deinit | `packaging/lab/install_check.sh`, in a container with systemd and in one without. `packaging/ci/service_check.sh` on each CI runner. |
| The deinit's request to quit | Unit tests of `service_quit.rs` against a held lock, and of the pipe's delivery in `platforms/windows.rs`. `packaging/lab/deinit_check.sh`: the tar on Ubuntu 22.04 with systemd and without, idle and during a push of 20 MB and of 300 MB. |
| The host and the stream, with no web view | Unit tests of `host_request.rs` and `service_events.rs` against a local server. |
| The window in WebKitGTK | `gluono/gui/tests/window.rs` against a fake service, under a virtual display in the container of `packaging/lab/gui_check.sh`. |
| The real page in the window | The step `page` of `packaging/lab/gui_check.sh`: `gluono_gui` against `gluono --dev serve`, its storage row, `set_theme` from the page, and a pushed document (`packaging/lab/gui/page_session.sh`). |
