//! The desktop bridge: one long session that a desktop shell drives.
//!
//! The headless run (`runner`) sends one request and exits. A shell with a
//! bar, a tray icon, push to talk and an overlay needs the session to stay.
//! It writes one JSON object per line to the client (a [`Control`]) and
//! reads one JSON object per line back (an event, `ev` names its kind):
//!
//! ```text
//! shell -> client                              client -> shell
//! {"op":"text","text":"open settings"}         {"ev":"state","active":true,"talking":false,"stopped":false}
//! {"op":"talk","on":true} / {"on":false}       {"ev":"frame","seq":7,"region":[0,0,1920,1080],"size":[1920,1080],"display":1}
//! {"op":"stop"}                                {"ev":"brain","type":"say","data":{"text":"Done."}}
//! {"op":"confirm","id":"k_1","approved":true}  {"ev":"confirm","id":"k_1","summary":"send it","countdown_s":60}
//! {"op":"send","type":"draw.event","data":{}}  {"ev":"result","cmd_id":"c_1","ok":true}
//! {"op":"quit"}                                {"ev":"mic","level":0.31}
//!                                              {"ev":"log","text":"no frame: NoTargetWindow"}
//! ```
//!
//! Text the agent types never appears in an event (only its length), with
//! one exception: the `summary` of a `confirm` event, because the user has
//! to see what they agree to. A shell shows it and keeps it out of its logs.
//!
//! The session's rules do not change: the mode gates every command, Esc
//! twice (or the stop shortcut, the stop file) stops everything, and the
//! user's own input takes over. What changes is who answers a confirmation
//! (the user, in the shell, instead of a fixed no) and that a stop ends the
//! request, not the session: the next request starts it again.
//!
//! Frames go to the brain only while a request runs or the user talks: an
//! idle bridge sends none.

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::protocol::{BrainEvent, ev};
use crate::session::Client;
use crate::transport::Transport;
use crate::typed::without_typed_text;

/// One line from the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// A typed request.
    Text(String),
    /// The talk keys went down (true) or up (false).
    Talk(bool),
    /// The Stop button: the same as Esc twice.
    Stop,
    /// The user's answer to a `confirm` event.
    Confirm { id: String, approved: bool },
    /// The user's answer to the consent question before the first frame.
    Consent(bool),
    /// An event passed to the brain as it is (see [`PASSED_ON`]).
    Send { kind: String, data: Value },
    Quit,
}

/// The events a shell may pass to the brain itself: what the user did with
/// the drawings and the task list. Nothing here posts input or starts a model.
pub const PASSED_ON: [&str; 4] = [ev::DRAW_EVENT, ev::TASK_ACTIVATE, ev::TASK_DISMISS, ev::TASK_FINISH];

/// Brain events a shell has no use for. A confirmation reaches it as its own
/// `confirm` event, once the session holds it for an answer.
const NOT_FOR_THE_SHELL: [&str; 3] = [ev::AX_QUERY, ev::CLOCK_REPORT, ev::CONFIRM_REQUEST];

/// Labels that say no request runs (`Client::handle` ends the task on them too).
const IDLE_LABELS: [&str; 2] = ["Paused", "Listening"];

/// Errors that end a request before any task existed (`runner`).
const REFUSED_REQUEST: [&str; 3] = ["missing_key", "dry_run_only", "bad_config"];

/// A fresh frame this often while a request runs, as in the headless run.
const FRAME_EVERY: Duration = Duration::from_secs(1);
/// A request the brain says nothing about for this long is over.
const QUIET_LIMIT: Duration = Duration::from_secs(120);
const MIC_LEVEL_EVERY: Duration = Duration::from_millis(80);

pub fn parse_control(line: &str) -> Result<Control, String> {
    let v: Value = serde_json::from_str(line).map_err(|e| format!("not a JSON object: {e}"))?;
    let text = |key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or(format!("{key} is missing"))
    };
    let flag = |key: &str| v.get(key).and_then(Value::as_bool).ok_or(format!("{key} is missing"));
    match v.get("op").and_then(Value::as_str) {
        Some("text") => {
            let t = text("text")?;
            if t.trim().is_empty() {
                return Err("text is empty".into());
            }
            Ok(Control::Text(t))
        }
        Some("talk") => Ok(Control::Talk(flag("on")?)),
        Some("stop") => Ok(Control::Stop),
        Some("confirm") => Ok(Control::Confirm {
            id: text("id")?,
            approved: flag("approved")?,
        }),
        Some("consent") => Ok(Control::Consent(flag("accept")?)),
        Some("send") => {
            let kind = text("type")?;
            if !PASSED_ON.contains(&kind.as_str()) {
                return Err(format!("{kind} is not passed on"));
            }
            Ok(Control::Send {
                kind,
                data: v.get("data").cloned().unwrap_or_else(|| json!({})),
            })
        }
        Some("quit") => Ok(Control::Quit),
        Some(other) => Err(format!("unknown op {other}")),
        None => Err("op is missing".into()),
    }
}

/// The microphone behind push to talk: PCM16, 24 kHz, mono.
pub trait Mic {
    fn start(&mut self) -> Result<(), String>;
    /// What was recorded since the last read; never blocks.
    fn read(&mut self) -> Vec<u8>;
    fn stop(&mut self);
}

/// A client without a microphone backend: talking says why it cannot.
pub struct NoMic;

impl Mic for NoMic {
    fn start(&mut self) -> Result<(), String> {
        Err("this client has no microphone backend".into())
    }
    fn read(&mut self) -> Vec<u8> {
        Vec::new()
    }
    fn stop(&mut self) {}
}

/// A recording played back as the microphone, at the pace it was spoken:
/// the path from the talk keys to the brain's speech-to-text, without a
/// sound device (`--fake`).
pub struct TapeMic {
    pcm: Vec<u8>,
    sent: usize,
    started: Option<Instant>,
}

impl TapeMic {
    /// `pcm` is PCM16, 24 kHz, mono.
    pub fn new(pcm: Vec<u8>) -> Self {
        TapeMic {
            pcm,
            sent: 0,
            started: None,
        }
    }
}

impl Mic for TapeMic {
    fn start(&mut self) -> Result<(), String> {
        self.sent = 0;
        self.started = Some(Instant::now());
        Ok(())
    }
    fn read(&mut self) -> Vec<u8> {
        let Some(started) = self.started else {
            return Vec::new();
        };
        // 24000 samples of two bytes a second, whole samples only.
        let due = ((started.elapsed().as_secs_f64() * 24000.0) as usize * 2).min(self.pcm.len() & !1);
        let chunk = self.pcm[self.sent.min(due)..due].to_vec();
        self.sent = due;
        chunk
    }
    fn stop(&mut self) {
        self.started = None;
    }
}

/// Loudness of PCM16 audio from 0 to 1 (root mean square), for the bar's level meter.
pub fn level(pcm: &[u8]) -> f64 {
    let samples = pcm.len() / 2;
    if samples == 0 {
        return 0.0;
    }
    let sum: f64 = pcm
        .chunks_exact(2)
        .map(|b| {
            let s = i16::from_le_bytes([b[0], b[1]]) as f64 / 32768.0;
            s * s
        })
        .sum();
    (sum / samples as f64).sqrt()
}

/// What the shell gets of one brain message: its type and data, with the
/// text of `type` lines left out as everywhere else (only its length).
fn for_the_shell(raw: &str) -> Option<Value> {
    let mut v: Value = serde_json::from_str(raw).ok()?;
    let kind = v.get("type")?.as_str()?.to_string();
    if NOT_FOR_THE_SHELL.contains(&kind.as_str()) {
        return None;
    }
    let mut data = v.get_mut("data").map(Value::take).unwrap_or(Value::Null);
    if kind == ev::COMMANDS
        && let Some(cmds) = data.get_mut("cmds").and_then(Value::as_array_mut)
    {
        for cmd in cmds {
            if let Some(line) = cmd.get("line").and_then(Value::as_str) {
                cmd["line"] = without_typed_text(line).into();
            }
        }
    }
    Some(json!({ "ev": "brain", "type": kind, "data": data }))
}

struct Bridge {
    /// A request runs (or was just sent): frames go out.
    active: bool,
    talking: bool,
    last_frame: Option<Instant>,
    /// When the brain last said anything, while a request runs.
    last_word: Instant,
    last_level: Instant,
    reported: Option<(bool, bool, bool)>,
}

/// Serve the shell until it quits (or goes away). `c` is a started session.
/// An error is a broken connection to the brain: the session is over.
pub fn serve<T: Transport>(
    c: &mut Client<T>,
    controls: &Receiver<Control>,
    mic: &mut dyn Mic,
    emit: &mut dyn FnMut(Value),
) -> Result<(), String> {
    c.tap.get_or_insert_with(Vec::new);
    let now = Instant::now();
    let mut b = Bridge {
        active: false,
        talking: false,
        last_frame: None,
        last_word: now,
        // The first chunk already moves the meter.
        last_level: now.checked_sub(MIC_LEVEL_EVERY).unwrap_or(now),
        reported: None,
    };
    let result = serve_loop(c, controls, mic, emit, &mut b);
    // However it ends: the microphone is closed and nothing stays held.
    if b.talking {
        mic.stop();
    }
    let released = c.release_input();
    if !released.is_empty() {
        emit(json!({ "ev": "log", "text": format!("released: {}", released.join(", ")) }));
    }
    report(c, &mut b, emit);
    result
}

fn serve_loop<T: Transport>(
    c: &mut Client<T>,
    controls: &Receiver<Control>,
    mic: &mut dyn Mic,
    emit: &mut dyn FnMut(Value),
    b: &mut Bridge,
) -> Result<(), String> {
    loop {
        loop {
            match controls.try_recv() {
                Ok(Control::Quit) | Err(TryRecvError::Disconnected) => return Ok(()),
                Ok(control) => on_control(c, control, mic, emit, b)?,
                Err(TryRecvError::Empty) => break,
            }
        }
        // The user moves first: the stop shortcut, the stop file, a takeover.
        c.poll_user()?;
        let wait = if b.talking {
            Duration::from_millis(20)
        } else {
            Duration::from_millis(50)
        };
        match c.pump(wait)? {
            Some(BrainEvent::Label(l)) => {
                b.active = !IDLE_LABELS.contains(&l.label.as_str());
                b.last_word = Instant::now();
            }
            Some(BrainEvent::Error(e)) if REFUSED_REQUEST.contains(&e.code.as_str()) => b.active = false,
            Some(_) => b.last_word = Instant::now(),
            None => {}
        }
        if b.talking {
            let pcm = mic.read();
            if !pcm.is_empty() {
                if b.last_level.elapsed() >= MIC_LEVEL_EVERY {
                    b.last_level = Instant::now();
                    emit(json!({ "ev": "mic", "level": (level(&pcm) * 1000.0).round() / 1000.0 }));
                }
                c.send_audio(&pcm)?;
            }
        }
        if c.stopped() {
            b.active = false;
        }
        if b.active && b.last_word.elapsed() >= QUIET_LIMIT {
            b.active = false;
            emit(json!({ "ev": "log", "text": "the brain said nothing for two minutes: no more frames for this request" }));
        }
        if b.active && b.last_frame.is_none_or(|t| t.elapsed() >= FRAME_EVERY) {
            frame(c, emit, b);
        }
        report(c, b, emit);
    }
}

fn on_control<T: Transport>(
    c: &mut Client<T>,
    control: Control,
    mic: &mut dyn Mic,
    emit: &mut dyn FnMut(Value),
    b: &mut Bridge,
) -> Result<(), String> {
    match control {
        Control::Text(text) => {
            c.resume();
            // The brain plans on what is on screen when the request arrives.
            frame(c, emit, b);
            c.send_text(&text)?;
            b.active = true;
            b.last_word = Instant::now();
        }
        Control::Talk(true) if !b.talking => {
            c.resume();
            match mic.start() {
                Ok(()) => {
                    b.talking = true;
                    frame(c, emit, b);
                }
                Err(e) => emit(json!({ "ev": "brain", "type": ev::ERROR, "data": { "code": "mic", "message": e } })),
            }
        }
        Control::Talk(false) if b.talking => {
            let rest = mic.read();
            mic.stop();
            b.talking = false;
            c.send_audio(&rest)?;
            c.end_audio()?;
            b.active = true;
            b.last_word = Instant::now();
        }
        Control::Talk(_) => {}
        Control::Stop => {
            if b.talking {
                mic.stop();
                b.talking = false;
            }
            c.stop_all()?;
            b.active = false;
        }
        Control::Confirm { id, approved } => c.reply_confirm(&id, approved)?,
        Control::Send { kind, data } => c.send_event(&kind, &data)?,
        // Asked and answered before the session serves (the consent gate).
        Control::Consent(_) => {}
        Control::Quit => {}
    }
    Ok(())
}

/// Send one frame and tell the shell what it shows. A capture that fails
/// (the bound window is gone, the compositor stopped the stream) is a log
/// line, not the end of the session: the next request tries again.
fn frame<T: Transport>(c: &mut Client<T>, emit: &mut dyn FnMut(Value), b: &mut Bridge) {
    b.last_frame = Some(Instant::now());
    match c.capture_once() {
        Ok(true) => {
            if let Some((seq, m)) = c.last_frame() {
                emit(json!({
                    "ev": "frame", "seq": seq, "region": m.region, "size": m.frame,
                    "display": c.cfg.scope.display(),
                }));
            }
        }
        Ok(false) => {}
        Err(e) => emit(json!({ "ev": "log", "text": format!("capture: {e}") })),
    }
}

/// Everything the session noted since the last call, in the order a user
/// reads it: what the brain said, what it asks, what ran, then the state.
fn report<T: Transport>(c: &mut Client<T>, b: &mut Bridge, emit: &mut dyn FnMut(Value)) {
    for raw in c.tap.as_mut().map(std::mem::take).unwrap_or_default() {
        if let Some(event) = for_the_shell(&raw) {
            emit(event);
        }
    }
    // The session keeps a confirmation until it is answered; the shell hears
    // of it once. The summary is what the user says yes to, so it is whole
    // (a `type` line with its text): the shell shows it and never logs it.
    for r in c.pending.iter().filter(|r| r.countdown_s >= 0.0) {
        emit(json!({
            "ev": "confirm", "id": r.confirm_id, "summary": r.summary, "countdown_s": r.countdown_s,
        }));
    }
    for r in &mut c.pending {
        r.countdown_s = -1.0; // told
    }
    for r in c.results.drain(..) {
        emit(json!({ "ev": "result", "cmd_id": r.cmd_id, "ok": r.ok, "error": r.error }));
    }
    c.said.clear();
    c.labels.clear();
    for line in c.log.drain(..) {
        emit(json!({ "ev": "log", "text": line }));
    }
    let state = (b.active, b.talking, c.stopped());
    if b.reported != Some(state) {
        b.reported = Some(state);
        emit(json!({ "ev": "state", "active": state.0, "talking": state.1, "stopped": state.2 }));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};

    use super::*;
    use crate::fakes;
    use crate::media;
    use crate::protocol::{Mode, encode};
    use crate::safety::ConfirmPolicy;
    use crate::session::ClientConfig;
    use crate::transport::{Incoming, MemTransport, mem_pair};

    fn session(mode: Mode, confirm: ConfirmPolicy) -> (Client<MemTransport>, MemTransport) {
        let (transport, mut brain) = mem_pair();
        let created = json!({ "session": "s_1", "brain": "test" });
        brain
            .send_text(encode(ev::SESSION_CREATED, Some("s_1"), 0.0, 1, &created))
            .unwrap();
        let mut cfg = ClientConfig::new("test");
        cfg.mode = mode;
        cfg.confirm = confirm;
        let mut c = Client::new(cfg, transport, fakes::backends(None).0);
        c.start(Duration::from_secs(5)).unwrap();
        let Ok(Some(Incoming::Text(create))) = brain.recv(Duration::from_secs(5)) else {
            panic!("no session.create");
        };
        assert!(create.contains("session.create"));
        (c, brain)
    }

    fn say(brain: &mut MemTransport, kind: &str, data: Value) {
        brain.send_text(encode(kind, Some("s_1"), 0.0, 9, &data)).unwrap();
    }

    /// What the client sent until a text message of `kind`: the types of the
    /// text messages and the media kinds of the binary ones, in order.
    fn until(brain: &mut MemTransport, kind: &str) -> Vec<String> {
        let mut seen = Vec::new();
        loop {
            match brain.recv(Duration::from_secs(5)) {
                Ok(Some(Incoming::Text(t))) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    let k = v["type"].as_str().unwrap().to_string();
                    seen.push(format!("{k} {}", v["data"]));
                    if k == kind {
                        return seen;
                    }
                }
                Ok(Some(Incoming::Binary(bytes))) => {
                    let (media, _, _, payload) = media::decode(&bytes).unwrap();
                    seen.push(format!("{media:?} {}", payload.len()));
                }
                other => panic!("the client went away before {kind}: {seen:?} ({other:?})"),
            }
        }
    }

    /// Run `serve` with a shell that reacts to events: `react` gets every
    /// event and the sender for more controls.
    fn serve_with(
        c: &mut Client<MemTransport>,
        first: Vec<Control>,
        mic: &mut dyn Mic,
        mut react: impl FnMut(&Value, &Sender<Control>),
    ) -> Vec<Value> {
        let (tx, rx) = channel();
        for control in first {
            tx.send(control).unwrap();
        }
        let mut events = Vec::new();
        serve(c, &rx, mic, &mut |e| {
            react(&e, &tx);
            events.push(e);
        })
        .unwrap();
        events
    }

    fn kinds(events: &[Value]) -> Vec<&str> {
        events.iter().map(|e| e["ev"].as_str().unwrap()).collect()
    }

    #[test]
    fn controls_parse_and_refuse_what_is_not_theirs() {
        assert_eq!(
            parse_control(r#"{"op":"text","text":"hi"}"#),
            Ok(Control::Text("hi".into()))
        );
        assert_eq!(parse_control(r#"{"op":"talk","on":true}"#), Ok(Control::Talk(true)));
        assert_eq!(
            parse_control(r#"{"op":"confirm","id":"k_1","approved":false}"#),
            Ok(Control::Confirm {
                id: "k_1".into(),
                approved: false
            })
        );
        assert_eq!(parse_control(r#"{"op":"quit"}"#), Ok(Control::Quit));
        assert!(parse_control(r#"{"op":"text","text":"  "}"#).is_err());
        assert!(parse_control(r#"{"op":"confirm","id":"k_1"}"#).is_err(), "no answer is not a yes");
        // A shell cannot post input or pick a model through the bridge.
        assert!(parse_control(r#"{"op":"send","type":"computer.commands","data":{}}"#).is_err());
        assert!(parse_control(r#"{"op":"send","type":"live.start","data":{}}"#).is_err());
        assert!(parse_control(r#"{"op":"send","type":"draw.event","data":{"kind":"cleared"}}"#).is_ok());
        assert!(parse_control("click 1 1").is_err());
    }

    #[test]
    fn a_typed_request_sends_a_frame_first_and_the_shell_hears_the_answer() {
        let (mut c, mut brain) = session(Mode::DryRun, ConfirmPolicy::Ask);
        let brain_side = std::thread::spawn(move || {
            let sent = until(&mut brain, ev::INPUT_TEXT_APPEND);
            say(&mut brain, ev::LABEL_UPDATED, json!({ "label": "Thinking" }));
            say(&mut brain, ev::SAY, json!({ "text": "Done." }));
            say(&mut brain, ev::LABEL_UPDATED, json!({ "label": "Listening" }));
            (sent, brain)
        });
        let events = serve_with(&mut c, vec![Control::Text("open settings".into())], &mut NoMic, |e, tx| {
            if e["ev"] == "state" && e["active"] == false && e["stopped"] == false {
                let _ = tx.send(Control::Quit);
            }
        });
        let (sent, _brain) = brain_side.join().unwrap();
        // The frame and its metadata go out before the request.
        assert!(sent[0].starts_with("ScreenFrame "), "{sent:?}");
        assert!(sent[1].starts_with("media.frame.meta "), "{sent:?}");
        assert!(sent.last().unwrap().contains("open settings"));
        assert_eq!(kinds(&events)[0], "frame");
        let said: Vec<&Value> = events.iter().filter(|e| e["type"] == "say").collect();
        assert_eq!(said.len(), 1);
        assert_eq!(said[0]["data"]["text"], "Done.");
        // Active while the request ran, idle after "Listening".
        let states: Vec<bool> = events
            .iter()
            .filter(|e| e["ev"] == "state")
            .map(|e| e["active"].as_bool().unwrap())
            .collect();
        assert_eq!(states, [true, false]);
    }

    #[test]
    fn a_confirmation_waits_for_the_users_answer() {
        let (mut c, mut brain) = session(Mode::Background, ConfirmPolicy::Ask);
        let brain_side = std::thread::spawn(move || {
            until(&mut brain, ev::INPUT_TEXT_APPEND);
            let ask = json!({ "confirm_id": "k_1", "summary": "send the mail", "countdown_s": 60.0 });
            say(&mut brain, ev::CONFIRM_REQUEST, ask);
            (until(&mut brain, ev::CONFIRM_REPLY), brain)
        });
        let mut asked = 0;
        let events = serve_with(&mut c, vec![Control::Text("send it".into())], &mut NoMic, |e, tx| {
            if e["ev"] == "confirm" {
                asked += 1;
                assert_eq!(e["summary"], "send the mail");
                // An answer for another request changes nothing; then the yes, then the end.
                for control in [
                    Control::Confirm {
                        id: "k_other".into(),
                        approved: true,
                    },
                    Control::Confirm {
                        id: e["id"].as_str().unwrap().into(),
                        approved: true,
                    },
                    Control::Quit,
                ] {
                    let _ = tx.send(control);
                }
            }
        });
        let (sent, _brain) = brain_side.join().unwrap();
        assert_eq!(asked, 1, "the shell hears of a confirmation once: {events:?}");
        let reply = sent.last().unwrap();
        assert!(reply.contains("\"confirm_id\":\"k_1\"") && reply.contains("\"approved\":true"), "{reply}");
        assert!(c.pending.is_empty());
    }

    struct ChunkMic {
        on: bool,
        chunks: Vec<Vec<u8>>,
        log: Vec<&'static str>,
    }

    impl Mic for ChunkMic {
        fn start(&mut self) -> Result<(), String> {
            self.on = true;
            self.log.push("start");
            Ok(())
        }
        fn read(&mut self) -> Vec<u8> {
            if self.on && !self.chunks.is_empty() {
                self.chunks.remove(0)
            } else {
                Vec::new()
            }
        }
        fn stop(&mut self) {
            self.on = false;
            self.log.push("stop");
        }
    }

    #[test]
    fn push_to_talk_sends_the_audio_then_its_end() {
        let (mut c, mut brain) = session(Mode::DryRun, ConfirmPolicy::Ask);
        // Half-scale samples: a level the meter shows.
        let loud: Vec<u8> = std::iter::repeat_n(16384i16.to_le_bytes(), 2400).flatten().collect();
        let mut mic = ChunkMic {
            on: false,
            chunks: vec![loud.clone(), loud],
            log: Vec::new(),
        };
        let brain_side = std::thread::spawn(move || {
            let sent = until(&mut brain, ev::INPUT_AUDIO_END);
            say(&mut brain, ev::SAY, json!({ "text": "heard" }));
            (sent, brain)
        });
        let events = serve_with(&mut c, vec![Control::Talk(true)], &mut mic, |e, tx| {
            // The keys go up once the shell knows it is recording: the first
            // chunk went out in that round, the release reads the rest.
            if e["ev"] == "state" && e["talking"] == true {
                let _ = tx.send(Control::Talk(false));
            }
            if e["type"] == "say" {
                let _ = tx.send(Control::Quit);
            }
        });
        let (sent, _brain) = brain_side.join().unwrap();
        let audio: Vec<&String> = sent.iter().filter(|s| s.starts_with("AudioIn ")).collect();
        assert_eq!(audio, ["AudioIn 4800", "AudioIn 4800"], "{sent:?}");
        // A frame when the keys went down, so the brain sees what the user talks about.
        assert!(sent[0].starts_with("ScreenFrame "), "{sent:?}");
        assert_eq!(mic.log, ["start", "stop"]);
        let meter: Vec<f64> = events
            .iter()
            .filter(|e| e["ev"] == "mic")
            .map(|e| e["level"].as_f64().unwrap())
            .collect();
        assert!(!meter.is_empty() && meter.iter().all(|l| (l - 0.5).abs() < 0.01), "{meter:?}");
    }

    #[test]
    fn a_tape_plays_at_the_pace_it_was_spoken() {
        let mut tape = TapeMic::new(vec![1; 4801]);
        assert!(tape.read().is_empty(), "nothing before the keys go down");
        tape.start().unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let first = tape.read();
        assert!(first.len() >= 1440 && first.len() < 4800 && first.len() % 2 == 0, "{}", first.len());
        std::thread::sleep(Duration::from_millis(120));
        let rest = tape.read();
        assert_eq!(first.len() + rest.len(), 4800, "whole samples, each once");
        assert!(tape.read().is_empty());
        tape.stop();
        assert!(tape.read().is_empty());
    }

    #[test]
    fn a_microphone_that_does_not_start_is_an_error_event_not_the_end() {
        let (mut c, _brain) = session(Mode::DryRun, ConfirmPolicy::Ask);
        let events = serve_with(&mut c, vec![Control::Talk(true), Control::Quit], &mut NoMic, |_, _| {});
        let errors: Vec<&Value> = events.iter().filter(|e| e["type"] == "error").collect();
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0]["data"]["code"], "mic");
        assert!(!events.iter().any(|e| e["talking"] == true));
    }

    #[test]
    fn stop_ends_the_request_and_the_next_one_runs_again() {
        let (mut c, mut brain) = session(Mode::DryRun, ConfirmPolicy::Ask);
        let brain_side = std::thread::spawn(move || {
            let mut sent = until(&mut brain, ev::INPUT_TEXT_APPEND);
            say(&mut brain, ev::LABEL_UPDATED, json!({ "label": "Thinking" }));
            sent.extend(until(&mut brain, ev::INPUT_NACK));
            say(&mut brain, ev::LABEL_UPDATED, json!({ "label": "Paused" }));
            sent.extend(until(&mut brain, ev::INPUT_TEXT_APPEND));
            (sent, brain)
        });
        let mut step = 0;
        let events = serve_with(&mut c, vec![Control::Text("first".into())], &mut NoMic, |e, tx| {
            if e["ev"] != "state" {
                return;
            }
            step += 1;
            let _ = match step {
                1 => tx.send(Control::Stop),
                2 => {
                    assert_eq!(e["stopped"], true);
                    tx.send(Control::Text("second".into()))
                }
                3 => {
                    assert_eq!((e["active"].clone(), e["stopped"].clone()), (true.into(), false.into()));
                    tx.send(Control::Quit)
                }
                _ => Ok(()),
            };
        });
        let (sent, _brain) = brain_side.join().unwrap();
        let nack = sent.iter().find(|s| s.starts_with("computer.input.nack")).unwrap();
        assert!(nack.contains("\"scope\":\"escape\""), "{nack}");
        // A frame before each request: after the stop the session captures again.
        let texts: Vec<usize> = (0..sent.len())
            .filter(|&i| sent[i].starts_with("input.text.append"))
            .collect();
        assert_eq!(texts.len(), 2, "{sent:?}");
        for at in texts {
            assert!(sent[..at].iter().rev().take(2).any(|s| s.starts_with("ScreenFrame ")), "{sent:?}");
        }
        assert_eq!(kinds(&events).iter().filter(|k| **k == "frame").count() >= 2, true);
    }

    #[test]
    fn draw_lines_run_only_for_a_shell_that_draws() {
        for (draws, line, ok) in [
            (true, "box 10 20 30 40 \"here\" keep", true),
            (true, "box #3 \"here\"", false),
            (false, "box 10 20 30 40", false),
        ] {
            let (mut c, mut brain) = session(Mode::Guide, ConfirmPolicy::Ask);
            if draws {
                c.cfg.capabilities.push("draw".into());
            }
            say(
                &mut brain,
                ev::COMMANDS,
                json!({ "cmds": [{ "cmd_id": "c_1", "line": line, "frame_seq": 1, "mode": "guide" }] }),
            );
            let events = serve_with(&mut c, vec![], &mut NoMic, |e, tx| {
                if e["ev"] == "result" {
                    let _ = tx.send(Control::Quit);
                }
            });
            let result = events.iter().find(|e| e["ev"] == "result").unwrap();
            assert_eq!(result["ok"], ok, "{line}: {result}");
            // The shell draws from the command itself, whole.
            let cmd = events.iter().find(|e| e["type"] == ev::COMMANDS).unwrap();
            assert_eq!(cmd["data"]["cmds"][0]["line"], line);
        }
    }

    #[test]
    fn typed_text_never_reaches_the_shell() {
        let raw = encode(
            ev::COMMANDS,
            Some("s_1"),
            0.0,
            1,
            &json!({ "cmds": [{ "cmd_id": "c_1", "line": "type \"hunter2\"" }, { "cmd_id": "c_2", "line": "click 3 4" }] }),
        );
        let event = for_the_shell(&raw).unwrap();
        assert_eq!(event["type"], ev::COMMANDS);
        assert!(!event.to_string().contains("hunter2"), "{event}");
        assert_eq!(event["data"]["cmds"][1]["line"], "click 3 4");
        let query = encode(ev::AX_QUERY, Some("s_1"), 0.0, 2, &json!({ "query_id": "q_1" }));
        assert_eq!(for_the_shell(&query), None);
    }
}
