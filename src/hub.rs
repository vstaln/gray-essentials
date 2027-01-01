//! Runs the plugins that became part of Essentials.
//!
//! Each one is its own process, `gray-essentials <part>`, speaking the same
//! lines over stdin and stdout that it spoke to Gray as a plugin. One that
//! crashes or hangs takes nothing else with it, and one that nobody uses in
//! this chat is never started.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::folded::{Folds, Room};
use crate::host::Host;

/// What a part may take when the answers of several are put together, which has
/// to fit in the 30 seconds Gray waits for all of them.
const SHARED_TTL: Duration = Duration::from_secs(20);
/// A tool list must not wait for a server that is still starting: the part
/// says so itself when the list changes.
const TOOLS_TTL: Duration = Duration::from_secs(8);
/// Gray gives a plugin two seconds to leave.
const LEAVE_TTL: Duration = Duration::from_millis(1500);
const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(60);
/// Marks the id of a question a part put to Gray, so the answer finds it.
const ASKED: &str = "part:";

type Waiting = Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>>;

struct Live {
    child: Child,
    lines: mpsc::Sender<String>,
    waiting: Waiting,
}

#[derive(Default)]
struct Run {
    live: Option<Live>,
    crashes: Vec<Instant>,
}

struct Seat {
    room: Room,
    run: Mutex<Run>,
    /// The last list it gave, for a part whose tools change while it runs.
    tools: Mutex<Option<Vec<Value>>>,
    /// What it shows in `/jobs`.
    jobs: Mutex<Vec<Value>>,
}

pub struct Hub {
    host: Arc<Host>,
    seats: Vec<Seat>,
    next: AtomicU64,
    program: Vec<String>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn strings<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    v[key]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}

impl Seat {
    fn name(&self) -> &'static str {
        self.room.folded.name
    }

    fn claims(&self, hook: &str) -> bool {
        strings(&self.room.manifest, "hooks").any(|h| h == hook)
    }

    fn dynamic(&self) -> bool {
        self.room.manifest["protocol"] == "1.3"
    }

    fn has_command(&self, name: &str) -> bool {
        strings(&self.room.manifest, "commands")
            .any(|c| c.trim_start_matches('/') == name.trim_start_matches('/'))
    }

    fn has_tool(&self, name: &str) -> bool {
        let listed = |tools: &[Value]| tools.iter().any(|t| t["name"] == name);
        self.room.manifest["tools"]
            .as_array()
            .is_some_and(|tools| listed(tools))
            || lock(&self.tools)
                .as_ref()
                .is_some_and(|tools| listed(tools))
    }
}

impl Hub {
    pub fn new(host: Arc<Host>, folds: Folds) -> Arc<Self> {
        let program = std::env::current_exe()
            .map(|p| vec![p.to_string_lossy().into_owned()])
            .unwrap_or_default();
        Self::with(host, folds, program)
    }

    fn with(host: Arc<Host>, folds: Folds, program: Vec<String>) -> Arc<Self> {
        Arc::new(Self {
            host,
            seats: folds
                .on
                .into_iter()
                .map(|room| Seat {
                    room,
                    run: Mutex::default(),
                    tools: Mutex::default(),
                    jobs: Mutex::default(),
                })
                .collect(),
            next: AtomicU64::new(1),
            program,
        })
    }

    /// Send `line` to a part, starting it first when it isn't running.
    fn send(
        self: &Arc<Self>,
        at: usize,
        line: &Value,
        reply: Option<(u64, mpsc::Sender<Value>)>,
    ) -> Result<(), String> {
        let seat = &self.seats[at];
        let mut run = lock(&seat.run);
        if let Some(live) = run.live.as_mut()
            && !matches!(live.child.try_wait(), Ok(None))
        {
            run.live = None;
            run.crashes.push(Instant::now());
        }
        if run.live.is_none() {
            run.crashes.retain(|at| at.elapsed() < CRASH_WINDOW);
            if run.crashes.len() >= MAX_CRASHES {
                return Err(format!(
                    "the {} part keeps stopping, so it is paused for a minute",
                    seat.name()
                ));
            }
            match self.start(at) {
                Ok(live) => run.live = Some(live),
                Err(e) => {
                    run.crashes.push(Instant::now());
                    return Err(format!("the {} part did not start: {e}", seat.name()));
                }
            }
        }
        let Some(live) = run.live.as_ref() else {
            return Err(format!("the {} part is not running", seat.name()));
        };
        if let Some((id, tx)) = reply {
            lock(&live.waiting).insert(id, tx);
        }
        live.lines
            .send(line.to_string())
            .map_err(|_| format!("the {} part is not listening", seat.name()))
    }

    fn start(self: &Arc<Self>, at: usize) -> std::io::Result<Live> {
        let seat = &self.seats[at];
        let (program, args) = self
            .program
            .split_first()
            .ok_or_else(|| std::io::Error::other("cannot find this program"))?;
        let mut command = Command::new(program);
        command
            .args(args)
            .arg(seat.name())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = command.spawn()?;
        let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(std::io::Error::other("no pipe to it"));
        };
        // A writer of its own: a part that stops reading holds up only itself.
        let (lines, inbox) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in inbox {
                if writeln!(stdin, "{line}")
                    .and_then(|()| stdin.flush())
                    .is_err()
                {
                    break;
                }
            }
        });
        let waiting = Waiting::default();
        let (hub, answers) = (Arc::downgrade(self), Arc::clone(&waiting));
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(frame) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if frame.get("method").is_some() {
                    let Some(hub) = hub.upgrade() else { break };
                    hub.from_part(at, frame);
                } else if let Some(tx) = frame["id"]
                    .as_u64()
                    .and_then(|id| lock(&answers).remove(&id))
                {
                    let _ = tx.send(frame);
                }
            }
            // Dropping the senders tells everyone who waits that it is gone.
            lock(&answers).clear();
        });
        // Gray always asks a plugin this first, and some start work on it.
        // The answer has id 0, which nobody waits for.
        let _ = lines.send(json!({"id": 0, "method": "plugin/manifest", "params": {}}).to_string());
        Ok(Live {
            child,
            lines,
            waiting,
        })
    }

    /// A part asks Gray for something, or tells it something.
    fn from_part(&self, at: usize, mut frame: Value) {
        let seat = &self.seats[at];
        if let Some(id) = frame.get("id") {
            frame["id"] = json!(format!("{ASKED}{at}:{id}"));
        }
        // Gray keeps one list of jobs for each plugin, and a new list replaces
        // the old one. So every part's jobs go along each time.
        if frame["method"] == "host/status"
            && let Some(items) = frame["params"]["items"].as_array().cloned()
        {
            *lock(&seat.jobs) = items;
            let all: Vec<Value> = self
                .seats
                .iter()
                .flat_map(|s| lock(&s.jobs).clone())
                .collect();
            frame["params"]["items"] = json!(all);
        }
        self.host.write(&frame);
    }

    /// Gray's answer to something a part asked. `false` when it wasn't a part.
    pub fn answer(&self, id: &str, mut frame: Value) -> bool {
        let Some((at, id)) = id.strip_prefix(ASKED).and_then(|rest| rest.split_once(':')) else {
            return false;
        };
        let (Some(seat), Ok(id)) = (
            at.parse::<usize>().ok().and_then(|at| self.seats.get(at)),
            serde_json::from_str::<Value>(id),
        ) else {
            return true;
        };
        frame["id"] = id;
        // Only to the process that asked: a new one would not know the id.
        if let Some(live) = lock(&seat.run).live.as_ref() {
            let _ = live.lines.send(frame.to_string());
        }
        true
    }

    /// Ask a part. The whole reply comes back, so that what it says beside
    /// `result` reaches Gray unchanged.
    fn ask(
        self: &Arc<Self>,
        at: usize,
        method: &str,
        params: &Value,
        ttl: Option<Duration>,
    ) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.send(
            at,
            &json!({"id": id, "method": method, "params": params}),
            Some((id, tx)),
        )?;
        let name = self.seats[at].name();
        let gone = || format!("the {name} part stopped before it answered");
        let until = ttl.map(|ttl| Instant::now() + ttl);
        loop {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(reply) => return Ok(reply),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(gone()),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            // It may have died between taking the question and being read from.
            let mut run = lock(&self.seats[at].run);
            let live = run.live.as_mut();
            let asked = live.is_some_and(|l| {
                matches!(l.child.try_wait(), Ok(None)) && lock(&l.waiting).contains_key(&id)
            });
            let late = until.is_some_and(|until| Instant::now() >= until);
            if late && let Some(live) = run.live.as_ref() {
                lock(&live.waiting).remove(&id);
            }
            drop(run);
            if !asked {
                return rx.try_recv().map_err(|_| gone());
            }
            if late {
                return Err(format!("the {name} part took too long"));
            }
        }
    }

    fn claiming(&self, hook: &str) -> Vec<usize> {
        (0..self.seats.len())
            .filter(|at| self.seats[*at].claims(hook))
            .collect()
    }

    /// An event: every part that asked for this kind gets it, in order.
    pub fn event(self: &Arc<Self>, params: &Value) {
        let Some(kind) = params["type"].as_str() else {
            return;
        };
        for at in self.claiming(kind) {
            if let Err(e) = self.send(
                at,
                &json!({"method": "event/notify", "params": params}),
                None,
            ) {
                eprintln!("gray-essentials: {e}");
            }
        }
    }

    /// The part that owns a slash command.
    pub fn command(self: &Arc<Self>, name: &str, params: &Value) -> Option<Value> {
        let at = self.seats.iter().position(|s| s.has_command(name))?;
        let mut reply = match self.ask(at, "command/run", params, None) {
            Ok(reply) => reply,
            Err(e) => return Some(json!({"result": {"text": e}})),
        };
        gray_part::address(&mut reply["result"], self.seats[at].name());
        Some(reply)
    }

    /// The part that owns a tool.
    pub fn tool(self: &Arc<Self>, name: &str, params: &Value) -> Option<Value> {
        let at = self
            .seats
            .iter()
            .position(|s| s.has_tool(name))
            .or_else(|| self.seats.iter().position(Seat::dynamic))?;
        Some(
            self.ask(at, "tool/call", params, None)
                .unwrap_or_else(|e| json!({"result": {"content": e, "is_error": true}})),
        )
    }

    /// Every tool the parts offer now.
    pub fn tools(self: &Arc<Self>) -> Vec<Value> {
        let waits: Vec<_> = (0..self.seats.len())
            .map(|at| {
                let seat = &self.seats[at];
                let wanted = lock(&seat.run).live.is_some() || !(seat.room.folded.idle)();
                (seat.dynamic() && wanted).then(|| {
                    let hub = Arc::clone(self);
                    std::thread::spawn(move || {
                        hub.ask(at, "plugin/tools", &json!({}), Some(TOOLS_TTL))
                    })
                })
            })
            .collect();
        let mut all = Vec::new();
        for (seat, wait) in self.seats.iter().zip(waits) {
            let Some(wait) = wait else {
                all.extend(
                    seat.room.manifest["tools"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .cloned(),
                );
                continue;
            };
            let mut known = lock(&seat.tools);
            match wait.join().unwrap_or_else(|_| Err("it failed".into())) {
                Ok(reply) => {
                    *known = Some(
                        reply["result"]["tools"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
                Err(e) => eprintln!("gray-essentials: {e}"),
            }
            all.extend(known.iter().flatten().cloned());
        }
        all
    }

    /// What the parts add to a text Essentials also adds to, each in its turn.
    pub fn texts(self: &Arc<Self>, method: &'static str, params: &Value) -> Vec<String> {
        let waits: Vec<_> = self
            .claiming(method)
            .into_iter()
            .map(|at| {
                let (hub, params) = (Arc::clone(self), params.clone());
                std::thread::spawn(move || hub.ask(at, method, &params, Some(SHARED_TTL)))
            })
            .collect();
        waits
            .into_iter()
            .filter_map(|w| match w.join() {
                Ok(Ok(reply)) => reply["result"]["text"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .map(str::to_string),
                Ok(Err(e)) => {
                    eprintln!("gray-essentials: {e}");
                    None
                }
                Err(_) => None,
            })
            .collect()
    }

    /// `input/submit`: each part sees the text as the one before it left it.
    pub fn submit(self: &Arc<Self>, params: &Value) -> Value {
        let (mut params, mut changed) = (params.clone(), false);
        for at in self.claiming("input/submit") {
            let Ok(reply) = self.ask(at, "input/submit", &params, Some(SHARED_TTL)) else {
                continue;
            };
            let result = &reply["result"];
            if result["handled"] == true {
                return result.clone();
            }
            if let Some(text) = result["text"].as_str() {
                params["text"] = json!(text);
                changed = true;
            }
        }
        if changed {
            json!({"text": params["text"]})
        } else {
            json!({})
        }
    }

    /// `tool/before`: the first part that says no wins, and a change is what
    /// the next one sees. A part that cannot answer stops the tool, as Gray
    /// does with a plugin that cannot.
    pub fn tool_before(self: &Arc<Self>, params: &Value) -> Value {
        let (mut params, mut changed) = (params.clone(), false);
        for at in self.claiming("tool/before") {
            let reply = match self.ask(at, "tool/before", &params, None) {
                Ok(reply) => reply,
                Err(e) => return json!({"decision": "deny", "reason": e}),
            };
            let result = &reply["result"];
            match result["decision"].as_str() {
                Some("deny") => return result.clone(),
                Some("modify") => {
                    params["args"] = result["args"].clone();
                    changed = true;
                }
                _ => {}
            }
        }
        if changed {
            json!({"decision": "modify", "args": params["args"]})
        } else {
            json!({"decision": "allow"})
        }
    }

    /// Anything else Gray asks the plugins that claim it, such as
    /// `compact/before`: each part in turn, and the last answer counts.
    pub fn other(self: &Arc<Self>, method: &str, params: &Value) -> Option<Value> {
        self.claiming(method)
            .into_iter()
            .filter_map(|at| self.ask(at, method, params, Some(SHARED_TTL)).ok())
            .next_back()
    }

    /// Tell every running part to leave, and end the ones that don't.
    pub fn close(&self, params: &Value) {
        let mut leaving = Vec::new();
        for seat in &self.seats {
            if let Some(live) = lock(&seat.run).live.take() {
                let _ = live
                    .lines
                    .send(json!({"method": "plugin/shutdown", "params": params}).to_string());
                // Without its sender the writer ends and closes the part's stdin.
                let Live { child, lines, .. } = live;
                drop(lines);
                leaving.push(child);
            }
        }
        let until = Instant::now() + LEAVE_TTL;
        for mut child in leaving {
            while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
                std::thread::sleep(Duration::from_millis(10));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}
