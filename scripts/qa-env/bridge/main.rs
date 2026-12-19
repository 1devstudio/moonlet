//! QA bridge: the phone core's link to a daemon, as the phone app uses it
//! (moonlet_link::tailnet::pair + Host::start with TailnetConnector, client "moonlet-mobile"),
//! driven by JSON lines on stdin; replies, statuses and events as JSON lines on stdout.
use moonlet_link::tailnet::{TailnetConnector, pair};
use moonlet_link::{Events, Host, HostInfo, HostOptions};
use base64::{Engine, engine::general_purpose::STANDARD};
use moonlet_proto::methods::DeviceKind;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufReadExt, BufReader};

fn out(v: Value) {
    println!("{v}");
}
struct Ev;
impl Events for Ev {
    fn status(&self, info: &HostInfo) {
        out(json!({"status": info}));
    }
    fn event(&self, host: &str, name: String, data: Value) {
        out(json!({"event": {"host": host, "name": name, "data": data}}));
    }
}

#[tokio::main]
async fn main() {
    let hosts: Arc<Mutex<HashMap<String, Arc<Host>>>> = Arc::default();
    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let Ok(cmd) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let seq = cmd["seq"].clone();
        let hosts = hosts.clone();
        tokio::spawn(async move {
            let s = |k: &str| cmd[k].as_str().unwrap_or_default().to_string();
            let addrs: Vec<String> = cmd["addrs"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            match cmd["op"].as_str().unwrap_or_default() {
                "pair" => match pair(&addrs, &s("code"), &s("device"), DeviceKind::Phone).await {
                    Ok(p) => out(
                        json!({"seq": seq, "ok": {"device_id": p.device_id, "token": p.token, "host": p.host, "daemon_version": p.daemon_version}}),
                    ),
                    Err(e) => out(
                        json!({"seq": seq, "err": {"code": "pair_failed", "message": format!("{e:#}")}}),
                    ),
                },
                "connect" => {
                    let h = Host::start(
                        HostOptions {
                            id: s("id"),
                            label: s("label"),
                            remote: false,
                            client: "moonlet-mobile".into(),
                        },
                        Arc::new(TailnetConnector {
                            addrs,
                            token: s("token"),
                            route: None,
                        }),
                        Arc::new(Ev),
                        tokio::runtime::Handle::current(),
                    );
                    // The real app's host_subscribe does this with a Tauri channel: without a sink
                    // Host::flush_output drops the terminal output. One line per batch, bytes in base64.
                    let id = s("id");
                    let host = id.clone();
                    h.set_output(move |buf| {
                        out(json!({"output": {"host": host, "data": STANDARD.encode(buf)}}));
                    });
                    hosts.lock().unwrap().insert(id, h);
                    out(json!({"seq": seq, "ok": null}));
                }
                "info" => {
                    let h = hosts.lock().unwrap().get(&s("id")).cloned();
                    out(
                        json!({"seq": seq, "ok": h.map(|h| serde_json::to_value(h.info()).unwrap())}),
                    );
                }
                "reconnect" => {
                    if let Some(h) = hosts.lock().unwrap().get(&s("id")) {
                        h.reconnect();
                    }
                    out(json!({"seq": seq, "ok": null}));
                }
                "stop" => {
                    if let Some(h) = hosts.lock().unwrap().remove(&s("id")) {
                        h.stop();
                    }
                    out(json!({"seq": seq, "ok": null}));
                }
                "rpc" => {
                    let h = hosts.lock().unwrap().get(&s("host")).cloned();
                    let Some(h) = h else {
                        return out(
                            json!({"seq": seq, "err": {"code": "no_host", "message": "no such host"}}),
                        );
                    };
                    match h.request(&s("method"), cmd["params"].clone()).await {
                        Ok(v) => out(json!({"seq": seq, "ok": v})),
                        Err(e) => {
                            out(json!({"seq": seq, "err": serde_json::to_value(&e).unwrap()}))
                        }
                    }
                }
                "input" => {
                    let h = hosts.lock().unwrap().get(&s("host")).cloned();
                    let Some(h) = h else {
                        return out(
                            json!({"seq": seq, "err": {"code": "no_host", "message": "no such host"}}),
                        );
                    };
                    // The real app's send_input takes a TerminalId (u32) and the text's bytes.
                    let Some(session) = cmd["session"].as_u64().and_then(|n| u32::try_from(n).ok())
                    else {
                        return out(
                            json!({"seq": seq, "err": {"code": "bad_session", "message": "session is not a terminal id"}}),
                        );
                    };
                    match h.input(session, s("data").into_bytes()) {
                        Ok(()) => out(json!({"seq": seq, "ok": null})),
                        Err(e) => {
                            out(json!({"seq": seq, "err": serde_json::to_value(&e).unwrap()}))
                        }
                    }
                }
                _ => out(json!({"seq": seq, "err": {"code": "bad_op"}})),
            }
        });
    }
}
