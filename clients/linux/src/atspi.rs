//! AT-SPI accessibles to the core's normalized nodes, and the walk over one
//! application's tree.
//!
//! The walk is pure over [`Source`]: the real source talks D-Bus
//! (`atspi_dbus`, Linux only), tests use a scripted one. Rules it keeps:
//!
//! - Only the application whose D-Bus connection pid is the bound target
//!   (and whose /proc start time matches) is walked. Other applications'
//!   trees are never read: for them only the pid of the connection is asked.
//! - Password text is never read: no Text call is made on it, and nothing
//!   under it is walked or listed. The field itself is listed by role and
//!   frame only (`privacy::SECURE_ROLE`), and whether it has focus is read
//!   from its state set, so typing into it can be refused without a yes.
//! - Hidden subtrees (no SHOWING state) are skipped, and the walk is capped.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use freefall_client_core::privacy::{AxNode, ProcessProbe, SECURE_ROLE, TargetBinding};
use freefall_client_core::protocol::PageText;

/// AT-SPI role name (Accessible.GetRoleName) to a normalized role. The second
/// value is true for protected text, listed by role and frame only.
pub fn role(name: &str) -> (&'static str, bool) {
    match name {
        "password text" => ("field", true),
        "push button" | "toggle button" | "button" => ("button", false),
        "text" | "entry" | "editbar" => ("field", false),
        "terminal" => ("terminal", false), // not a text field for the focus floor: Return runs a command
        "link" => ("link", false),
        "page tab" => ("tab", false),
        "menu item" | "check menu item" | "radio menu item" => ("menuitem", false),
        "table cell" => ("cell", false),
        "list item" | "table row" | "tree item" => ("row", false),
        "check box" => ("checkbox", false),
        "radio button" => ("radio", false),
        "combo box" => ("combobox", false),
        "slider" | "spin button" => ("slider", false),
        "label" | "static" | "paragraph" | "heading" | "caption" => ("text", false),
        "image" | "icon" => ("image", false),
        "frame" | "window" | "dialog" => ("window", false),
        _ => ("group", false),
    }
}

/// ATSPI_ROLE_PASSWORD_TEXT in AtspiRole (the numeric role, checked as well
/// as the name so a translated role name can not hide a password field).
pub const ROLE_PASSWORD_TEXT: u32 = 40;

/// AtspiRole values of a dialog, an alert and a file chooser: containers
/// whose title and text are the context of the buttons in them (checked as
/// well as the role names, which can be translated).
pub const ROLE_ALERT: u32 = 2;
pub const ROLE_DIALOG: u32 = 16;
pub const ROLE_FILE_CHOOSER: u32 = 19;

/// A dialog, alert or file chooser, by numeric role or role name. Web
/// dialogs (role="dialog", role="alertdialog") map to these in browsers.
pub fn is_dialog(role: u32, role_name: &str) -> bool {
    matches!(role, ROLE_ALERT | ROLE_DIALOG | ROLE_FILE_CHOOSER) || is_dialog_name(role_name)
}

fn is_dialog_name(role_name: &str) -> bool {
    matches!(role_name, "dialog" | "alert" | "file chooser")
}

/// AtspiStateType bits used here.
pub mod state {
    pub const ACTIVE: u32 = 1;
    pub const CHECKED: u32 = 4;
    pub const ENABLED: u32 = 8;
    pub const FOCUSED: u32 = 12;
    pub const SENSITIVE: u32 = 24;
    pub const SHOWING: u32 = 25;
    pub const VISIBLE: u32 = 30;
}

/// Whether `bit` is set in an AT-SPI state set (`au`, 32 states per word).
pub fn has_state(states: &[u32], bit: u32) -> bool {
    states
        .get((bit / 32) as usize)
        .is_some_and(|w| w & (1 << (bit % 32)) != 0)
}

#[derive(Debug, Clone, Default)]
pub struct Accessible {
    pub role_name: String,
    pub name: String,
    pub description: String,
    /// Text interface contents; never read for protected text.
    pub text: Option<String>,
    /// STATE_ENABLED / STATE_SENSITIVE.
    pub enabled: bool,
    /// STATE_FOCUSED.
    pub focused: bool,
    /// Component.GetExtents mapped to frame pixels by the backend.
    pub rect: [i64; 4],
    /// A dialog, alert or file chooser by its numeric role (`is_dialog`);
    /// the role name is checked in `to_ax` too.
    pub dialog: bool,
    pub children: Vec<Accessible>,
}

/// Every accessible of one application shares its process, so the backend
/// passes the application's binding (D-Bus connection pid plus /proc start
/// time); the tree of any other application is never walked.
pub fn to_ax(a: &Accessible, app: TargetBinding) -> AxNode {
    let (role, secure) = role(&a.role_name);
    AxNode {
        role: role.to_string(),
        title: some(&a.name),
        label: some(&a.description),
        placeholder: None,
        id: None,
        value: if secure { None } else { a.text.clone() },
        enabled: a.enabled,
        secure,
        focused: a.focused,
        owner: Some(app),
        rect: a.rect,
        dialog: !secure && (a.dialog || is_dialog_name(&a.role_name)),
        children: if secure {
            Vec::new()
        } else {
            a.children.iter().map(|c| to_ax(c, app)).collect()
        },
    }
}

fn some(s: &str) -> Option<String> {
    (!s.trim().is_empty()).then(|| s.to_string())
}

// ------------------------------------------------------------------ the walk

/// An accessible object: D-Bus unique name of its application plus object path.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ObjRef {
    pub bus: String,
    pub path: String,
}

/// What one Accessible call batch returns for a node.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NodeInfo {
    pub role: u32,
    pub role_name: String,
    pub name: String,
    pub description: String,
    pub states: Vec<u32>,
    pub interfaces: Vec<String>,
    /// Component.GetExtents in screen coordinates, when it has Component.
    pub extents: Option<[i32; 4]>,
}

impl NodeInfo {
    pub fn secure(&self) -> bool {
        self.role == ROLE_PASSWORD_TEXT || role(&self.role_name).1
    }
    pub fn has(&self, iface: &str) -> bool {
        self.interfaces
            .iter()
            .any(|i| i == iface || i.rsplit('.').next() == Some(iface))
    }
}

/// The D-Bus side of AT-SPI. The walk calls `text` only for nodes that are
/// not password text.
pub trait Source {
    /// Applications registered with the AT-SPI registry (their root objects).
    fn apps(&mut self) -> Result<Vec<ObjRef>, String>;
    /// Unix pid of the D-Bus connection that owns `bus`.
    fn pid(&mut self, bus: &str) -> Option<u32>;
    fn info(&mut self, obj: &ObjRef) -> Result<NodeInfo, String>;
    fn children(&mut self, obj: &ObjRef) -> Result<Vec<ObjRef>, String>;
    /// Text interface contents, at most `max` characters.
    fn text(&mut self, obj: &ObjRef, max: i32) -> Option<String>;
    /// Application name (the root accessible's Name), for `--private`.
    fn app_name(&mut self, app: &ObjRef) -> Option<String> {
        self.info(app).ok().map(|i| i.name)
    }
    /// Role and name only: a page has thousands of nodes, and `info` is
    /// seven calls for each.
    fn role_name(&mut self, obj: &ObjRef) -> Result<(u32, String), String> {
        self.info(obj).map(|i| (i.role, i.name))
    }
    fn states(&mut self, obj: &ObjRef) -> Result<Vec<u32>, String> {
        self.info(obj).map(|i| i.states)
    }
    /// The address of a document (Document.GetAttributeValue "DocURL").
    fn doc_url(&mut self, _doc: &ObjRef) -> Option<String> {
        None
    }
    /// Action.DoAction on the first action named in `preferred`. An element
    /// with none of them is refused: action 0 could be anything.
    fn do_action(&mut self, obj: &ObjRef, preferred: &[&str]) -> Result<(), String>;
    fn grab_focus(&mut self, obj: &ObjRef) -> Result<(), String>;
    /// EditableText.InsertText at the caret (the end when there is none).
    fn insert_text(&mut self, obj: &ObjRef, text: &str) -> Result<(), String>;
}

pub const MAX_NODES: usize = 3000;
pub const MAX_DEPTH: usize = 48;
pub const MAX_TEXT: i32 = 500;
/// Actions tried in order for `press #N`.
pub const PRESS_ACTIONS: [&str; 6] = ["click", "press", "activate", "toggle", "jump", "open"];

/// Index of the first `preferred` action of an element with `count`
/// actions, matched on each action's untranslated name (Action.GetName).
/// GetActions and GetLocalizedName give the desktop language's name
/// ("Klicken" in German, "clicar" in Portuguese), which never matches the
/// English list. `untranslated(i)` is None when GetName fails; that index
/// then falls back to its name from GetActions, `localized[i]`.
pub fn press_action_index(
    count: usize,
    localized: &[String],
    mut untranslated: impl FnMut(i32) -> Option<String>,
    preferred: &[&str],
) -> Option<i32> {
    let names: Vec<String> = (0..count)
        .map(|i| {
            untranslated(i as i32)
                .or_else(|| localized.get(i).cloned())
                .unwrap_or_default()
                .to_lowercase()
        })
        .collect();
    preferred
        .iter()
        .find_map(|p| names.iter().position(|n| n == p))
        .map(|i| i as i32)
}

/// One listed element and the object it came from (for acting on it).
#[derive(Debug, Clone, PartialEq)]
pub struct Listed {
    pub role: String,
    pub title: Option<String>,
    pub label: Option<String>,
    pub rect: [i64; 4],
    pub obj: ObjRef,
}

/// Screen extents to pixels of a frame that shows `region` at `frame` size.
pub fn to_frame(e: [i32; 4], region: [f64; 4], frame: [u32; 2]) -> [i64; 4] {
    let sx = frame[0] as f64 / region[2];
    let sy = frame[1] as f64 / region[3];
    [
        ((e[0] as f64 - region[0]) * sx).round() as i64,
        ((e[1] as f64 - region[1]) * sy).round() as i64,
        (e[2] as f64 * sx).round() as i64,
        (e[3] as f64 * sy).round() as i64,
    ]
}

/// The bound target's application roots: only connections whose pid is the
/// target and whose process start time still matches.
pub fn target_apps(
    src: &mut dyn Source,
    target: TargetBinding,
    probe: &dyn ProcessProbe,
) -> Result<Vec<ObjRef>, String> {
    let mut out = Vec::new();
    for app in src.apps()? {
        if src.pid(&app.bus) == Some(target.pid) && probe.start_time(target.pid) == Some(target.start_time) {
            out.push(app);
        }
    }
    Ok(out)
}

struct Walk<'a> {
    src: &'a mut dyn Source,
    target: TargetBinding,
    probe: &'a dyn ProcessProbe,
    /// Every bus name met so far, and whether it is the target's.
    buses: HashMap<String, bool>,
    region: [f64; 4],
    frame: [u32; 2],
    nodes: usize,
    listed: Vec<Listed>,
}

impl Walk<'_> {
    /// A child can live on another connection (an embedded plug, a
    /// misbehaving toolkit): it is walked only when that connection's pid
    /// is the target too.
    fn owned_by_target(&mut self, bus: &str) -> bool {
        if let Some(ok) = self.buses.get(bus) {
            return *ok;
        }
        let ok = self.src.pid(bus) == Some(self.target.pid)
            && self.probe.start_time(self.target.pid) == Some(self.target.start_time);
        self.buses.insert(bus.to_string(), ok);
        ok
    }

    fn node(&mut self, obj: &ObjRef, depth: usize) -> Option<Accessible> {
        if depth > MAX_DEPTH || self.nodes >= MAX_NODES {
            return None;
        }
        self.nodes += 1;
        let info = self.src.info(obj).ok()?;
        // The application root has no SHOWING state; below it, hidden
        // subtrees (other tabs, closed menus) are skipped.
        if depth > 0 && !has_state(&info.states, state::SHOWING) {
            return None;
        }
        let secure = info.secure();
        let rect = info
            .extents
            .map(|e| to_frame(e, self.region, self.frame))
            .unwrap_or([0, 0, 0, 0]);
        let role_name = if secure {
            "password text".to_string()
        } else {
            info.role_name.clone()
        };
        let (norm, _) = role(&role_name);
        // Password text: no Text call, no children, never listed.
        let text = if !secure && matches!(norm, "field" | "terminal") && info.has("Text") {
            self.src.text(obj, MAX_TEXT)
        } else {
            None
        };
        let enabled = has_state(&info.states, state::ENABLED) || has_state(&info.states, state::SENSITIVE);
        let mut a = Accessible {
            role_name,
            name: info.name.clone(),
            description: info.description.clone(),
            text,
            enabled,
            focused: has_state(&info.states, state::FOCUSED),
            rect,
            dialog: !secure && is_dialog(info.role, &info.role_name),
            children: Vec::new(),
        };
        if secure {
            // Listed by role and frame only (focus #N, press #N, a confirmed
            // type #N); its children are never asked for.
            self.listed.push(Listed {
                role: SECURE_ROLE.to_string(),
                title: None,
                label: None,
                rect,
                obj: obj.clone(),
            });
            return Some(a);
        }
        self.listed.push(Listed {
            role: norm.to_string(),
            title: some(&a.name),
            label: some(&a.description),
            rect,
            obj: obj.clone(),
        });
        for child in self.src.children(obj).unwrap_or_default() {
            if child.bus != obj.bus && !self.owned_by_target(&child.bus) {
                continue;
            }
            if let Some(c) = self.node(&child, depth + 1) {
                a.children.push(c);
            }
        }
        Some(a)
    }
}

/// Walk the target's applications into nodes (rects in frame pixels), and
/// the objects behind every listable node.
pub fn read_tree(
    src: &mut dyn Source,
    target: TargetBinding,
    probe: &dyn ProcessProbe,
    region: [f64; 4],
    frame: [u32; 2],
) -> Result<(Vec<AxNode>, Vec<Listed>), String> {
    let apps = target_apps(src, target, probe)?;
    let buses = apps.iter().map(|a| (a.bus.clone(), true)).collect();
    let mut w = Walk {
        src,
        target,
        probe,
        buses,
        region,
        frame,
        nodes: 0,
        listed: Vec::new(),
    };
    let mut roots = Vec::new();
    for app in &apps {
        if let Some(a) = w.node(app, 0) {
            roots.push(to_ax(&a, target));
        }
    }
    Ok((roots, w.listed))
}

// ------------------------------------------------------------------ page text
//
// A screenshot is one screen of a page. The page itself (every row of a long
// list, down to its end) is in the browser's accessibility tree: the text of
// each document on show is written out in reading order, a line for a block,
// a table row on one line. Password fields are never asked for their text.

pub const ROLE_DOCUMENT_WEB: u32 = 95;
const ROLE_STATIC: u32 = 116;
const ROLE_IMAGE: u32 = 27;
const ROLE_ENTRY: u32 = 79;
const ROLE_SPIN_BUTTON: u32 = 52;
const ROLE_COMBO_BOX: u32 = 11;
const ROLE_CHECK_BOX: u32 = 7;
const ROLE_RADIO_BUTTON: u32 = 44;
const ROLE_SEPARATOR: u32 = 50;
const ROLE_TABLE_ROW: u32 = 90;
/// Table cell, column header, row header, table column header, table row header.
const CELLS: [u32; 5] = [56, 10, 47, 57, 58];
/// Roles that start a line of their own: list, list item, menu item, panel,
/// table, footer, header, paragraph, caption, document frame, heading,
/// section, form, tree item, document web, comment, grouping, block quote,
/// definition, article, landmark, log, description list, term and value, footnote.
const BLOCKS: [u32; 26] = [
    31, 32, 35, 39, 55, 71, 72, 73, 81, 82, 83, 85, 87, 91, 95, 97, 99, 105, 108, 109, 110, 111, 121, 122, 123, 124,
];
/// Nothing below these holds a document: menu bar, menu, tool bar, tree,
/// tree table, tab list, status bar, terminal, text, entry, table, list, password text.
const NO_DOCUMENT_BELOW: [u32; 13] = [34, 33, 63, 65, 66, 38, 54, 60, 61, 79, 55, 31, ROLE_PASSWORD_TEXT];

pub const MAX_PAGES: usize = 3;
/// Nodes read for the text of one query; a long shop page has a few thousand.
pub const MAX_PAGE_NODES: usize = 20_000;
/// Nodes looked at per application to find its documents.
pub const MAX_FIND_NODES: usize = 1500;
/// Time to look for documents: in one application, and in all of them.
pub const FIND_BUDGET: Duration = Duration::from_millis(900);
pub const FIND_BUDGET_ALL: Duration = Duration::from_secs(4);
pub const PAGE_BUDGET: Duration = Duration::from_secs(7);
/// Text of one field, and of a node that keeps its text in the Text interface.
const MAX_FIELD_TEXT: i32 = 200;
const MAX_LEAF_TEXT: i32 = 4000;

struct Found {
    obj: ObjRef,
    title: String,
    active: bool,
}

/// The documents on show below `app`, breadth first: a page sits a few
/// levels under the window, the application's own controls are not searched
/// to their leaves.
fn find_documents(src: &mut dyn Source, app: &ObjRef, until: Instant) -> Vec<Found> {
    let deadline = until.min(Instant::now() + FIND_BUDGET);
    let mut out = Vec::new();
    let mut queue = VecDeque::from([(app.clone(), 0usize, false)]);
    let mut seen = 0;
    while let Some((obj, depth, active)) = queue.pop_front() {
        if seen >= MAX_FIND_NODES || Instant::now() > deadline {
            break;
        }
        seen += 1;
        let Ok((role, name)) = src.role_name(&obj) else {
            continue;
        };
        // The application root has no SHOWING state; below it, what is not
        // on show (another tab, a closed menu) is skipped with all it holds.
        let states = if depth > 0 {
            src.states(&obj).unwrap_or_default()
        } else {
            Vec::new()
        };
        if depth > 0 && !has_state(&states, state::SHOWING) {
            continue;
        }
        if role == ROLE_DOCUMENT_WEB {
            out.push(Found {
                obj,
                title: name,
                active,
            });
            continue;
        }
        if depth >= MAX_DEPTH || NO_DOCUMENT_BELOW.contains(&role) {
            continue;
        }
        let active = active || has_state(&states, state::ACTIVE);
        for child in src.children(&obj).unwrap_or_default() {
            if child.bus == app.bus {
                queue.push_back((child, depth + 1, active));
            }
        }
    }
    out
}

struct PageWriter {
    out: String,
    line: String,
    last: String,
    chars: usize,
    max: usize,
    nodes: usize,
    max_nodes: usize,
    rows: usize,
    deadline: Instant,
    truncated: bool,
}

impl PageWriter {
    /// Text inside the current line.
    fn word(&mut self, text: &str) {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return;
        }
        if !self.line.is_empty() && !self.line.ends_with(' ') {
            self.line.push(' ');
        }
        self.line.push_str(&text);
    }

    /// The end of a table cell.
    fn cell(&mut self) {
        if !self.line.is_empty() && !self.line.ends_with("| ") {
            self.line.push_str(" | ");
        }
    }

    /// The end of a line. A line said twice in a row (a link and its picture's
    /// label) is written once.
    fn line_end(&mut self) {
        let line = self.line.trim().trim_end_matches('|').trim_end().to_string();
        self.line.clear();
        if line.is_empty() || line == self.last {
            return;
        }
        let n = line.chars().count() + 1;
        if self.chars + n > self.max {
            self.truncated = true;
            return;
        }
        self.chars += n;
        self.out.push_str(&line);
        self.out.push('\n');
        self.last = line;
    }
}

fn page_node(src: &mut dyn Source, obj: &ObjRef, depth: usize, w: &mut PageWriter) {
    if w.truncated || depth > 2 * MAX_DEPTH {
        return;
    }
    if w.nodes >= w.max_nodes || Instant::now() > w.deadline {
        w.truncated = true;
        return;
    }
    w.nodes += 1;
    let Ok((role, name)) = src.role_name(obj) else {
        return;
    };
    match role {
        // Never asked for its text, its children never walked.
        ROLE_PASSWORD_TEXT => return,
        ROLE_STATIC => return w.word(&name),
        ROLE_IMAGE => {
            if !name.trim().is_empty() {
                w.word(&format!("[{}]", name.trim()));
            }
            return;
        }
        ROLE_SEPARATOR => return w.line_end(),
        // A field: its label and what stands in it. Its options (a select's
        // whole list) are not the page's text.
        ROLE_ENTRY | ROLE_SPIN_BUTTON | ROLE_COMBO_BOX => {
            let value = src.text(obj, MAX_FIELD_TEXT).unwrap_or_default();
            let (name, value) = (name.trim(), value.trim());
            match (name.is_empty(), value.is_empty()) {
                (true, true) => {}
                (false, true) => w.word(&format!("[{name}]")),
                (true, false) => w.word(&format!("[{value}]")),
                (false, false) => w.word(&format!("[{name}: {value}]")),
            }
            return;
        }
        ROLE_CHECK_BOX | ROLE_RADIO_BUTTON => {
            let on = has_state(&src.states(obj).unwrap_or_default(), state::CHECKED);
            return w.word(&format!("[{}] {}", if on { "x" } else { " " }, name.trim()));
        }
        _ => {}
    }
    let row = role == ROLE_TABLE_ROW;
    // Inside a table row a block is not a new line: the row stays one line.
    let block = row || (w.rows == 0 && BLOCKS.contains(&role));
    if block {
        w.line_end();
    }
    if row {
        w.rows += 1;
    }
    let kids = src.children(obj).unwrap_or_default();
    if kids.is_empty() {
        // A button or link by its name; a toolkit that keeps a paragraph's
        // text in the Text interface (WebKitGTK) by that.
        if name.trim().is_empty() {
            w.word(&src.text(obj, MAX_LEAF_TEXT).unwrap_or_default());
        } else {
            w.word(&name);
        }
    }
    for kid in &kids {
        if kid.bus == obj.bus {
            page_node(src, kid, depth + 1, w);
        }
    }
    if row {
        w.rows -= 1;
    }
    if CELLS.contains(&role) {
        w.cell();
    }
    if block {
        w.line_end();
    }
}

/// The text of the documents on show: the target's with one (`--private`),
/// else every application's except `skip_pid` (this client's own). The
/// document in the active window comes first; at most `max_chars` in all.
pub fn read_pages(
    src: &mut dyn Source,
    target: Option<(TargetBinding, &dyn ProcessProbe)>,
    skip_pid: Option<u32>,
    max_chars: usize,
) -> Result<Vec<PageText>, String> {
    let mut found = Vec::new();
    let until = Instant::now() + FIND_BUDGET_ALL;
    for app in src.apps()? {
        let pid = src.pid(&app.bus);
        let wanted = match target {
            Some((t, probe)) => pid == Some(t.pid) && probe.start_time(t.pid) == Some(t.start_time),
            None => pid.is_none() || pid != skip_pid,
        };
        if wanted {
            found.extend(find_documents(src, &app, until));
        }
    }
    found.sort_by_key(|f| !f.active);
    found.truncate(MAX_PAGES);
    let deadline = Instant::now() + PAGE_BUDGET;
    let (mut left, mut nodes) = (max_chars, MAX_PAGE_NODES);
    let mut pages = Vec::new();
    for f in found {
        if left < 200 || nodes == 0 {
            break;
        }
        let mut w = PageWriter {
            out: String::new(),
            line: String::new(),
            last: String::new(),
            chars: 0,
            max: left,
            nodes: 0,
            max_nodes: nodes,
            rows: 0,
            deadline,
            truncated: false,
        };
        page_node(src, &f.obj, 0, &mut w);
        w.line_end();
        left -= w.chars;
        nodes -= w.nodes.min(nodes);
        pages.push(PageText {
            title: f.title,
            url: src.doc_url(&f.obj).filter(|u| !u.is_empty()),
            text: w.out,
            truncated: w.truncated.then_some(true),
        });
    }
    Ok(pages)
}

/// The listed object an element of the table refers to (same role, title,
/// label and rect as the last walk saw).
pub fn find<'a>(
    listed: &'a [Listed],
    role: &str,
    title: Option<&String>,
    label: Option<&String>,
    rect: [i64; 4],
) -> Option<&'a Listed> {
    listed
        .iter()
        .find(|l| l.role == role && l.title.as_ref() == title && l.label.as_ref() == label && l.rect == rect)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use freefall_client_core::privacy::element_table;
    use std::collections::HashMap;

    #[test]
    fn a_press_is_found_whatever_the_desktop_language() {
        // #1142: GTK under LANG=de_DE names a button's action "Klicken" in
        // GetActions; GetName(0) still says "click".
        let localized = vec!["Klicken".to_string()];
        let untranslated = |i: i32| (i == 0).then(|| "click".to_string());
        assert_eq!(press_action_index(1, &localized, untranslated, &PRESS_ACTIONS), Some(0));

        // A check box under pt_BR: "alternar" is "toggle", and the
        // preferred order still holds across indexes.
        let localized = vec!["alternar".to_string(), "clicar".to_string()];
        let names = ["toggle", "click"];
        let untranslated = |i: i32| names.get(i as usize).map(|n| n.to_string());
        assert_eq!(press_action_index(2, &localized, untranslated, &PRESS_ACTIONS), Some(1));
    }

    #[test]
    fn an_unknown_action_is_never_pressed_in_any_language() {
        // "Löschen" is "delete": no press-like name, so nothing is chosen,
        // even though it is action 0.
        let localized = vec!["Löschen".to_string()];
        let untranslated = |_: i32| Some("delete".to_string());
        assert_eq!(press_action_index(1, &localized, untranslated, &PRESS_ACTIONS), None);
        assert_eq!(press_action_index(0, &[], |_: i32| None, &PRESS_ACTIONS), None);
    }

    #[test]
    fn a_failed_get_name_falls_back_to_the_listed_name() {
        // An English desktop's listed names are the untranslated ones.
        let localized = vec!["expand".to_string(), "Press".to_string()];
        assert_eq!(
            press_action_index(2, &localized, |_: i32| None, &PRESS_ACTIONS),
            Some(1)
        );
    }

    #[test]
    fn a_terminal_is_not_a_text_field() {
        // The brain treats "field" as a text field that keeps focus; Return
        // in a terminal runs a command, so it gets its own role.
        assert_eq!(role("terminal"), ("terminal", false));
        assert_eq!(role("entry"), ("field", false));
    }

    #[test]
    fn protected_text_is_listed_by_role_and_frame_only() {
        let app = TargetBinding { pid: 3, start_time: 4 };
        let acc = |role: &str, name: &str, rect| Accessible {
            role_name: role.into(),
            name: name.into(),
            enabled: true,
            rect,
            ..Default::default()
        };
        let mut pw = acc("password text", "Password", [0, 30, 100, 20]);
        pw.text = Some("secret".into());
        let mut win = acc("frame", "Login", [0, 0, 300, 200]);
        win.children = vec![
            acc("entry", "User", [0, 0, 100, 20]),
            pw,
            acc("push button", "Log in", [0, 60, 80, 20]),
        ];
        let node = to_ax(&win, app);
        assert!(node.children[1].secure && node.children[1].value.is_none());
        let (table, _) = element_table(&[node], app, [300, 200]);
        let names: Vec<_> = table
            .iter()
            .map(|e| (e.role.as_str(), e.title.clone(), e.value.clone()))
            .collect();
        assert_eq!(
            names,
            [
                ("field", Some("User".to_string()), None),
                (SECURE_ROLE, None, None),
                ("button", Some("Log in".to_string()), None)
            ]
        );
        assert_eq!(role("spin button"), ("slider", false));
        assert_eq!(role("unknown thing"), ("group", false));
    }

    #[test]
    fn a_button_in_a_dialog_or_alert_carries_its_text() {
        let app = TargetBinding { pid: 3, start_time: 4 };
        let acc = |role: &str, name: &str, rect| Accessible {
            role_name: role.into(),
            name: name.into(),
            enabled: true,
            rect,
            ..Default::default()
        };
        for (role_name, numeric) in [
            ("dialog", false),
            ("alert", false),
            ("file chooser", false),
            ("Dialogfenster", true),
        ] {
            let mut d = acc(role_name, "Delete report?", [0, 0, 300, 200]);
            d.dialog = numeric; // a translated role name: the walk sets it from the numeric role
            d.children = vec![
                acc("label", "This cannot be undone.", [10, 10, 200, 20]),
                acc("push button", "OK", [10, 100, 80, 20]),
            ];
            let mut win = acc("frame", "Reports", [0, 0, 300, 200]);
            win.children = vec![acc("push button", "New", [200, 150, 80, 20]), d];
            let (table, _) = element_table(&[to_ax(&win, app)], app, [300, 200]);
            let by = |t: &str| {
                table
                    .iter()
                    .find(|e| e.title.as_deref() == Some(t))
                    .unwrap()
                    .dialog
                    .clone()
            };
            assert_eq!(
                by("OK").as_deref(),
                Some("Delete report? This cannot be undone."),
                "{role_name}"
            );
            assert_eq!(by("New"), None, "{role_name}: outside the dialog");
        }
        assert!(is_dialog(ROLE_DIALOG, "Dialog") && is_dialog(ROLE_ALERT, "") && is_dialog(ROLE_FILE_CHOOSER, ""));
        assert!(!is_dialog(23, "frame") && !is_dialog(39, "panel"));
    }

    /// A scripted AT-SPI bus: two applications, one of them the target.
    #[derive(Default)]
    pub struct FakeBus {
        pub pids: HashMap<String, u32>,
        pub nodes: HashMap<ObjRef, (NodeInfo, Vec<ObjRef>, Option<String>)>,
        pub text_reads: Vec<ObjRef>,
        pub info_reads: Vec<ObjRef>,
        pub acted: Vec<(String, ObjRef)>,
    }

    pub fn obj(bus: &str, path: &str) -> ObjRef {
        ObjRef {
            bus: bus.into(),
            path: path.into(),
        }
    }

    pub fn showing() -> Vec<u32> {
        vec![
            (1 << state::ENABLED) | (1 << state::SENSITIVE) | (1 << state::SHOWING) | (1 << state::VISIBLE),
            0,
        ]
    }

    impl FakeBus {
        #[allow(clippy::too_many_arguments)]
        pub fn add(
            &mut self,
            o: ObjRef,
            role_name: &str,
            role: u32,
            name: &str,
            ext: [i32; 4],
            kids: Vec<ObjRef>,
            text: Option<&str>,
        ) {
            let mut interfaces = vec![
                "org.a11y.atspi.Accessible".to_string(),
                "org.a11y.atspi.Component".to_string(),
            ];
            if text.is_some() {
                interfaces.push("org.a11y.atspi.Text".into());
                interfaces.push("org.a11y.atspi.EditableText".into());
            }
            let info = NodeInfo {
                role,
                role_name: role_name.into(),
                name: name.into(),
                description: String::new(),
                states: if role_name == "application" {
                    vec![0, 0]
                } else {
                    showing()
                },
                interfaces,
                extents: Some(ext),
            };
            self.nodes.insert(o, (info, kids, text.map(str::to_string)));
        }

        /// Target app `:1.5` (pid 10): window > [Name entry, password, Go button, hidden panel > secret button,
        /// a plug embedded from the other app, a plug on the target's second connection `:1.7`].
        /// Other app `:1.9` (pid 20): one button.
        pub fn fixture() -> FakeBus {
            let mut b = FakeBus::default();
            b.pids.insert(":1.5".into(), 10);
            b.pids.insert(":1.7".into(), 10);
            b.pids.insert(":1.9".into(), 20);
            let root = "/org/a11y/atspi/accessible/root";
            b.add(
                obj(":1.5", root),
                "application",
                75,
                "gtk_fixture",
                [0, 0, 0, 0],
                vec![obj(":1.5", "/w")],
                None,
            );
            b.add(
                obj(":1.5", "/w"),
                "frame",
                23,
                "Freefall Fixture",
                [100, 100, 400, 300],
                vec![
                    obj(":1.5", "/name"),
                    obj(":1.5", "/pw"),
                    obj(":1.5", "/go"),
                    obj(":1.5", "/hidden"),
                    obj(":1.9", "/b"),
                    obj(":1.7", "/plug"),
                ],
                None,
            );
            b.add(
                obj(":1.7", "/plug"),
                "push button",
                43,
                "Plug",
                [110, 210, 80, 30],
                vec![],
                None,
            );
            b.add(
                obj(":1.5", "/name"),
                "text",
                61,
                "Name",
                [110, 110, 200, 24],
                vec![],
                Some("Ada"),
            );
            b.add(
                obj(":1.5", "/pw"),
                "password text",
                ROLE_PASSWORD_TEXT,
                "Password",
                [110, 140, 200, 24],
                vec![obj(":1.5", "/pw/inner")],
                Some("hunter2"),
            );
            b.add(
                obj(":1.5", "/pw/inner"),
                "label",
                29,
                "inner",
                [110, 140, 10, 10],
                vec![],
                None,
            );
            b.add(
                obj(":1.5", "/go"),
                "push button",
                43,
                "Go",
                [110, 170, 80, 30],
                vec![],
                None,
            );
            b.add(
                obj(":1.5", "/hidden"),
                "panel",
                39,
                "Hidden",
                [0, 0, 10, 10],
                vec![obj(":1.5", "/secret")],
                None,
            );
            b.nodes.get_mut(&obj(":1.5", "/hidden")).unwrap().0.states = vec![1 << state::ENABLED, 0];
            b.add(
                obj(":1.5", "/secret"),
                "push button",
                43,
                "Secret",
                [0, 0, 10, 10],
                vec![],
                None,
            );
            b.add(
                obj(":1.9", root),
                "application",
                75,
                "other",
                [0, 0, 0, 0],
                vec![obj(":1.9", "/b")],
                None,
            );
            b.add(
                obj(":1.9", "/b"),
                "push button",
                43,
                "Other app",
                [0, 0, 50, 20],
                vec![],
                None,
            );
            b
        }
    }

    impl Source for FakeBus {
        fn apps(&mut self) -> Result<Vec<ObjRef>, String> {
            let root = "/org/a11y/atspi/accessible/root";
            let mut apps: Vec<ObjRef> = self
                .pids
                .keys()
                .map(|b| obj(b, root))
                .filter(|o| self.nodes.contains_key(o))
                .collect();
            apps.sort_by(|a, b| a.bus.cmp(&b.bus));
            Ok(apps)
        }
        fn pid(&mut self, bus: &str) -> Option<u32> {
            self.pids.get(bus).copied()
        }
        fn info(&mut self, o: &ObjRef) -> Result<NodeInfo, String> {
            self.info_reads.push(o.clone());
            self.nodes.get(o).map(|n| n.0.clone()).ok_or("gone".into())
        }
        fn children(&mut self, o: &ObjRef) -> Result<Vec<ObjRef>, String> {
            self.nodes.get(o).map(|n| n.1.clone()).ok_or("gone".into())
        }
        fn text(&mut self, o: &ObjRef, _max: i32) -> Option<String> {
            self.text_reads.push(o.clone());
            self.nodes.get(o).and_then(|n| n.2.clone())
        }
        fn do_action(&mut self, o: &ObjRef, _preferred: &[&str]) -> Result<(), String> {
            self.acted.push(("press".into(), o.clone()));
            Ok(())
        }
        fn grab_focus(&mut self, o: &ObjRef) -> Result<(), String> {
            self.acted.push(("focus".into(), o.clone()));
            Ok(())
        }
        fn insert_text(&mut self, o: &ObjRef, text: &str) -> Result<(), String> {
            self.acted.push((format!("insert {text}"), o.clone()));
            Ok(())
        }
    }

    pub struct Alive(pub HashMap<u32, u64>);
    impl ProcessProbe for Alive {
        fn start_time(&self, pid: u32) -> Option<u64> {
            self.0.get(&pid).copied()
        }
    }

    #[test]
    fn walks_only_the_target_and_never_reads_password_text() {
        let mut bus = FakeBus::fixture();
        let target = TargetBinding { pid: 10, start_time: 7 };
        let probe = Alive(HashMap::from([(10, 7), (20, 9)]));
        // Frame shows global [100,100,400,300] at 800x600 (scale 2).
        let (roots, listed) = read_tree(&mut bus, target, &probe, [100.0, 100.0, 400.0, 300.0], [800, 600]).unwrap();
        assert!(
            bus.info_reads.iter().all(|o| o.bus != ":1.9"),
            "the other app's objects are never read, even embedded"
        );
        assert!(
            bus.info_reads.contains(&obj(":1.7", "/plug")),
            "the target's own second connection is read"
        );
        assert_eq!(
            bus.text_reads,
            vec![obj(":1.5", "/name")],
            "password text is never read"
        );
        assert!(
            !bus.info_reads.contains(&obj(":1.5", "/pw/inner")),
            "nothing under a password field is walked"
        );
        assert!(
            !bus.info_reads.contains(&obj(":1.5", "/secret")),
            "hidden subtrees are skipped"
        );
        let (table, _) = freefall_client_core::privacy::element_table(&roots, target, [800, 600]);
        let rows: Vec<_> = table
            .iter()
            .map(|e| (e.role.as_str(), e.title.clone(), e.value.clone(), [e.x, e.y, e.w, e.h]))
            .collect();
        assert_eq!(
            rows,
            vec![
                (
                    "field",
                    Some("Name".to_string()),
                    Some("Ada".to_string()),
                    [20, 20, 400, 48]
                ),
                // The password field: role and frame, no name, no value.
                ("password", None, None, [20, 80, 400, 48]),
                ("button", Some("Go".to_string()), None, [20, 140, 160, 60]),
                ("button", Some("Plug".to_string()), None, [20, 220, 160, 60]),
            ]
        );
        let go = find(&listed, "button", Some(&"Go".to_string()), None, [20, 140, 160, 60]).unwrap();
        assert_eq!(go.obj, obj(":1.5", "/go"));
        assert!(find(&listed, "field", Some(&"Password".to_string()), None, [20, 80, 400, 48]).is_none());
        let pw = find(&listed, "password", None, None, [20, 80, 400, 48]).unwrap();
        assert_eq!(pw.obj, obj(":1.5", "/pw"));
        let wire = serde_json::to_string(&table).unwrap();
        assert!(!wire.contains("hunter2") && !wire.contains("Password") && !wire.contains("inner"));
        // Not focused yet: typing lands nowhere secure; a click on it does.
        use freefall_client_core::privacy::types_into_secure;
        assert!(!types_into_secure(&roots, target, None));
        assert!(types_into_secure(&roots, target, Some((30, 100))));
        assert!(
            !types_into_secure(&roots, target, Some((30, 30))),
            "a click in the Name field"
        );

        // STATE_FOCUSED on the password field: typing lands there.
        let mut bus = FakeBus::fixture();
        bus.nodes.get_mut(&obj(":1.5", "/pw")).unwrap().0.states[0] |= 1 << state::FOCUSED;
        let (roots, _) = read_tree(&mut bus, target, &probe, [100.0, 100.0, 400.0, 300.0], [800, 600]).unwrap();
        assert!(types_into_secure(&roots, target, None));
        assert!(bus.text_reads.iter().all(|o| o.path != "/pw"), "still never read");

        // A reused pid (other start time) reads nothing at all.
        let mut bus = FakeBus::fixture();
        let reused = TargetBinding {
            pid: 10,
            start_time: 99,
        };
        let (roots, listed) = read_tree(&mut bus, reused, &probe, [0.0, 0.0, 10.0, 10.0], [10, 10]).unwrap();
        assert!(roots.is_empty() && listed.is_empty() && bus.info_reads.is_empty());
    }

    #[test]
    fn the_walk_marks_a_dialog_by_its_numeric_role() {
        // A translated role name: the numeric role still makes it a dialog.
        let mut bus = FakeBus::fixture();
        bus.add(
            obj(":1.5", "/dlg"),
            "Dialogfenster",
            ROLE_DIALOG,
            "Delete report?",
            [150, 150, 200, 100],
            vec![obj(":1.5", "/dlg/msg"), obj(":1.5", "/dlg/ok")],
            None,
        );
        bus.add(
            obj(":1.5", "/dlg/msg"),
            "label",
            29,
            "This cannot be undone.",
            [160, 160, 150, 20],
            vec![],
            None,
        );
        bus.add(
            obj(":1.5", "/dlg/ok"),
            "push button",
            43,
            "OK",
            [160, 200, 60, 20],
            vec![],
            None,
        );
        bus.nodes
            .get_mut(&obj(":1.5", "/w"))
            .unwrap()
            .1
            .push(obj(":1.5", "/dlg"));
        let target = TargetBinding { pid: 10, start_time: 7 };
        let probe = Alive(HashMap::from([(10, 7)]));
        let (roots, _) = read_tree(&mut bus, target, &probe, [100.0, 100.0, 400.0, 300.0], [400, 300]).unwrap();
        let (table, _) = element_table(&roots, target, [400, 300]);
        let dialog = |t: &str| {
            table
                .iter()
                .find(|e| e.title.as_deref() == Some(t))
                .unwrap()
                .dialog
                .clone()
        };
        assert_eq!(dialog("OK").as_deref(), Some("Delete report? This cannot be undone."));
        assert_eq!(dialog("Go"), None);
    }

    #[test]
    fn states_and_mapping() {
        assert!(has_state(&showing(), state::SHOWING));
        assert!(!has_state(&[0, 0], state::ENABLED));
        assert!(!has_state(&[], state::ENABLED));
        assert!(has_state(&[0, 1], 32));
        assert_eq!(
            to_frame([150, 150, 10, 10], [100.0, 100.0, 200.0, 200.0], [400, 400]),
            [100, 100, 20, 20]
        );
        let info = NodeInfo {
            role: ROLE_PASSWORD_TEXT,
            role_name: "Passworttext".into(),
            ..Default::default()
        };
        assert!(info.secure(), "the numeric role wins over a translated name");
    }
}

#[cfg(test)]
mod page_tests {
    use super::tests::{Alive, FakeBus, obj, showing};
    use super::*;

    const ROOT: &str = "/org/a11y/atspi/accessible/root";

    /// Browser `:2.1` (pid 30): window (active) > [tool bar > entry "Address",
    /// page "Rechnungen", a second page not on show]. The page: a heading, a
    /// table of two rows (a cell's text in a block of its own), a paragraph
    /// with a link, a password field, a name field, a check box.
    /// Editor `:2.2` (pid 31): window > page "Notizen".
    fn browser() -> FakeBus {
        let mut b = FakeBus::default();
        b.pids.insert(":2.1".into(), 30);
        b.pids.insert(":2.2".into(), 31);
        let o = |p: &str| obj(":2.1", p);
        let none = [0, 0, 0, 0];
        b.add(o(ROOT), "application", 75, "browser", none, vec![o("/w")], None);
        b.add(o("/w"), "frame", 23, "Rechnungen - Browser", none, vec![o("/bar"), o("/doc"), o("/other")], None);
        b.nodes.get_mut(&o("/w")).unwrap().0.states[0] |= 1 << state::ACTIVE;
        b.add(o("/bar"), "tool bar", 63, "", none, vec![o("/bar/url")], None);
        b.add(o("/bar/url"), "entry", 79, "Address", none, vec![], Some("https://shop.example/rechnungen"));
        b.add(o("/other"), "document web", 95, "Hintergrund", none, vec![o("/other/t")], None);
        b.nodes.get_mut(&o("/other")).unwrap().0.states = vec![0, 0];
        b.add(o("/other/t"), "static", 116, "nicht zu sehen", none, vec![], None);
        b.add(
            o("/doc"),
            "document web",
            95,
            "Rechnungen",
            none,
            vec![o("/h"), o("/t"), o("/p"), o("/pw"), o("/name"), o("/agb")],
            None,
        );
        b.add(o("/h"), "heading", 83, "Meine Rechnungen", none, vec![o("/h/s")], None);
        b.add(o("/h/s"), "static", 116, "Meine   Rechnungen", none, vec![], None);
        b.add(o("/t"), "table", 55, "", none, vec![o("/r1"), o("/r2")], None);
        for (row, nr, sum, state) in [("/r1", "R-1", "12,50 €", "offen"), ("/r2", "R-2", "7,00 €", "bezahlt")] {
            let cell = |i: u8| o(&format!("{row}/c{i}"));
            b.add(o(row), "table row", 90, "", none, vec![cell(1), cell(2), cell(3)], None);
            for (i, text, boxed) in [(1, nr, false), (2, sum, true), (3, state, false)] {
                let leaf = o(&format!("{row}/c{i}/s"));
                let inner = o(&format!("{row}/c{i}/div"));
                // The cell's own name repeats its text: only the leaves are written.
                let kids = if boxed { vec![inner.clone()] } else { vec![leaf.clone()] };
                b.add(cell(i), "table cell", 56, text, none, kids, None);
                if boxed {
                    b.add(inner, "section", 85, "", none, vec![leaf.clone()], None);
                }
                b.add(leaf, "static", 116, text, none, vec![], None);
            }
        }
        b.add(o("/p"), "paragraph", 73, "", none, vec![o("/p/s"), o("/p/a")], None);
        b.add(o("/p/s"), "static", 116, "Summe folgt.", none, vec![], None);
        b.add(o("/p/a"), "link", 88, "Mehr", none, vec![], None);
        b.add(o("/pw"), "password text", ROLE_PASSWORD_TEXT, "Passwort", none, vec![o("/pw/s")], Some("hunter2"));
        b.add(o("/pw/s"), "static", 116, "hunter2", none, vec![], None);
        b.add(o("/name"), "entry", 79, "Name", none, vec![], Some("Ada"));
        b.add(o("/agb"), "check box", 7, "AGB", none, vec![], None);
        b.nodes.get_mut(&o("/agb")).unwrap().0.states[0] |= 1 << state::CHECKED;
        let e = |p: &str| obj(":2.2", p);
        b.add(e(ROOT), "application", 75, "editor", none, vec![e("/w")], None);
        b.add(e("/w"), "frame", 23, "Notizen", none, vec![e("/doc")], None);
        b.add(e("/doc"), "document web", 95, "Notizen", none, vec![e("/doc/s")], None);
        b.add(e("/doc/s"), "static", 116, "Milch kaufen", none, vec![], None);
        assert_eq!(showing().len(), 2);
        b
    }

    #[test]
    fn a_page_is_read_whole_in_reading_order_and_never_its_password() {
        let mut b = browser();
        let pages = read_pages(&mut b, None, None, 40_000).unwrap();
        // The page in the active window first; the one not on show is no page.
        assert_eq!(
            pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(),
            ["Rechnungen", "Notizen"]
        );
        assert_eq!(
            pages[0].text,
            "Meine Rechnungen\nR-1 | 12,50 € | offen\nR-2 | 7,00 € | bezahlt\nSumme folgt. Mehr\n[Name: Ada] [x] AGB\n"
        );
        assert_eq!(pages[0].truncated, None);
        assert_eq!(pages[1].text, "Milch kaufen\n");
        // Neither the password field's text nor anything below it was asked for.
        assert!(!b.text_reads.contains(&obj(":2.1", "/pw")));
        assert!(!pages[0].text.contains("hunter2"));
        // The browser's own address field is not part of a page.
        assert!(!pages[0].text.contains("shop.example"));
    }

    #[test]
    fn with_a_target_only_its_pages_and_this_client_is_skipped() {
        let mut b = browser();
        let alive = Alive(HashMap::from([(31, 7)]));
        let target = TargetBinding { pid: 31, start_time: 7 };
        let pages = read_pages(&mut b, Some((target, &alive)), None, 40_000).unwrap();
        assert_eq!(pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Notizen"]);
        // A target that is another process by now (the pid was reused) has no pages.
        let reused = TargetBinding { pid: 31, start_time: 8 };
        assert!(read_pages(&mut b, Some((reused, &alive)), None, 40_000).unwrap().is_empty());
        let pages = read_pages(&mut b, None, Some(30), 40_000).unwrap();
        assert_eq!(pages.iter().map(|p| p.title.as_str()).collect::<Vec<_>>(), ["Notizen"]);
    }

    #[test]
    fn a_page_longer_than_the_limit_says_so() {
        let mut b = browser();
        let pages = read_pages(&mut b, None, None, 250).unwrap();
        assert_eq!(pages.len(), 1, "what is left after the first page is too little for a second");
        let mut b = browser();
        let pages = read_pages(&mut b, None, Some(31), 40).unwrap();
        assert!(pages.is_empty(), "no room for any page");
        let mut b = browser();
        b.pids.remove(":2.2");
        let pages = read_pages(&mut b, None, None, 220).unwrap();
        assert_eq!(pages[0].truncated, None);
        let mut w = PageWriter {
            out: String::new(),
            line: String::new(),
            last: String::new(),
            chars: 0,
            max: 30,
            nodes: 0,
            max_nodes: 100,
            rows: 0,
            deadline: Instant::now() + PAGE_BUDGET,
            truncated: false,
        };
        page_node(&mut b, &obj(":2.1", "/doc"), 0, &mut w);
        assert!(w.truncated);
        assert_eq!(w.out, "Meine Rechnungen\n");
    }
}
