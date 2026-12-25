//! The microphone behind push to talk on Linux.
//!
//! Records with the desktop's own tool, `pw-record` (PipeWire), and reads
//! its raw output: PCM16, 24 kHz, mono, what the brain transcribes. No audio
//! library is linked for it. The recorder runs only between `start` and
//! `stop`, so the desktop's microphone indicator is on only while the talk
//! keys are held. Nothing is written to disk.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

use freefall_client_core::app::Mic;

/// The recorder's command line. `source` is a PipeWire node name or serial
/// (`pactl list short sources`); None records from the desktop's default.
pub fn recorder(source: Option<&str>) -> Vec<String> {
    let mut argv: Vec<String> = [
        "pw-record",
        "--raw",
        "--format",
        "s16",
        "--rate",
        "24000",
        "--channels",
        "1",
        "--latency",
        "20ms",
    ]
    .map(String::from)
    .to_vec();
    if let Some(source) = source {
        argv.push("--target".into());
        argv.push(source.into());
    }
    argv.push("-".into());
    argv
}

/// A source name as the recorder may get it: a node name or serial, never
/// an option (a name starting with `-` would be read as one).
pub fn valid_source(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-:+".contains(c))
}

pub struct PipeWireMic {
    source: Option<String>,
    child: Option<Child>,
    chunks: Option<Receiver<Vec<u8>>>,
    /// An odd byte kept for the next read: a sample is two bytes.
    odd: Option<u8>,
}

impl PipeWireMic {
    pub fn new(source: Option<String>) -> Self {
        PipeWireMic {
            source,
            child: None,
            chunks: None,
            odd: None,
        }
    }
}

impl Mic for PipeWireMic {
    fn start(&mut self) -> Result<(), String> {
        self.stop();
        let argv = recorder(self.source.as_deref());
        let mut child = Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("could not start pw-record ({e}): install pipewire-bin, or its package on your distribution"))?;
        let mut out = child.stdout.take().ok_or("pw-record has no output")?;
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // 100 ms of audio at most per chunk; ends when the recorder does.
            let mut buf = [0u8; 4800];
            while let Ok(n) = out.read(&mut buf) {
                if n == 0 || tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        self.child = Some(child);
        self.chunks = Some(rx);
        Ok(())
    }

    fn read(&mut self) -> Vec<u8> {
        let Some(rx) = &self.chunks else {
            return Vec::new();
        };
        let mut pcm: Vec<u8> = self.odd.take().into_iter().collect();
        while let Ok(chunk) = rx.try_recv() {
            pcm.extend(chunk);
        }
        if pcm.len() % 2 == 1 {
            self.odd = pcm.pop();
        }
        pcm
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.chunks = None;
        self.odd = None;
    }
}

impl Drop for PipeWireMic {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorder_asks_for_what_the_brain_transcribes() {
        let line = recorder(None).join(" ");
        assert_eq!(
            line,
            "pw-record --raw --format s16 --rate 24000 --channels 1 --latency 20ms -"
        );
        let named = recorder(Some("alsa_input.pci-0000_00_1f.3.analog-stereo"));
        assert_eq!(
            &named[named.len() - 3..],
            ["--target", "alsa_input.pci-0000_00_1f.3.analog-stereo", "-"]
        );
    }

    #[test]
    fn a_source_name_is_never_an_option() {
        assert!(valid_source("alsa_input.usb-Jabra_EVOLVE_20-00.mono-fallback"));
        assert!(valid_source("62"));
        assert!(valid_source("bluez_input.AA:BB:CC:DD:EE:FF"));
        assert!(!valid_source("--target"));
        assert!(!valid_source("-"));
        assert!(!valid_source(""));
        assert!(!valid_source("a b"));
        assert!(!valid_source("x;rm"));
    }
}
