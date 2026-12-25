# The Freefall bar for Linux

The headless Linux client runs one request from a terminal. This is the rest
of the desktop experience: a tray icon, a bar to type or talk to, the user's
own answer to confirmations, real pointer and keyboard input (Drive mode),
and an overlay the brain draws on (Guide mode).

```
tray icon + bar + overlay   (this folder: Python, PyQt6/QML)
        | JSON lines on stdin/stdout
freefall-linux app          (clients/linux/src/app.rs, clients/core/src/app.rs)
        | WebSocket, owner token
freefall serve              (the brain, started by the bar)
```

## Run it

Needs: the distribution's PyQt6 with QtQuick (`python3-pyqt6`,
`python3-pyqt6.qtquick` on Debian and Ubuntu), `pw-record` (`pipewire-bin`)
for push to talk, and a build of `freefall-linux` with the `pipewire`
feature. On KDE Plasma 6 the bar and the overlay are layer-shell surfaces
(`qml6-module-org-kde-layershell`); elsewhere they are ordinary windows that
ask to stay on top.

```
cd clients && cargo build --release -p freefall-linux --features pipewire
clients/linux/shell/freefall-shell          # or: clients/linux/shell/install.sh
```

From a checkout the bar uses the checkout's `.venv` for the brain and the
newest `clients/target/*/freefall-linux`. `FREEFALL_BRAIN_PYTHON` and
`FREEFALL_LINUX_CLIENT` name others.

## What it does

| | |
|---|---|
| The orb | Freefall sits at the top centre of the screen as a small orb with a pill under it: grey while it connects, bright while it is ready, turning while it works, swelling with your voice while you talk. The pill names the state or the request being worked on, has the stop button while there is something to stop, and an orange dot in Drive. A click on the orb opens the panel to type, talk, switch Guide and Drive, and read the history; a question opens it by itself. ("The bar" below means this.) |
| Answers | What Freefall says is written onto the screen: a dot lands, writes the words into a small dark capsule word by word, and steps aside. It lands next to where Freefall last worked or pointed in this request (the last click, drag or marking: below it, or above when there is no room), and in the upper middle when nothing was pointed at. Your own spoken words appear the same way in a light capsule. |
| Type | Enter sends the request. Esc stops a running one. |
| Talk | Hold the `Mic` button, or the talk shortcut (Wayland: bound through the GlobalShortcuts portal, the desktop asks once; default `Ctrl+Meta+Space`). Speech is transcribed by the brain, locally with `parakeet:v3` unless the settings say otherwise. |
| Modes (tray menu; the mode button of the bar switches Guide and Drive) | Dry run: plans, posts nothing. Guide: explains and draws, never acts. One app: acts on one named app through its accessibility tree, not the pointer. Drive: your real pointer and keyboard. |
| Drive | Where the bar starts: Freefall acts. It asks before the first run, and the yes is kept in the settings (a no takes it back), so it is not asked at every start. On Wayland the desktop's own remote-control dialog asks again. In Guide, asked to do something, it offers the switch to Drive and then does it, instead of writing a tutorial. |
| Open apps | The brain writes `open "Name"`; the client starts the app from its own menu entry (also Flatpak and Snap apps), opens a folder in the file manager or a web link in the browser. Nothing else is run. |
| Confirmations | Shown in the bar with Yes and No. Nothing risky runs on a timer. |
| Stop | The Stop button, Esc in the bar, the stop shortcut (`Meta+Esc` on Wayland, Esc twice on X11) or `freefall-linux stop`. A stop ends the request; the next request starts again. |
| Drawings | Boxes, circles, arrows, ink, numbered steps, labels and cards land on the overlay, on the frame they were planned on. The answer card is shown in the bar. `Clear drawings` in the tray menu tells the brain too. |
| Pictures | Asked for a picture ("draw a dragon"), Freefall draws it in a paint program with the mouse: by default JS Paint in the browser (`paint_app`, a page or an app name; opened if it is not on the screen). The whole figure first, then the details, over several turns with a look at the canvas in between. The pointer rests a frame on every point of a stroke, so the paint program sees each of them (posted all at once, a browser kept one point in five and a gear came out as a lopsided polygon). While Freefall works with the mouse the history stays folded, so it does not lie over the canvas; a click on the orb opens it. Lines on the screen itself are only for showing something and are gone when the task is done. With `paint_app` empty the picture is drawn on the screen instead (coloured strokes that stay). |
| Reading a page | For a sum or a count of a list the browser page is read as text, all of it at once and not only the screen (over the accessibility bus; password fields are never read). Chrome gives its pages only when it is started for it: run `clients/linux/scripts/page-text-browser.sh install` once and start the browser again. Without that, or in a window that is no browser page, the list is read to its end screen by screen. The values are named in the answer. Where no page text comes back, the page is read one screen a turn with Page Down, every screen noted (all notes of the task stay in view), so a list of fourteen entries takes seven turns and nothing is read twice. A `scroll` is in screenshot pixels: on a screen sent at half its size the wheel turns twice as far. A request that follows (`and the monthly rate in total?`) sees the answer before and does not read the page again. |
| Credit | The pill shows what is left of the Anthropic key's monthly credit (`credit_budget`, new on `credit_day`): counted from the tokens of every call, because the API has no call for it; type the Console's number into the field behind the gear to set it. With nothing left (by the count, or because the API says so) the bar goes on with the ChatGPT subscription and gives the request again; when the credit is new it goes back. The gear switches between the two by hand. |

Before the first frame leaves the computer the bridge asks for consent, names
who receives the screen, and the bar shows that question as it is.

## Settings

`~/.config/freefall/shell.json` (all optional):

```json
{
  "mode": "guide",
  "provider": "anthropic:claude-haiku-5-5",
  "providers": ["chatgpt:", "anthropic:claude-haiku-5-5"],
  "stt": "parakeet:v3",
  "mic": "alsa_input.usb-My_Headset-00.mono-fallback",
  "talk_key": "CTRL+LOGO+space",
  "speak": false
}
```

Keys for hosted models are read from the environment, or from
`~/.config/freefall/keys.env` (`NAME=value` lines; used only when the file is
yours and no one else can read it). They are passed to the brain only.

## Limits on Linux

- Wayland shows no global keys to a client: the stop is the stop shortcut,
  not Esc twice, and the bar cannot see that you took the pointer over.
- A full-screen frame on Wayland cannot leave password managers out. Use One
  app mode (`--private`) when one is open, or close it.
- Drawings on an accessibility element (`box #3`) are refused; the brain
  draws at coordinates instead.
- The overlay covers one screen: the one the frame was captured from must be
  the one the overlay is on.
- Live mode (a realtime voice model) is not wired up.

## Tests

```
cd clients && cargo test -p freefall-client-core -p freefall-linux
cd clients/linux/shell && QT_QPA_PLATFORM=offscreen python3 -m unittest discover -s tests
```

`tests/e2e_shell.py` runs the whole bar once on the current display (Xvfb is
enough) and `tests/e2e_windows.py` opens the windows without a brain.
