//! `open "Name"` on Linux: start an installed app by the name its menu entry
//! shows, open a folder in the file manager, or hand a web or mail link to
//! the desktop.
//!
//! Nothing here runs a command the brain wrote. An app starts with the
//! command line of its own desktop entry; a folder or a link goes to
//! `xdg-open` as one argument. The started program does not inherit this
//! client's secrets (`FREEFALL_*`, API keys).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use freefall_client_core::backend::{Launcher, Opened};

/// The launcher of a real desktop session.
pub struct DesktopLauncher;

impl Launcher for DesktopLauncher {
    fn open(&self, target: &str) -> Result<Opened, String> {
        let env = |k: &str| std::env::var(k).ok();
        match resolve(target, &data_dirs(&env), env("HOME").as_deref().map(Path::new))? {
            Target::Link { link, draft } => {
                spawn(&["xdg-open".into(), link], None)?;
                Ok(Opened {
                    kind: if draft { "draft" } else { "url" },
                    app: None,
                })
            }
            Target::App(entry) => {
                spawn(&entry.argv()?, entry.dir.as_deref())?;
                Ok(Opened {
                    kind: "app",
                    app: Some(entry.name),
                })
            }
            Target::Folder(path) => {
                spawn(&["xdg-open".into(), path.to_string_lossy().into_owned()], None)?;
                Ok(Opened {
                    kind: "folder",
                    app: None,
                })
            }
        }
    }
}

/// What a name stands for on this computer.
#[derive(Debug, PartialEq, Eq)]
pub enum Target {
    Link { link: String, draft: bool },
    App(Entry),
    Folder(PathBuf),
}

/// One startable app: a desktop entry that is shown in the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// `org.kde.kolourpaint`, the file name without `.desktop`.
    pub id: String,
    /// `Name=`, the name the menu shows.
    pub name: String,
    /// Every name it answers to, lower case: its names and generic names in
    /// all languages, its id, the last part of its id and its program.
    pub names: Vec<String>,
    /// `Exec=` as written.
    pub exec: String,
    /// The entry file (`%k`).
    pub file: PathBuf,
    /// `Path=`, the working directory.
    pub dir: Option<PathBuf>,
}

/// A link, an app or a folder, in that order. `open_not_found` otherwise.
pub fn resolve(target: &str, dirs: &[PathBuf], home: Option<&Path>) -> Result<Target, String> {
    let target = target.trim();
    let low = target.to_lowercase();
    if low.contains("://") || low.starts_with("mailto:") {
        return if low.starts_with("https://") || low.starts_with("http://") {
            Ok(Target::Link {
                link: target.into(),
                draft: false,
            })
        } else if low.starts_with("mailto:") {
            Ok(Target::Link {
                link: target.into(),
                draft: true,
            })
        } else {
            Err("bad_command: only http, https and mailto links open".into())
        };
    }
    let path_like = target.starts_with('/') || target.starts_with('~');
    if !path_like {
        match find(&entries(dirs), target) {
            Ok(entry) => return Ok(Target::App(entry.clone())),
            Err(Miss::Several(names)) => {
                return Err(format!(
                    "open_not_found: several apps match {target:?}: {}",
                    names.join(", ")
                ));
            }
            Err(Miss::None) => {}
        }
    }
    match folder(target, home) {
        Some(path) => Ok(Target::Folder(path)),
        None => Err("open_not_found".into()),
    }
}

/// Where desktop entries live, the user's own first: `XDG_DATA_HOME`,
/// `XDG_DATA_DIRS`, then the Flatpak and Snap exports a session started
/// outside the desktop may not list.
pub fn data_dirs(env: &dyn Fn(&str) -> Option<String>) -> Vec<PathBuf> {
    let set = |k: &str| env(k).filter(|v| !v.is_empty());
    let home = set("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();
    match (set("XDG_DATA_HOME"), &home) {
        (Some(d), _) => dirs.push(PathBuf::from(d)),
        (None, Some(h)) => dirs.push(h.join(".local/share")),
        (None, None) => {}
    }
    let system = set("XDG_DATA_DIRS").unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    dirs.extend(system.split(':').filter(|d| !d.is_empty()).map(PathBuf::from));
    if let Some(h) = &home {
        dirs.push(h.join(".local/share/flatpak/exports/share"));
    }
    dirs.push("/var/lib/flatpak/exports/share".into());
    dirs.push("/var/lib/snapd/desktop".into());
    let mut seen = HashSet::new();
    dirs.retain(|d| seen.insert(d.clone()));
    dirs
}

/// Every app the menu shows. An id in an earlier directory hides the same id
/// in a later one, shown or not (that is how a user hides a system entry).
pub fn entries(dirs: &[PathBuf]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for dir in dirs {
        let mut files = Vec::new();
        collect(&dir.join("applications"), 0, &mut files);
        files.sort();
        for file in files {
            let Some(id) = file.file_stem().map(|s| s.to_string_lossy().into_owned()) else {
                continue;
            };
            if !seen.insert(id.clone()) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            if let Some(entry) = parse(&text, &id, &file) {
                found.push(entry);
            }
        }
    }
    found
}

fn collect(dir: &Path, depth: u8, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else { return };
    for item in read.flatten() {
        let path = item.path();
        if path.extension().is_some_and(|e| e == "desktop") {
            out.push(path);
        } else if depth < 2 && path.is_dir() {
            collect(&path, depth + 1, out);
        }
    }
}

/// A desktop entry as an app to start: None for one the menu does not show
/// (hidden, not an application, needs a terminal, no command).
pub fn parse(text: &str, id: &str, file: &Path) -> Option<Entry> {
    let mut main = false;
    let (mut name, mut exec, mut dir) = (None, None, None);
    let mut names = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            main = line == "[Desktop Entry]";
            continue;
        }
        if !main || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        let (key, value) = (key.trim(), value.trim());
        let yes = value.eq_ignore_ascii_case("true");
        match key {
            "Type" if value != "Application" => return None,
            "Hidden" | "NoDisplay" | "Terminal" if yes => return None,
            "Name" => name = Some(value.to_string()),
            "Exec" => exec = Some(value.to_string()),
            "Path" if !value.is_empty() => dir = Some(PathBuf::from(value)),
            _ => {}
        }
        let base = key.split('[').next().unwrap_or(key);
        if matches!(base, "Name" | "GenericName") && !value.is_empty() {
            names.push(value.to_lowercase());
        }
    }
    let (name, exec) = (name?, exec?);
    names.push(id.to_lowercase());
    if let Some(last) = id.rsplit('.').next() {
        names.push(last.to_lowercase());
    }
    if let Some(program) = program(&exec) {
        names.push(program.to_lowercase());
    }
    let mut seen = HashSet::new();
    names.retain(|n| seen.insert(n.clone()));
    Some(Entry {
        id: id.into(),
        name,
        names,
        exec,
        file: file.into(),
        dir,
    })
}

/// The program an Exec line starts: `gimp` of `/usr/bin/gimp %U`, and
/// `kolourpaint` of `flatpak run --command=kolourpaint org.kde.kolourpaint`.
fn program(exec: &str) -> Option<String> {
    let words = split(exec).ok()?;
    if let Some(command) = words.iter().find_map(|w| w.strip_prefix("--command=")) {
        return Some(command.to_string());
    }
    let first = words.iter().find(|w| *w != "env" && !w.contains('='))?;
    Path::new(first).file_name().map(|n| n.to_string_lossy().into_owned())
}

#[derive(Debug, PartialEq, Eq)]
pub enum Miss {
    None,
    /// The names of the apps a loose name could mean.
    Several(Vec<String>),
}

/// The app a name means. A name an app answers to exactly wins (the first
/// such app, the user's own entries first). Otherwise a name of three
/// letters or more that is part of exactly one app's names means that app
/// ("paint" is KolourPaint when no other paint program is installed).
pub fn find<'a>(entries: &'a [Entry], name: &str) -> Result<&'a Entry, Miss> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return Err(Miss::None);
    }
    if let Some(entry) = entries.iter().find(|e| e.names.contains(&want)) {
        return Ok(entry);
    }
    if want.chars().count() < 3 {
        return Err(Miss::None);
    }
    let loose: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.names.iter().any(|n| n.contains(&want)))
        .collect();
    let mut apps: Vec<String> = loose.iter().map(|e| e.name.clone()).collect();
    apps.sort();
    apps.dedup();
    match (loose.first(), apps.len()) {
        (None, _) => Err(Miss::None),
        (Some(entry), 1) => Ok(entry),
        _ => {
            apps.truncate(6);
            Err(Miss::Several(apps))
        }
    }
}

/// A folder by path (`/srv/data`, `~/Bilder`) or by its name in the home
/// folder, whatever the case ("downloads" is `~/Downloads`).
fn folder(target: &str, home: Option<&Path>) -> Option<PathBuf> {
    let path = if let Some(rest) = target.strip_prefix('~') {
        home?.join(rest.trim_start_matches('/'))
    } else if target.starts_with('/') {
        PathBuf::from(target)
    } else {
        // A bare name is a folder the user sees in their home folder.
        if target.starts_with('.') || target.contains('/') {
            return None;
        }
        let home = home?;
        let exact = home.join(target);
        if exact.is_dir() {
            exact
        } else {
            let want = target.to_lowercase();
            std::fs::read_dir(home)
                .ok()?
                .flatten()
                .map(|e| e.path())
                .find(|p| {
                    p.is_dir()
                        && p.file_name()
                            .is_some_and(|n| n.to_string_lossy().to_lowercase() == want)
                })?
        }
    };
    path.is_dir().then_some(path)
}

impl Entry {
    /// The command line of `Exec=` with its field codes filled in or left
    /// out: no file or link is passed, `%c` is the name, `%k` the entry file.
    pub fn argv(&self) -> Result<Vec<String>, String> {
        let mut argv = Vec::new();
        for word in split(&self.exec)? {
            if matches!(
                word.as_str(),
                "%f" | "%F" | "%u" | "%U" | "%d" | "%D" | "%n" | "%N" | "%v" | "%m" | "%i"
            ) {
                continue;
            }
            let mut out = String::new();
            let mut chars = word.chars();
            while let Some(c) = chars.next() {
                if c != '%' {
                    out.push(c);
                    continue;
                }
                match chars.next() {
                    Some('%') => out.push('%'),
                    Some('c') => out.push_str(&self.name),
                    Some('k') => out.push_str(&self.file.to_string_lossy()),
                    _ => {}
                }
            }
            argv.push(out);
        }
        if argv.is_empty() {
            return Err("open_not_found: that app's menu entry has no command".into());
        }
        Ok(argv)
    }
}

/// The words of an Exec line (Desktop Entry Specification): split at spaces,
/// double quotes keep spaces, a backslash inside quotes takes the next
/// character as it is.
fn split(exec: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            '\\' if quoted => word.push(chars.next().ok_or("open_not_found: broken menu entry")?),
            c if c.is_whitespace() && !quoted => {
                if any || !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                any = false;
            }
            c => word.push(c),
        }
    }
    if quoted {
        return Err("open_not_found: broken menu entry".into());
    }
    if any || !word.is_empty() {
        words.push(word);
    }
    Ok(words)
}

/// Is this one of the client's own secrets, which a started app must not get?
fn secret(key: &str) -> bool {
    key.starts_with("FREEFALL_") || key.ends_with("_API_KEY") || key.ends_with("_TOKEN")
}

/// Start it on its own: no terminal, its own process group, so it outlives
/// this client and a stop of the client is not a stop of the app.
fn spawn(argv: &[String], dir: Option<&Path>) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    for (key, _) in std::env::vars_os() {
        if secret(&key.to_string_lossy()) {
            command.env_remove(key);
        }
    }
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|err| format!("open_not_found: {} did not start ({err})", argv[0]))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const KOLOURPAINT: &str = "[Desktop Entry]\nType=Application\nName=KolourPaint\nName[de]=KolourPaint\n\
        GenericName=Paint Program\nGenericName[de]=Mal- und Zeichenprogramm\n\
        Exec=/usr/bin/flatpak run --branch=stable --command=kolourpaint --file-forwarding org.kde.kolourpaint @@u %u @@\n\
        [Desktop Action new]\nName=Something else\nExec=false\n";

    fn entry(id: &str, text: &str) -> Entry {
        parse(text, id, Path::new("/x/applications").join(format!("{id}.desktop")).as_path()).unwrap()
    }

    fn app(id: &str, name: &str, exec: &str) -> Entry {
        entry(id, &format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\n"))
    }

    #[test]
    fn an_app_answers_to_its_names_its_id_and_its_program() {
        let e = entry("org.kde.kolourpaint", KOLOURPAINT);
        assert_eq!(e.name, "KolourPaint");
        for name in [
            "kolourpaint",
            "paint program",
            "mal- und zeichenprogramm",
            "org.kde.kolourpaint",
        ] {
            assert!(e.names.contains(&name.to_string()), "{name}: {:?}", e.names);
        }
        assert!(!e.names.contains(&"something else".to_string()));
    }

    #[test]
    fn the_command_line_is_the_entrys_own_without_field_codes() {
        let e = entry("org.kde.kolourpaint", KOLOURPAINT);
        assert_eq!(
            e.argv().unwrap(),
            [
                "/usr/bin/flatpak",
                "run",
                "--branch=stable",
                "--command=kolourpaint",
                "--file-forwarding",
                "org.kde.kolourpaint",
                "@@u",
                "@@"
            ]
        );
        let e = app("x", "My App", r#"sh -c "echo \"a b\" 100%% %c" --name=%c %k %F"#);
        assert_eq!(
            e.argv().unwrap(),
            [
                "sh",
                "-c",
                "echo \"a b\" 100% My App",
                "--name=My App",
                "/x/applications/x.desktop"
            ]
        );
        assert!(app("y", "Y", r#"sh "unfinished"#).argv().is_err());
    }

    #[test]
    fn entries_the_menu_does_not_show_do_not_start() {
        let base = "[Desktop Entry]\nName=A\nExec=a\n";
        for extra in [
            "Type=Link\n",
            "Hidden=true\n",
            "NoDisplay=true\n",
            "Terminal=true\n",
        ] {
            assert!(parse(&format!("{base}{extra}"), "a", Path::new("a.desktop")).is_none(), "{extra}");
        }
        assert!(parse("[Desktop Entry]\nName=A\n", "a", Path::new("a.desktop")).is_none());
        assert!(parse(base, "a", Path::new("a.desktop")).is_some());
    }

    #[test]
    fn an_exact_name_wins_and_a_loose_one_must_mean_one_app() {
        let apps = vec![
            entry("org.kde.kolourpaint", KOLOURPAINT),
            app("firefox", "Firefox", "firefox %u"),
            app("org.kde.dolphin", "Dolphin", "dolphin %u"),
        ];
        assert_eq!(find(&apps, "KolourPaint").unwrap().id, "org.kde.kolourpaint");
        assert_eq!(find(&apps, " paint ").unwrap().id, "org.kde.kolourpaint");
        assert_eq!(find(&apps, "Zeichenprogramm").unwrap().id, "org.kde.kolourpaint");
        assert_eq!(find(&apps, "dolphin").unwrap().id, "org.kde.dolphin");
        assert_eq!(find(&apps, "Notepad"), Err(Miss::None));
        assert_eq!(find(&apps, "fi"), Err(Miss::None));
        let mut two = apps.clone();
        two.push(app("tuxpaint", "Tux Paint", "tuxpaint"));
        assert_eq!(
            find(&two, "paint"),
            Err(Miss::Several(vec!["KolourPaint".into(), "Tux Paint".into()]))
        );
        assert_eq!(find(&two, "Tux Paint").unwrap().id, "tuxpaint");
    }

    #[test]
    fn a_name_is_a_link_an_app_or_a_folder() {
        let root = std::env::temp_dir().join(format!("freefall-launch-{}", std::process::id()));
        let apps = root.join("data/applications/kde");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::create_dir_all(root.join("home/Downloads")).unwrap();
        std::fs::create_dir_all(root.join("home/.secret")).unwrap();
        std::fs::write(apps.join("org.kde.kolourpaint.desktop"), KOLOURPAINT).unwrap();
        let (dirs, home) = ([root.join("none"), root.join("data")], root.join("home"));
        let resolve = |name: &str| resolve(name, &dirs, Some(&home));
        assert!(matches!(resolve("Paint"), Ok(Target::App(e)) if e.name == "KolourPaint"));
        assert_eq!(resolve("downloads"), Ok(Target::Folder(home.join("Downloads"))));
        assert_eq!(resolve("~/Downloads"), Ok(Target::Folder(home.join("Downloads"))));
        assert_eq!(resolve(".secret"), Err("open_not_found".into()));
        assert_eq!(resolve("Notepad"), Err("open_not_found".into()));
        assert_eq!(
            resolve("https://example.com/a"),
            Ok(Target::Link {
                link: "https://example.com/a".into(),
                draft: false
            })
        );
        assert!(matches!(resolve("mailto:a@example.com"), Ok(Target::Link { draft: true, .. })));
        assert!(resolve("file:///etc/passwd").unwrap_err().starts_with("bad_command"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn apps_are_looked_for_in_the_users_folder_first() {
        let env = |k: &str| match k {
            "HOME" => Some("/home/u".to_string()),
            "XDG_DATA_DIRS" => Some("/usr/share:/var/lib/flatpak/exports/share".to_string()),
            _ => None,
        };
        let dirs: Vec<String> = data_dirs(&env).iter().map(|d| d.to_string_lossy().into_owned()).collect();
        assert_eq!(
            dirs,
            [
                "/home/u/.local/share",
                "/usr/share",
                "/var/lib/flatpak/exports/share",
                "/home/u/.local/share/flatpak/exports/share",
                "/var/lib/snapd/desktop"
            ]
        );
    }

    #[test]
    fn a_started_app_does_not_get_the_clients_secrets() {
        for key in ["FREEFALL_OWNER_TOKEN", "ANTHROPIC_API_KEY", "GITHUB_TOKEN"] {
            assert!(secret(key), "{key}");
        }
        for key in ["HOME", "DISPLAY", "WAYLAND_DISPLAY", "XDG_RUNTIME_DIR", "PATH"] {
            assert!(!secret(key), "{key}");
        }
    }
}
