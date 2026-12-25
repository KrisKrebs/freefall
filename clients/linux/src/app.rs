//! `freefall-linux app`: the long session behind a desktop shell.
//!
//! ```text
//! freefall-linux app [--brain URL] [--mode dry-run|background|guide|drive] [--private NAME|pid:N]
//!                    [--drive-consent] [--draw] [--mic SOURCE] [--talk-key KEYS]
//!                    [--max-width N] [--show-password-managers] [--fake]
//! ```
//!
//! The shell (bar, tray icon, overlay) starts this, writes controls to its
//! stdin and reads events from its stdout, one JSON object per line
//! (`freefall_client_core::app`). Standard output carries nothing else.
//!
//! What the headless run cannot do and this can, because a person sits in
//! front of the shell:
//!
//! - Drive mode. The shell asks the user in its own window first and passes
//!   `--drive-consent`; without the flag drive is refused as before. On
//!   Wayland the desktop's own remote-control dialog asks again. The brain
//!   honours the consent only from the app that started it (the owner token
//!   in the environment) or with `drive_allowed` in its config.
//! - Confirmations: the user answers them (`confirm` event, `confirm`
//!   control) instead of a fixed no.
//! - Push to talk: `talk` controls record the microphone ([`crate::mic`]).
//!   With `--talk-key` the desktop also binds a global shortcut (Wayland:
//!   the GlobalShortcuts portal; the user confirms the keys there) that
//!   talks while it is held.
//! - Drawing: with `--draw` the client declares the `draw` capability and
//!   the shell draws what the brain sends, with the `frame` events mapping a
//!   frame's pixels to the screen.
//!
//! The consent before the first frame is the same gate and the same file as
//! the headless run; the question goes to the shell as a `consent` event.

use std::io::{BufRead, Write};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

use freefall_client_core::app::{self, Control, Mic, NoMic, TapeMic};
use freefall_client_core::consent::{self, Gate};
use freefall_client_core::disclosure;
use freefall_client_core::fakes;
use freefall_client_core::protocol::{DEFAULT_BRAIN_URL, Mode};
use freefall_client_core::runner::{self, Args, FAKE_TARGET};
use freefall_client_core::safety::ConfirmPolicy;
use freefall_client_core::session::Client;
use freefall_client_core::transport::WsTransport;
use serde_json::{Value, json};

use crate::mic::{PipeWireMic, valid_source};
use crate::{CLIENT_NAME, real_backends, require_monitor, user_monitor, with_cause};

pub const USAGE: &str = "usage: freefall-linux app [--brain URL] [--mode dry-run|background|guide|drive] \
[--private NAME|pid:N] [--drive-consent] [--draw] [--mic SOURCE] [--talk-key KEYS] [--max-width N] \
[--show-password-managers] [--fake]
Controls on stdin and events on stdout, one JSON object per line. Started by a desktop shell.";

#[derive(Debug, Clone, PartialEq)]
pub struct AppArgs {
    pub run: Args,
    /// The shell asked the user and they agreed to real pointer and keyboard input.
    pub drive_consent: bool,
    /// The shell draws shapes, cards and ink.
    pub draw: bool,
    /// How many frames back a line may be planned on (long drawing turns); None: the default.
    pub keep_frames: Option<usize>,
    /// The PipeWire source push to talk records from; None: the default.
    pub mic: Option<String>,
    /// The keys asked for as the push-to-talk shortcut (the desktop may bind
    /// others); None: no shortcut, only the shell's own button.
    pub talk_key: Option<String>,
}

pub fn parse_args(args: &[String]) -> Result<AppArgs, String> {
    let mut a = AppArgs {
        run: Args {
            brain: DEFAULT_BRAIN_URL.into(),
            text: None,
            mode: Mode::DryRun,
            private: None,
            fake: false,
            seconds: 0,
            yes: false,
            show_password_managers: false,
        },
        drive_consent: false,
        draw: false,
        keep_frames: None,
        mic: None,
        talk_key: None,
    };
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--brain" => a.run.brain = value()?,
            "--mode" => a.run.mode = Mode::parse(&value()?).ok_or("mode is dry-run, background, guide or drive")?,
            "--private" => a.run.private = Some(value()?),
            "--drive-consent" => a.drive_consent = true,
            "--draw" => a.draw = true,
            "--keep-frames" => {
                a.keep_frames = Some(value()?.parse().map_err(|_| "--keep-frames takes a number of frames")?);
            }
            "--mic" => {
                let source = value()?;
                if !valid_source(&source) {
                    return Err("--mic takes a PipeWire source name or serial (pactl list short sources)".into());
                }
                a.mic = Some(source);
            }
            "--talk-key" => {
                let keys = value()?;
                let named = |k: &str| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if !keys.split('+').all(named) {
                    return Err("--talk-key takes keys like CTRL+LOGO+space".into());
                }
                a.talk_key = Some(keys);
            }
            "--fake" => a.run.fake = true,
            "--show-password-managers" => a.run.show_password_managers = true,
            "--help" | "-h" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    // The user's yes to real input is the shell's to ask for; a session
    // without it never drives.
    if a.run.mode == Mode::Drive && !a.drive_consent {
        return Err("drive mode needs --drive-consent: the shell asks the user before it passes it".into());
    }
    if a.run.mode == Mode::Background && a.run.private.is_none() {
        return Err("background mode acts on one app: add --private APP".into());
    }
    Ok(a)
}

fn emit(event: Value) {
    let mut out = std::io::stdout().lock();
    // A shell that went away ends the session through the closed stdin.
    let _ = writeln!(out, "{event}");
    let _ = out.flush();
}

fn log(text: impl Into<String>) {
    emit(json!({ "ev": "log", "text": text.into() }));
}

/// Read the shell's controls on a thread. A closed stdin is a `quit`, which
/// ends the session: a shell that crashed never leaves an agent running.
fn controls() -> (Sender<Control>, Receiver<Control>) {
    let (tx, rx) = channel();
    let out = tx.clone();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            match app::parse_control(&line) {
                Ok(control) => {
                    if tx.send(control).is_err() {
                        break;
                    }
                }
                Err(why) => log(format!("control ignored: {why}")),
            }
        }
        let _ = tx.send(Control::Quit);
    });
    (out, rx)
}

/// The consent question as an event; the answer is the next `consent`
/// control. Anything else the shell sends meanwhile is dropped: no request
/// runs before the yes. None when the shell went away.
fn ask_the_shell(rx: Rc<Receiver<Control>>, recipients: Vec<String>) -> consent::Ask {
    Box::new(move |question| {
        emit(json!({ "ev": "consent", "question": question, "recipients": recipients }));
        loop {
            match rx.recv() {
                Ok(Control::Consent(true)) => return Some("y".into()),
                Ok(Control::Consent(false)) => return Some("n".into()),
                Ok(Control::Quit) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    })
}

pub fn main(args: &[String]) -> i32 {
    let (args, max_width) = match crate::take_max_width(args.to_vec()) {
        Ok(split) => split,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    if let Some(width) = max_width {
        crate::pixels::set_frame_width(width);
    }
    let a = match parse_args(&args) {
        Ok(a) => a,
        Err(e) if e == USAGE => {
            println!("{e}");
            return 0;
        }
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    match run(&a) {
        Ok(()) => 0,
        Err(e) => {
            emit(json!({ "ev": "fatal", "error": e }));
            1
        }
    }
}

#[cfg(target_os = "linux")]
fn talk_shortcut(keys: &str, held: impl Fn(bool) + Send + Sync + 'static) -> Result<String, String> {
    if crate::display::detect(&|k| std::env::var(k).ok()) != crate::display::DisplayServer::Wayland {
        return Err("global shortcuts need the Wayland GlobalShortcuts portal; use the bar's button".into());
    }
    crate::portal_dbus::start_talk_shortcut(keys, held)
}

#[cfg(not(target_os = "linux"))]
fn talk_shortcut(_keys: &str, _held: impl Fn(bool) + Send + Sync + 'static) -> Result<String, String> {
    Err("not on this OS".into())
}

fn run(a: &AppArgs) -> Result<(), String> {
    let (tx, rx) = controls();
    let rx = Rc::new(rx);
    emit(json!({ "ev": "starting", "mode": a.run.mode.as_str(), "private": a.run.private }));
    // On Wayland this is where the desktop asks what to share (and, for
    // drive, whether to allow remote control).
    let (backends, target, monitor, stops, sharing) = if a.run.fake {
        let backends = fakes::backends(a.run.private.as_ref().map(|_| FAKE_TARGET)).0;
        (backends, FAKE_TARGET, None, Vec::new(), None)
    } else {
        let real = real_backends(a.run.mode, a.run.private.as_deref())?;
        let monitor =
            require_monitor(a.run.mode, real.monitor).map_err(|why| with_cause(why, real.monitor_error))?;
        (
            real.backends,
            real.target.unwrap_or(FAKE_TARGET),
            Some(monitor),
            real.stops.lines(),
            Some(crate::disclosure(&a.run, &real.stops)),
        )
    };
    let mut cfg = runner::session_config(CLIENT_NAME, &a.run, &backends, target, None)?;
    cfg.confirm = ConfirmPolicy::Ask;
    cfg.drive_consent = a.run.mode == Mode::Drive && a.drive_consent;
    if backends.launcher.is_some() {
        // `open "Name"` starts an app from its menu entry (launch.rs).
        cfg.capabilities.push("open".into());
    }
    // The text of the browser pages on show, when the brain asks (atspi::read_pages).
    cfg.capabilities.push("page.text".into());
    if a.draw {
        cfg.capabilities.push("draw".into());
        // The overlay is a window like any other: a full-screen frame shows
        // the drawings, and the brain tells the model which marks are its own.
        if a.run.private.is_none() {
            cfg.capabilities.push("draw.visible".into());
        }
    }
    let verified = cfg.owner_token.is_some();
    let transport = WsTransport::connect(&a.run.brain, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, transport, backends);
    if let Some(monitor) = monitor {
        c.set_user_monitor(user_monitor(monitor));
    }
    if let Some(frames) = a.keep_frames {
        c.set_keep_frames(frames);
    }
    let created = c.start(Duration::from_secs(5))?;
    let mut recipients = disclosure::recipients(&created, &disclosure::env_base_url);
    recipients.extend(disclosure::brain_recipient(&a.run.brain));
    emit(json!({
        "ev": "ready",
        "session": created.session,
        "brain": created.brain,
        "verified": verified,
        "provider": created.provider,
        "decider": created.decider,
        "stt": created.stt,
        "voice_local": created.voice_local,
        "recipients": recipients,
        "mode": a.run.mode.as_str(),
        "private": a.run.private,
        "stops": stops,
    }));
    // The talk shortcut sends the same controls as the shell's button.
    if let Some(keys) = a.talk_key.as_deref().filter(|_| !a.run.fake) {
        let tx = std::sync::Mutex::new(tx.clone());
        match talk_shortcut(keys, move |down| {
            if let Ok(tx) = tx.lock() {
                let _ = tx.send(Control::Talk(down));
            }
        }) {
            Ok(bound) => emit(json!({ "ev": "talk_key", "keys": bound })),
            Err(why) => log(format!("no talk shortcut: {why}")),
        }
    }
    // Real sessions: the user accepts the recipients before the first frame.
    if !a.run.fake {
        let mut gate = Gate::new(consent::default_path(), false, ask_the_shell(rx.clone(), recipients.clone()));
        if let Some(sharing) = sharing {
            gate = gate.sharing(sharing);
        }
        gate.check(&recipients, &mut |line| log(line))?;
    }
    let mut mic: Box<dyn Mic> = if a.run.fake {
        // A recording as the microphone (tests of the path to the brain).
        match std::env::var_os("FREEFALL_FAKE_MIC") {
            Some(path) => Box::new(TapeMic::new(std::fs::read(&path).map_err(|e| format!("FREEFALL_FAKE_MIC: {e}"))?)),
            None => Box::new(NoMic),
        }
    } else {
        Box::new(PipeWireMic::new(a.mic.clone()))
    };
    app::serve(&mut c, &rx, mic.as_mut(), &mut emit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn drive_needs_the_users_yes_from_the_shell() {
        let refused = parse_args(&s(&["--mode", "drive"])).unwrap_err();
        assert!(refused.contains("--drive-consent"), "{refused}");
        let a = parse_args(&s(&["--mode", "drive", "--drive-consent"])).unwrap();
        assert_eq!((a.run.mode, a.drive_consent), (Mode::Drive, true));
        // The flag alone starts no drive session.
        let dry = parse_args(&s(&["--drive-consent"])).unwrap();
        assert_eq!(dry.run.mode, Mode::DryRun);
        // The headless run still refuses drive.
        assert!(runner::parse_args(&s(&["--mode", "drive"])).is_err());
    }

    #[test]
    fn the_shell_flags_parse_and_bad_ones_are_refused() {
        let a = parse_args(&s(&["--mode", "background", "--private", "kate", "--draw", "--mic", "62", "--fake"])).unwrap();
        assert_eq!(a.run.private.as_deref(), Some("kate"));
        assert!(a.draw && a.run.fake);
        assert_eq!(a.mic.as_deref(), Some("62"));
        assert_eq!(a.run.text, None, "requests come as controls, never as a flag");
        assert!(parse_args(&s(&["--mode", "background"])).is_err());
        assert!(parse_args(&s(&["--mic", "--target"])).is_err());
        let keys = parse_args(&s(&["--talk-key", "CTRL+LOGO+space"])).unwrap();
        assert_eq!(keys.talk_key.as_deref(), Some("CTRL+LOGO+space"));
        assert!(parse_args(&s(&["--talk-key", "CTRL+ space"])).is_err());
        assert!(parse_args(&s(&["--text", "hi"])).is_err());
        assert_eq!(parse_args(&s(&["--help"])).unwrap_err(), USAGE);
    }
}
