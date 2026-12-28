//! Stand-ins for `claude`, so no test starts the real one.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use super::within_value;

/// Puts `script` as `claude` in `dir/bin`, first on the PATH of a login
/// shell whose HOME is `dir`: gives the HOME and PATH a daemon starts its
/// chats with, so no real Claude is ever started.
pub fn stand_in(dir: &Path, script: &str) -> Vec<(String, String)> {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("claude"), script).unwrap();
    std::fs::set_permissions(bin.join("claude"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let first = format!("PATH=\"{}:$PATH\"; export PATH\n", bin.display());
    for rc in [".profile", ".zshenv", ".zprofile", ".zshrc", ".bash_profile"] {
        std::fs::write(dir.join(rc), &first).unwrap();
    }
    vec![("HOME".into(), dir.display().to_string()), ("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()))]
}

/// A `claude` that answers every message, ends only by SIGKILL, and makes
/// the daemon calls [`Agent::calls`] asks for, itself or through a process
/// it starts. It ends by itself once its HOME is gone.
pub const CALLER: &str = r#"#!/usr/bin/env python3
import json, os, signal, socket, struct, subprocess, sys, threading, time

def call(path):
    with open(path) as f:
        want = json.load(f)
    try:
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(10)
        s.connect(os.environ["MOONLET_SOCK"])
        def send(message):
            body = b"\x01" + json.dumps(message).encode()
            s.sendall(struct.pack(">I", len(body)) + body)
        def take(n):
            got = b""
            while len(got) < n:
                more = s.recv(n - len(got))
                if not more:
                    raise EOFError("the daemon closed the connection")
                got += more
            return got
        def read():
            body = take(struct.unpack(">I", take(4))[0])
            return json.loads(body[1:]) if body[0] == 1 else {}
        send({"t": "hello", "protocol": want["protocol"], "client": "moonlet-cli"})
        send({"t": "request", "id": 1, "method": want["method"], "params": want["params"]})
        answer = {}
        while answer.get("t") != "response":
            answer = read()
    except Exception as e:
        answer = {"error": {"message": "the call was not made: %r" % e}}
    with open(path + ".tmp", "w") as f:
        json.dump(answer, f)
    os.rename(path + ".tmp", path[:-len("call")] + "answer")

if sys.argv[1:2] == ["--make-call"]:
    call(sys.argv[2])
    sys.exit(0)

mine = None
if "MOONLET_TERMINAL_ID" in os.environ:
    for s in (signal.SIGTERM, signal.SIGHUP, signal.SIGINT):
        signal.signal(s, signal.SIG_IGN)
    mine = os.path.join(os.environ["HOME"], "agents", str(os.getpid()))
    os.makedirs(mine)
    with open(os.path.join(mine, "token"), "w") as f:
        f.write(os.environ.get("MOONLET_TEAMMATE_TOKEN", ""))
    with open(os.path.join(mine, "terminal.tmp"), "w") as f:
        f.write(os.environ["MOONLET_TERMINAL_ID"])
    os.rename(os.path.join(mine, "terminal.tmp"), os.path.join(mine, "terminal"))

def take_calls():
    made = set()
    while os.path.isdir(mine):
        for name in sorted(os.listdir(mine)):
            path = os.path.join(mine, name)
            if name in made or not name.endswith(".call"):
                continue
            made.add(name)
            if name.endswith(".child.call"):
                subprocess.run([sys.executable, os.path.abspath(__file__), "--make-call", path], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL)
            else:
                call(path)
        time.sleep(0.02)
    os._exit(0)

def say(message):
    print(json.dumps(message), flush=True)

if mine:
    threading.Thread(target=take_calls, daemon=True).start()
try:
    for line in sys.stdin:
        if '"subtype":"initialize"' in line:
            say({"type": "system", "subtype": "init", "session_id": "sess-1", "model": "fake", "slash_commands": []})
        elif '"type":"user"' in line:
            say({"type": "assistant", "message": {"id": "m1", "content": [{"type": "text", "text": "hello"}]}})
            say({"type": "result", "subtype": "success", "is_error": False, "usage": {}})
except OSError:
    pass
while mine:
    time.sleep(1)
"#;

/// One running [`CALLER`].
pub struct Agent {
    dir: PathBuf,
    pub terminal: u64,
    pub pid: i32,
    /// The secret its chat gave it; empty for a chat that is no teammate's.
    pub token: String,
}

impl Agent {
    /// The agent of chat `terminal`, once it runs, with HOME `home`.
    pub async fn of(home: &Path, terminal: u64) -> Agent {
        within_value(Duration::from_secs(15), "the chat's agent started", || async { Agent::started(home).into_iter().find(|a| a.terminal == terminal) }).await
    }

    /// Every agent that ever started with HOME `home`.
    pub fn started(home: &Path) -> Vec<Agent> {
        let Ok(dirs) = std::fs::read_dir(home.join("agents")) else { return vec![] };
        dirs.filter_map(|e| {
            let dir = e.ok()?.path();
            let terminal = std::fs::read_to_string(dir.join("terminal")).ok()?.parse().ok()?;
            let token = std::fs::read_to_string(dir.join("token")).ok()?;
            let pid = dir.file_name()?.to_str()?.parse().ok()?;
            Some(Agent { dir, terminal, pid, token })
        })
        .collect()
    }

    /// What the daemon answers when the agent calls `method`.
    pub async fn calls(&self, method: &str, params: Value) -> Result<Value, String> {
        self.make(method, params, "call").await
    }

    /// What the daemon answers when a process the agent starts calls
    /// `method`.
    pub async fn child_calls(&self, method: &str, params: Value) -> Result<Value, String> {
        self.make(method, params, "child.call").await
    }

    async fn make(&self, method: &str, params: Value, kind: &str) -> Result<Value, String> {
        static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = MADE.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let file = self.dir.join(format!("{n}.{kind}"));
        let call = json!({"protocol": moonlet_proto::PROTOCOL_VERSION, "method": method, "params": params});
        std::fs::write(file.with_extension("new"), call.to_string()).unwrap();
        std::fs::rename(file.with_extension("new"), &file).unwrap();
        let answer = file.with_extension("answer");
        let answer: Value = within_value(Duration::from_secs(10), "the agent's call", || async { serde_json::from_slice(&std::fs::read(&answer).ok()?).ok() }).await;
        match answer.get("error").filter(|e| !e.is_null()) {
            Some(e) => Err(e["message"].as_str().unwrap_or_default().to_string()),
            None => Ok(answer["result"].clone()),
        }
    }

    /// Whether its process still runs.
    pub fn lives(&self) -> bool {
        nix::sys::signal::kill(nix::unistd::Pid::from_raw(self.pid), None).is_ok()
    }
}
