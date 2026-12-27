//! moonlet desktop app: a thin Tauri shell around `moonletd`. It owns no
//! sessions; it connects to daemons, relays RPCs and events, and streams
//! PTY output to the webview over a binary channel.

mod attach;
mod attachment;
mod boot_item;
mod design_download;
mod design_render;
mod design_scheme;
mod host_tokens;
mod hosts;
#[cfg(target_os = "macos")]
mod isolation;
mod login_item;
mod native_menu;
mod remote;
mod secrets;
mod shared;
mod trackers;
mod webview_data;

use std::sync::Arc;

use hosts::{HostEntry, HostManager};
use moonlet_proto::{RpcError, TerminalId};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{Manager, State};

type Hosts<'a> = State<'a, Arc<HostManager>>;

fn err(e: impl std::fmt::Display) -> RpcError {
    RpcError::new("failed", format!("{e:#}"))
}

#[tauri::command]
fn host_list(hosts: Hosts) -> Vec<HostEntry> {
    hosts.list()
}

/// Pairs with a host over the tailnet (X57): `addrs` from a pasted link, or
/// none to look up `name`.
#[tauri::command]
async fn host_pair(
    hosts: Hosts<'_>,
    name: String,
    addrs: Option<Vec<String>>,
    code: String,
) -> Result<HostEntry, RpcError> {
    hosts::pair_tailnet(&hosts, &name, addrs, &code).await
}

#[tauri::command]
fn host_add(hosts: Hosts, id: String) -> Result<HostEntry, RpcError> {
    let id = id.trim().to_string();
    if !hosts::valid_host_name(&id) {
        return Err(RpcError::new(
            "invalid_params",
            "not a valid SSH host alias",
        ));
    }
    Ok(hosts.add(&id, true))
}

#[tauri::command]
async fn host_remove(hosts: Hosts<'_>, id: String) -> Result<(), RpcError> {
    hosts.remove(&id).await
}

/// Makes a host this Mac's central host, or with `None` clears it (X41).
#[tauri::command]
async fn host_set_central(hosts: Hosts<'_>, id: Option<String>) -> Result<Value, RpcError> {
    hosts.set_central(id.as_deref()).await
}

#[tauri::command]
fn host_reconnect(hosts: Hosts, id: String) -> Result<(), RpcError> {
    hosts.reconnect(&id)
}

/// The version of this app's bundle on disk (X69); none for a dev build.
#[tauri::command]
fn bundle_version() -> Option<String> {
    moonlet_core::bundle::this_version()
}

/// Updates a tailnet host to `version` (X69).
#[tauri::command]
async fn host_update(hosts: Hosts<'_>, id: String, version: String) -> Result<moonlet_proto::types::DaemonUpdated, RpcError> {
    hosts.update(&id, &version).await
}

/// Restarts a tailnet host's daemon, keeping its sessions (X120).
#[tauri::command]
async fn host_restart(hosts: Hosts<'_>, id: String) -> Result<moonlet_proto::types::DaemonRestarted, RpcError> {
    hosts.restart(&id).await
}

/// Registers the binary channel that receives this host's PTY output.
#[tauri::command]
fn host_subscribe(
    hosts: Hosts,
    host: String,
    channel: Channel<InvokeResponseBody>,
) -> Result<(), RpcError> {
    let h = hosts.get(&host)?;
    hosts::send_output(&h, channel);
    Ok(())
}

#[tauri::command]
async fn rpc(
    hosts: Hosts<'_>,
    host: String,
    method: String,
    params: Option<Value>,
) -> Result<Value, RpcError> {
    let h = hosts.get(&host)?;
    h.request(&method, params.unwrap_or(Value::Null)).await
}

#[tauri::command]
fn send_input(
    hosts: Hosts,
    host: String,
    session: TerminalId,
    data: String,
) -> Result<(), RpcError> {
    hosts.get(&host)?.input(session, data.into_bytes())
}

/// The bytes of an image the user picked to attach (X29).
#[tauri::command]
async fn read_image(path: String) -> Result<tauri::ipc::Response, RpcError> {
    let bytes = tauri::async_runtime::spawn_blocking(move || attach::read_image(&path))
        .await
        .map_err(err)?
        .map_err(err)?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Forwards a sign-in callback port to a remote host while an MCP server
/// signs in, and removes the forward after (X29).
#[tauri::command]
async fn ssh_forward(host: String, bind: String, port: u16, open: bool) -> Result<(), RpcError> {
    if host == hosts::LOCAL {
        return Ok(());
    }
    remote::forward(&host, &bind, port, open).await.map_err(err)
}

#[tauri::command]
fn ssh_hosts() -> Vec<String> {
    remote::ssh_config_hosts()
}

#[tauri::command]
async fn remote_install(
    app: tauri::AppHandle,
    hosts: Hosts<'_>,
    host: String,
) -> Result<remote::InstallResult, RpcError> {
    let resources = app.path().resource_dir().ok();
    let result = remote::install(&host, resources).await.map_err(err)?;
    hosts.reconnect(&host)?;
    Ok(result)
}

#[derive(serde::Serialize)]
struct OpenTarget {
    id: &'static str,
    label: &'static str,
}

const APPS: &[(&str, &str, &str)] = &[
    ("cursor", "Cursor", "Cursor"),
    ("vscode", "VS Code", "Visual Studio Code"),
    ("zed", "Zed", "Zed"),
    ("xcode", "Xcode", "Xcode"),
    ("iterm", "iTerm", "iTerm"),
    ("ghostty", "Ghostty", "Ghostty"),
    ("terminal", "Terminal", "Terminal"),
];

fn app_installed(bundle: &str) -> bool {
    [
        "/Applications",
        "/System/Applications/Utilities",
        "/Applications/Utilities",
    ]
    .iter()
    .map(std::path::PathBuf::from)
    .chain(dirs::home_dir().map(|h| h.join("Applications")))
    .any(|d| d.join(format!("{bundle}.app")).exists())
}

#[tauri::command]
fn open_targets() -> Vec<OpenTarget> {
    let mut v = vec![OpenTarget {
        id: "finder",
        label: "Finder",
    }];
    v.extend(
        APPS.iter()
            .filter(|(_, _, b)| app_installed(b))
            .map(|(id, label, _)| OpenTarget { id, label }),
    );
    v
}

/// Percent-encodes everything but unreserved characters (and `/` in paths).
fn url_escape(s: &str, keep_slash: bool) -> Result<String, RpcError> {
    if s.is_empty() {
        return Err(RpcError::new("invalid_params", "empty URL component"));
    }
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) || (keep_slash && b == b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(out)
}

fn url_path(path: &str) -> Result<String, RpcError> {
    if !path.starts_with('/') {
        return Err(RpcError::new("invalid_params", "remote path must be absolute"));
    }
    url_escape(path, true)
}

/// What `open` is given to open `path` in `target`. Remote paths open
/// through the editor's SSH remote support where it has one. A local app
/// gets `root` before `path`: Zed then opens `path` in that worktree's
/// window, not in whichever window is in front.
fn open_args(target: &str, path: &str, host: Option<&str>, root: Option<&str>) -> Result<Vec<String>, RpcError> {
    let remote = host.filter(|h| *h != hosts::LOCAL);
    Ok(match (target, remote) {
        ("finder", None) => vec![path.to_string()],
        ("reveal", None) => vec!["-R".to_string(), path.to_string()],
        (app @ ("vscode" | "cursor"), Some(h)) => {
            vec![format!("{app}://vscode-remote/ssh-remote+{}{}", url_escape(h, false)?, url_path(path)?)]
        }
        (_, Some(_)) => {
            return Err(RpcError::new(
                "unsupported",
                "this app cannot open remote folders",
            ));
        }
        (t, None) => {
            let bundle = APPS
                .iter()
                .find(|(id, _, _)| *id == t)
                .map(|(_, _, b)| *b)
                .ok_or_else(|| RpcError::new("invalid_params", "unknown app"))?;
            ["-a", bundle].into_iter().chain(root).chain([path]).map(String::from).collect()
        }
    })
}

/// Opens a session's folder or file in another app (`open_args`).
#[tauri::command]
fn open_in(target: String, path: String, host: Option<String>, root: Option<String>) -> Result<(), RpcError> {
    let args = open_args(&target, &path, host.as_deref(), root.as_deref())?;
    let status = std::process::Command::new("open").args(&args).status().map_err(err)?;
    if !status.success() {
        return Err(RpcError::new(
            "failed",
            format!("open exited with {status}"),
        ));
    }
    Ok(())
}

/// Keeps a file a channel's post carries in the user's temporary folder and
/// opens it, or shows it in Finder when its kind could run something (X146).
#[tauri::command]
async fn open_attachment(name: String, sha256: String, parts: Vec<String>) -> Result<&'static str, RpcError> {
    tauri::async_runtime::spawn_blocking(move || {
        let at = attachment::keep(&std::env::temp_dir().join("moonlet-attachments"), &name, &sha256, &parts).map_err(err)?;
        // By the name it was kept under, which is the one the system goes by.
        let opens = at.file_name().and_then(|n| n.to_str()).is_some_and(attachment::opens);
        let path = at.to_string_lossy().into_owned();
        open_in(if opens { "finder" } else { "reveal" }.into(), path, None, None)?;
        Ok(if opens { "opened" } else { "shown" })
    })
    .await
    .map_err(err)?
}

/// Starts the daemon at login, or stops doing so: through the bundled login
/// item (X56), or in builds without one through the bundled
/// `moonletd service install|uninstall|status` (S1b).
#[tauri::command]
async fn daemon_service(action: String) -> Result<Value, RpcError> {
    if !["install", "uninstall", "status"].contains(&action.as_str()) {
        return Err(RpcError::new("invalid_params", "unknown action"));
    }
    if login_item::bundled() {
        let service = tokio::task::spawn_blocking(move || match action.as_str() {
            "install" => login_item::set(true),
            "uninstall" => login_item::set(false),
            _ => Ok(login_item::status()),
        })
        .await
        .map_err(err)?
        .map_err(err)?;
        return serde_json::to_value(service).map_err(err);
    }
    let moonletd = hosts::sibling_binary("moonletd").map_err(err)?;
    let out = tokio::process::Command::new(&moonletd)
        .args(["service", &action])
        .output()
        .await
        .map_err(err)?;
    if !out.status.success() {
        return Err(RpcError::new(
            "failed",
            String::from_utf8_lossy(&out.stderr).trim().to_string(),
        ));
    }
    let status = tokio::process::Command::new(&moonletd)
        .args(["service", "status"])
        .output()
        .await
        .map_err(err)?;
    if !status.status.success() {
        return Err(RpcError::new(
            "failed",
            String::from_utf8_lossy(&status.stderr).trim().to_string(),
        ));
    }
    let status: Value = serde_json::from_slice(&status.stdout).map_err(err)?;
    serde_json::to_value(login_item::Service::from_moonletd(&status).map_err(err)?).map_err(err)
}

/// Restarts this Mac's daemon with the bundled `moonletd restart` (X97):
/// a handoff that keeps terminals, or with `force` a new daemon in place of
/// a stuck one. `not_responding` when only a force restart can do it. The
/// local host reconnects right away instead of waiting for its backoff.
#[tauri::command]
async fn restart_daemon(hosts: Hosts<'_>, force: bool) -> Result<(), RpcError> {
    let moonletd = hosts::sibling_binary("moonletd").map_err(err)?;
    let mut cmd = tokio::process::Command::new(&moonletd);
    cmd.arg("restart");
    if force {
        cmd.arg("--force");
    }
    let out = cmd.output().await.map_err(err)?;
    restart_result(out.status.code(), &String::from_utf8_lossy(&out.stderr))?;
    hosts.reconnect(hosts::LOCAL)
}

/// What `moonletd restart` exiting with `code` means to the webview (X97):
/// 3, moonletd's `STUCK`, is `not_responding`, so the app offers a force
/// restart; any other failure is `failed`. `None` is a signal.
fn restart_result(code: Option<i32>, stderr: &str) -> Result<(), RpcError> {
    let message = stderr.trim();
    match code {
        Some(0) => Ok(()),
        Some(3) => Err(RpcError::new("not_responding", message)),
        Some(n) => Err(RpcError::new("failed", format!("moonletd restart failed (exit {n}): {message}"))),
        None => Err(RpcError::new("failed", format!("moonletd restart failed (killed by a signal): {message}"))),
    }
}

/// Starts moonletd at system start, before login, or stops doing so
/// (X113): `install`, `repair`, `uninstall` or `status`. Only for builds
/// with the login item, which takes over at login.
#[tauri::command]
async fn daemon_boot(action: String) -> Result<Value, RpcError> {
    if !["install", "repair", "uninstall", "status"].contains(&action.as_str()) {
        return Err(RpcError::new("invalid_params", "unknown action"));
    }
    if !login_item::bundled() {
        return Err(RpcError::new("unsupported", "only an installed moonlet starts moonletd at system start"));
    }
    let status = tokio::task::spawn_blocking(move || boot_item::set(&action))
        .await
        .map_err(err)?
        .map_err(err)?;
    serde_json::to_value(status).map_err(err)
}

/// Opens System Settings › Login Items, where the user allows the login
/// item again after switching it off there (X56).
#[tauri::command]
fn open_login_items() {
    login_item::open_settings();
}

/// Webview warnings and errors, mirrored into the app log for diagnostics.
#[tauri::command]
fn log_js(level: String, message: String) {
    let message: String = message.chars().take(2000).collect();
    match level.as_str() {
        "error" => tracing::error!(target: "webview", "{message}"),
        _ => tracing::warn!(target: "webview", "{message}"),
    }
}

/// macOS system sounds the app may play. Must match `SYSTEM_SOUNDS` in
/// src/lib/sounds.ts.
const SOUNDS: &[&str] = &[
    "Basso",
    "Blow",
    "Bottle",
    "Frog",
    "Funk",
    "Glass",
    "Hero",
    "Morse",
    "Ping",
    "Pop",
    "Purr",
    "Sosumi",
    "Submarine",
    "Tink",
];

/// The file for an allowlisted sound name. The name comes from the webview,
/// so anything else is rejected rather than joined into a path.
fn sound_path(name: &str) -> Result<String, RpcError> {
    if !SOUNDS.contains(&name) {
        return Err(RpcError::new("invalid_params", "unknown sound"));
    }
    Ok(format!("/System/Library/Sounds/{name}.aiff"))
}

/// Plays an alert sound when an agent finishes or needs the user (X10).
#[tauri::command]
async fn play_sound(name: String) -> Result<(), RpcError> {
    let path = sound_path(&name)?;
    if cfg!(target_os = "macos") {
        // Waiting reaps the child so finished players don't linger as zombies.
        let status = tokio::process::Command::new("afplay")
            .arg(path)
            .status()
            .await
            .map_err(err)?;
        if !status.success() {
            return Err(RpcError::new(
                "failed",
                format!("afplay exited with {status}"),
            ));
        }
    }
    Ok(())
}

/// The `latest` release in npm's dist-tags for Claude Code (X36).
fn latest_from_dist_tags(body: &str) -> Option<String> {
    let tags: Value = serde_json::from_str(body).ok()?;
    Some(tags.get("latest")?.as_str()?.to_string())
}

/// The newest Claude Code release (X36). Asked here, not in the webview,
/// so the CSP stays closed to the network.
#[tauri::command]
async fn claude_latest_version() -> Result<String, RpcError> {
    // reqwest comes with the updater plugin, which installs the same provider.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .user_agent(concat!("moonlet/", env!("CARGO_PKG_VERSION")))
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(err)?;
    let body = client
        .get("https://registry.npmjs.org/-/package/@anthropic-ai/claude-code/dist-tags")
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(err)?
        .text()
        .await
        .map_err(err)?;
    latest_from_dist_tags(&body).ok_or_else(|| err("npm did not name a latest Claude Code"))
}

/// The branch of a session started from a task (X44, X46): the template
/// (the tracker's default when absent) filled in and cut to `max_len`.
#[tauri::command]
fn task_branch_name(
    kind: moonlet_trackers::TrackerKind,
    template: Option<String>,
    key: String,
    title: String,
    number: Option<u64>,
    max_len: Option<usize>,
    user: Option<String>,
    issue_type: Option<String>,
) -> String {
    use moonlet_trackers::branch;
    let vars = branch::BranchVars {
        key: &key,
        title: &title,
        number,
        user: user.as_deref().unwrap_or(""),
        issue_type: issue_type.as_deref().unwrap_or(""),
    };
    branch::task_branch(kind, template.as_deref(), &vars, max_len)
}

fn trackers_path() -> std::path::PathBuf {
    moonlet_core::paths::home().join("trackers.toml")
}

/// `trackers.toml`, or the defaults when there is none (X44).
fn read_trackers(path: &std::path::Path) -> Result<moonlet_trackers::config::TrackersConfig, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => moonlet_trackers::config::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes `trackers.toml` whole, through a temp file so a crash never leaves half of it.
fn write_trackers(path: &std::path::Path, config: &moonlet_trackers::config::TrackersConfig) -> Result<(), String> {
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, moonlet_trackers::config::to_toml(config)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The app's tracker settings (X44).
#[tauri::command]
fn trackers_config() -> Result<moonlet_trackers::config::TrackersConfig, RpcError> {
    read_trackers(&trackers_path()).map_err(err)
}

#[tauri::command]
fn trackers_save(config: moonlet_trackers::config::TrackersConfig) -> Result<(), RpcError> {
    let _ = moonlet_core::paths::ensure_private_dir(&moonlet_core::paths::home());
    write_trackers(&trackers_path(), &config).map_err(err)
}

/// A key or issue URL pasted into the link dialog (X46), or null.
#[tauri::command]
fn task_parse_pasted(input: String) -> Value {
    moonlet_trackers::refs::parse_pasted(&input)
        .and_then(|p| serde_json::to_value(p).ok())
        .unwrap_or(Value::Null)
}

#[tauri::command]
fn app_info() -> Value {
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "protocol": moonlet_proto::PROTOCOL_VERSION,
        "home": dirs::home_dir().map(|h| h.display().to_string()),
    })
}

/// Whether the app starts in the background: on macOS, not activated at
/// launch, so it neither comes to the front nor takes focus. Only an e2e build
/// that the e2e harness starts does, which it tells by setting the WebDriver
/// port (X12); every other start keeps Tauri's default.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn starts_in_background(e2e_build: bool, webdriver_port: Option<&std::ffi::OsStr>) -> bool {
    e2e_build && webdriver_port.is_some_and(|p| !p.is_empty())
}

/// Whether this start is in the background, from the build and its environment.
#[cfg(target_os = "macos")]
fn in_background() -> bool {
    starts_in_background(cfg!(feature = "e2e"), std::env::var_os("TAURI_WEBDRIVER_PORT").as_deref())
}

/// The main window, as `tauri.conf.json` describes it. It is made here
/// (`"create": false` there) because on macOS its webview needs site
/// isolation from its first load to run each design card in its own web
/// process (X64). Site isolation is on unless `isolation::SWITCH` turns it
/// off (ADR 0013); a WebKit without the feature gets the window as before.
fn main_window(app: &tauri::App) -> tauri::Result<tauri::WebviewWindow> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()
        .unwrap_or_default();
    let builder = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?;
    #[cfg(target_os = "macos")]
    let builder = if isolation::wanted(std::env::var_os(isolation::SWITCH).as_deref()) {
        match isolation::configuration() {
            Ok(webview) => builder.with_webview_configuration(webview),
            Err(why) => {
                tracing::warn!("design cards share the window's web process: {why}");
                builder
            }
        }
    } else {
        builder
    };
    #[cfg(target_os = "macos")]
    if in_background() {
        // Before it shows: WebKit looks at the setting only then.
        let window = builder.visible(false).build()?;
        draw_while_covered(&window)?;
        window.show()?;
        return Ok(window);
    }
    builder.build()
}

/// Keeps `window` drawing while other windows cover it, as they do an e2e
/// run's (X12): WebKit otherwise takes it for hidden and stops its animation
/// frames, so the terminal and the editor stay blank.
#[cfg(target_os = "macos")]
fn draw_while_covered(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{msg_send, sel};
    window.with_webview(|webview| {
        let view: *mut AnyObject = webview.inner().cast();
        // SAFETY: `inner` is the window's live WKWebView, and this runs on the
        // main thread. The private setter takes a BOOL, and is sent only once
        // the view says it answers it.
        unsafe {
            let settable: bool = msg_send![view, respondsToSelector: sel!(_setWindowOcclusionDetectionEnabled:)];
            if settable {
                let _: () = msg_send![view, _setWindowOcclusionDetectionEnabled: Bool::NO];
            } else {
                tracing::warn!("WebKit cannot draw a covered window: keep the e2e window in view");
            }
        }
    })
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("MOONLET_LOG")
                .unwrap_or_else(|_| "info".into()),
        )
        .try_init();
    // Before anything creates ~/.moonlet (X27).
    moonlet_core::paths::migrate_legacy_home();
    let context = tauri::generate_context!();
    // Before the window opens and creates its own, empty storage (X27).
    webview_data::carry_over(&context.config().identifier);
    let builder = tauri::Builder::default();
    // Only `pnpm e2e:build` turns this on (X12).
    #[cfg(feature = "e2e")]
    let builder = builder
        .plugin(tauri_plugin_wdio_webdriver::init())
        .plugin(tauri_plugin_wdio::init());
    // An e2e run leaves the app the user works in at the front: Tauri would
    // otherwise activate this one at launch, over whichever is active.
    #[cfg(target_os = "macos")]
    let builder = if in_background() { builder.activate_ignoring_other_apps(false) } else { builder };
    // Only release builds update themselves (X35): a dev or e2e build has no
    // bundle to replace and must not pick up a published release.
    #[cfg(not(debug_assertions))]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // Design systems' and designs' files for their sandboxed frames (X65).
        .register_asynchronous_uri_scheme_protocol("moonlet-design", |ctx, req, responder| {
            let (app, url) = (ctx.app_handle().clone(), req.uri().to_string());
            tauri::async_runtime::spawn(async move {
                responder.respond(design_scheme::serve(&app, &url).await);
            });
        })
        // The hidden window that renders design cards goes with the main
        // window, so closing it still quits the app (X64).
        .on_window_event(|window, event| {
            if window.label() == "main"
                && matches!(event, tauri::WindowEvent::Destroyed)
                && let Some(render) = window.app_handle().get_webview_window(design_render::LABEL)
            {
                let _ = render.destroy();
            }
        })
        .setup(|app| {
            main_window(app)?;
            app.manage(Arc::new(design_render::Renderer::default()));
            let hosts = HostManager::new(app.handle().clone());
            app.manage(hosts);
            if let Some(window) = app.get_webview_window("main") {
                native_menu::hide(&window);
            }
            if login_item::bundled() {
                std::thread::spawn(login_item::launch);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            design_download::design_download,
            open_attachment,
            host_pair,
            host_list,
            host_add,
            host_remove,
            host_set_central,
            host_reconnect,
            host_update,
            host_restart,
            bundle_version,
            host_subscribe,
            rpc,
            send_input,
            ssh_hosts,
            read_image,
            ssh_forward,
            remote_install,
            open_targets,
            open_in,
            daemon_service,
            daemon_boot,
            restart_daemon,
            open_login_items,
            log_js,
            play_sound,
            claude_latest_version,
            task_branch_name,
            task_parse_pasted,
            trackers_config,
            trackers_save,
            trackers::tracker_connect,
            trackers::tracker_disconnect,
            trackers::tracker_sources,
            trackers::tracker_task,
            trackers::tracker_search,
            trackers::tracker_update,
            trackers::tracker_comments,
            trackers::tracker_comment,
            trackers::tracker_states,
            trackers::tracker_boards,
            trackers::tracker_board_setup,
            trackers::linear_team_projects,
            trackers::github_project_columns,
            trackers::tracker_board_tasks,
            trackers::tracker_create_options,
            trackers::tracker_create,
            trackers::tracker_oauth_available,
            trackers::tracker_oauth_linear,
            design_render::design_render_measured,
            design_render::design_render_page_ready,
            app_info
        ])
        .run(context)
        .expect("error while running moonlet");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zed_gets_the_worktree_before_the_file_and_other_apps_get_the_entry_alone() {
        let args = |target, path, host, root| open_args(target, path, host, root);
        assert_eq!(
            args("zed", "/w/fix-cart/src/cart.ts", Some("local"), Some("/w/fix-cart")),
            Ok(vec!["-a".to_string(), "Zed".into(), "/w/fix-cart".into(), "/w/fix-cart/src/cart.ts".into()])
        );
        assert_eq!(args("zed", "/w/fix-cart", None, None), Ok(vec!["-a".to_string(), "Zed".into(), "/w/fix-cart".into()]));
        assert_eq!(args("reveal", "/w/fix-cart/src", None, Some("/w/fix-cart")), Ok(vec!["-R".to_string(), "/w/fix-cart/src".into()]));
        assert_eq!(
            args("cursor", "/w/fix-cart", Some("devbox"), None),
            Ok(vec!["cursor://vscode-remote/ssh-remote+devbox/w/fix-cart".to_string()])
        );
        assert_eq!(
            args("zed", "/w/fix-cart/a.ts", Some("devbox"), Some("/w/fix-cart")),
            Err(RpcError::new("unsupported", "this app cannot open remote folders"))
        );
    }

    #[test]
    fn only_an_e2e_build_run_by_the_e2e_harness_starts_in_the_background() {
        use std::ffi::OsStr;
        // The e2e harness sets the WebDriver port; a normal start does not.
        assert!(starts_in_background(true, Some(OsStr::new("4547"))));
        assert!(!starts_in_background(true, None));
        assert!(!starts_in_background(true, Some(OsStr::new(""))));
        // A normal build keeps Tauri's default focus, even with the variable set.
        assert!(!starts_in_background(false, None));
        assert!(!starts_in_background(false, Some(OsStr::new("4547"))));
    }

    #[test]
    fn moonletd_restart_exiting_3_asks_the_app_to_offer_a_force_restart() {
        assert_eq!(restart_result(Some(0), ""), Ok(()));
        assert_eq!(
            restart_result(Some(3), "the daemon isn't answering\n"),
            Err(RpcError::new("not_responding", "the daemon isn't answering"))
        );
        assert_eq!(
            restart_result(Some(1), "Error: failed to spawn moonletd\n"),
            Err(RpcError::new("failed", "moonletd restart failed (exit 1): Error: failed to spawn moonletd"))
        );
        assert_eq!(
            restart_result(None, ""),
            Err(RpcError::new("failed", "moonletd restart failed (killed by a signal): "))
        );
    }

    #[test]
    fn tracker_settings_are_read_and_saved_in_trackers_toml() {
        use moonlet_trackers::config::{Rule, TrackersConfig};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trackers.toml");
        // No file yet: the defaults.
        assert_eq!(read_trackers(&path).unwrap(), TrackersConfig::default());
        let mut c = TrackersConfig::default();
        c.github.rules.session_starts = Rule::Off;
        write_trackers(&path, &c).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("session_starts = \"off\""));
        assert_eq!(read_trackers(&path).unwrap(), c);
        // A file the user broke says where.
        std::fs::write(&path, "[sync]\ninterval = \"often\"\n").unwrap();
        assert!(read_trackers(&path).unwrap_err().contains("interval"));
    }

    #[test]
    fn a_pasted_issue_url_reaches_the_app_as_kind_key_and_site() {
        assert_eq!(
            task_parse_pasted("https://acme.atlassian.net/browse/OPS-12".into()),
            serde_json::json!({"kind": "jira", "key": "OPS-12", "site": "acme.atlassian.net"})
        );
        assert_eq!(task_parse_pasted("#42".into()), serde_json::json!({"kind": "github", "key": "#42", "site": null}));
        assert_eq!(task_parse_pasted("changelog themes".into()), Value::Null);
    }

    #[test]
    fn a_task_branch_follows_the_trackers_default_template() {
        use moonlet_trackers::TrackerKind;
        let name = |kind, template: Option<&str>, key: &str, title: &str, number, max| {
            task_branch_name(kind, template.map(String::from), key.into(), title.into(), number, max, None, None)
        };
        assert_eq!(
            name(TrackerKind::Github, None, "acme/storefront#15", "Gift cards at checkout", Some(15), None),
            "15-gift-cards-at-checkout"
        );
        assert_eq!(
            name(TrackerKind::Linear, None, "MOON-151", "Drag sessions between sections", None, None),
            "moon-151-drag-sessions-between-sections"
        );
        assert_eq!(name(TrackerKind::Linear, Some("{key}"), "MOON-151", "x", None, Some(5)), "moon");
    }

    #[test]
    fn a_task_branch_fills_user_and_type() {
        use moonlet_trackers::TrackerKind;
        assert_eq!(
            task_branch_name(
                TrackerKind::Jira,
                Some("{user}/{type}/{key}-{title}".into()),
                "OPS-12".into(),
                "Rotate keys".into(),
                None,
                None,
                Some("sam".into()),
                Some("Bug".into()),
            ),
            "sam/bug/ops-12-rotate-keys"
        );
    }

    #[test]
    fn sound_path_accepts_only_allowlisted_names() {
        assert_eq!(
            sound_path("Glass").unwrap(),
            "/System/Library/Sounds/Glass.aiff"
        );
        assert!(sound_path("../../tmp/x").is_err());
        assert!(sound_path("glass").is_err());
        assert!(sound_path("").is_err());
    }

    #[test]
    fn reads_the_latest_claude_code_from_npm_dist_tags() {
        // Captured from registry.npmjs.org on 2026-10-12.
        let body = r#"{"stable":"2.1.287","next":"2.1.296","latest":"2.1.296"}"#;
        assert_eq!(latest_from_dist_tags(body).as_deref(), Some("2.1.296"));
        assert_eq!(latest_from_dist_tags(r#"{"error":"Not found"}"#), None);
        assert_eq!(latest_from_dist_tags("<html>"), None);
    }

    #[test]
    fn every_allowlisted_sound_exists() {
        if cfg!(target_os = "macos") {
            for name in SOUNDS {
                assert!(
                    std::path::Path::new(&sound_path(name).unwrap()).exists(),
                    "{name}"
                );
            }
        }
    }
}
