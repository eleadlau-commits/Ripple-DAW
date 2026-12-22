//! The browser's rules, kept apart from its looks (the page's browser-index.js, tested there
//! and here): the tree of entries, which rows show (open folders), how the arrow keys move
//! through them, search over thousands of entries as you type, and the virtual list's window.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::content::Item;

/// A node's id (cheap to clone: the rows hold them).
pub type Id = Rc<str>;

/// An entry of the browser: a category, a folder, or something that loads.
#[derive(Clone, Debug)]
pub struct Node {
    pub id: Id,
    pub name: String,
    pub item: Item,
    pub parent: Option<Id>,
    /// A folder's entries (None: not a folder).
    pub children: Option<Vec<Id>>,
    /// A folder of a place not read yet (filled when opened, or by the background scan).
    pub lazy: bool,
    /// Left out of search (categories, notes, second copies).
    pub unsearchable: bool,
    /// Words search also finds it by.
    pub tags: String,
    /// What the row says after its name (a plug-in's vendor, a place's path).
    pub hint: String,
    /// The browser's own places (kept last among the roots).
    pub fixed: bool,
}

impl Node {
    pub fn new(id: &str, name: &str, item: Item, parent: Option<&str>) -> Node {
        Node {
            id: id.into(),
            name: name.to_string(),
            item,
            parent: parent.map(Into::into),
            children: None,
            lazy: false,
            unsearchable: false,
            tags: String::new(),
            hint: String::new(),
            fixed: false,
        }
    }
    /// As a folder (empty until filled).
    pub fn folder(mut self) -> Node {
        self.children = Some(Vec::new());
        self
    }
    pub fn unsearchable(mut self) -> Node {
        self.unsearchable = true;
        self
    }
    pub fn tags(mut self, t: &str) -> Node {
        self.tags = t.to_string();
        self
    }
    pub fn hint(mut self, h: &str) -> Node {
        self.hint = h.to_string();
        self
    }
    pub fn lazy(mut self) -> Node {
        self.lazy = true;
        self
    }
}

/// Whether `n` is a folder (one not read yet too).
pub fn is_folder(n: &Node) -> bool {
    n.children.is_some() || n.lazy
}

/// The tree: nodes by id, the roots in order.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub nodes: HashMap<Id, Node>,
    pub roots: Vec<Id>,
}

impl Tree {
    /// Adds (or replaces) a node under its parent (none: a root). A node already in the tree
    /// keeps its children when the new one has none, and its place in its parent's list unless
    /// it moved (so filling a folder of 20,000 files never searches the list).
    pub fn add(&mut self, mut node: Node) -> &Node {
        let id = node.id.clone();
        let old = self.nodes.remove(&id);
        if let Some(o) = &old {
            if node.children.is_none() && o.children.is_some() {
                node.children = o.children.clone();
            }
        }
        let moved = old.as_ref().is_some_and(|o| o.parent != node.parent);
        if moved {
            let was = old.as_ref().and_then(|o| o.parent.clone());
            if let Some(list) = self.list_mut(was.as_ref()) {
                if let Some(i) = list.iter().position(|c| *c == id) {
                    list.remove(i);
                }
            }
        }
        let parent = node.parent.clone();
        self.nodes.insert(id.clone(), node);
        if old.is_none() || moved {
            if let Some(list) = self.list_mut(parent.as_ref()) {
                if !(moved && list.contains(&id)) {
                    list.push(id.clone());
                }
            }
        }
        &self.nodes[&id]
    }

    fn list_mut(&mut self, parent: Option<&Id>) -> Option<&mut Vec<Id>> {
        match parent {
            None => Some(&mut self.roots),
            Some(p) => {
                let f = self.nodes.get_mut(p)?;
                Some(f.children.get_or_insert_with(Vec::new))
            }
        }
    }

    pub fn get(&self, id: &str) -> Option<&Node> {
        self.nodes.get(id)
    }
    pub fn get_mut(&mut self, id: &str) -> Option<&mut Node> {
        self.nodes.get_mut(id)
    }

    /// Takes a folder's children away (and theirs): before it is filled again.
    pub fn clear(&mut self, id: &str) {
        let Some(kids) = self.nodes.get_mut(id).and_then(|f| f.children.take()) else {
            return;
        };
        if let Some(f) = self.nodes.get_mut(id) {
            f.children = Some(Vec::new());
        }
        let mut stack = kids;
        while let Some(c) = stack.pop() {
            if let Some(n) = self.nodes.remove(&c) {
                if let Some(k) = n.children {
                    stack.extend(k);
                }
            }
        }
    }

    pub fn remove(&mut self, id: &str) {
        let Some(parent) = self.nodes.get(id).map(|n| n.parent.clone()) else {
            return;
        };
        self.clear(id);
        self.nodes.remove(id);
        if let Some(list) = self.list_mut(parent.as_ref()) {
            list.retain(|c| &**c != id);
        }
    }

    /// The folders from the root down to (not including) the node.
    pub fn path(&self, id: &str) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut at = self.get(id).and_then(|n| n.parent.clone());
        while let Some(p) = at {
            let Some(n) = self.get(&p) else { break };
            out.push(n);
            at = n.parent.clone();
        }
        out.reverse();
        out
    }

    /// Every node below `id` (none: every node), depth first.
    pub fn all(&self, id: Option<&str>) -> Vec<Row> {
        let mut out = Vec::new();
        let start: &[Id] = match id {
            None => &self.roots,
            Some(i) => self
                .get(i)
                .and_then(|n| n.children.as_deref())
                .unwrap_or(&[]),
        };
        let mut stack: Vec<(Id, u16)> = start.iter().rev().map(|c| (c.clone(), 0)).collect();
        while let Some((c, depth)) = stack.pop() {
            if let Some(n) = self.get(&c) {
                if let Some(k) = &n.children {
                    stack.extend(k.iter().rev().map(|x| (x.clone(), depth + 1)));
                }
            }
            out.push(Row::new(c, depth));
        }
        out
    }
}

/// A row of the list: a node, how deep it shows, and whether it is a hit (search, a
/// collection, Contextual Browsing: shown flat, with its folders as its hint).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: Id,
    pub depth: u16,
    pub hit: bool,
    /// Contextual Browsing: how well it fits (0 the device's own kind) and its group.
    pub rank: i8,
    pub group: Option<Rc<str>>,
}

impl Row {
    pub fn new(id: Id, depth: u16) -> Row {
        Row {
            id,
            depth,
            hit: false,
            rank: -1,
            group: None,
        }
    }
    pub fn hit(id: Id) -> Row {
        Row {
            hit: true,
            ..Row::new(id, 0)
        }
    }
}

/// The rows that show below `top` (none: the roots): each child, and inside each open folder its
/// children, depth first.
pub fn visible_rows(tree: &Tree, top: Option<&str>, open: &HashSet<Id>) -> Vec<Row> {
    let mut out = Vec::new();
    let start: &[Id] = match top {
        None => &tree.roots,
        Some(t) => tree
            .get(t)
            .and_then(|n| n.children.as_deref())
            .unwrap_or(&[]),
    };
    let mut stack: Vec<(Id, u16)> = start.iter().rev().map(|c| (c.clone(), 0)).collect();
    while let Some((id, depth)) = stack.pop() {
        let Some(n) = tree.get(&id) else { continue };
        if let Some(k) = &n.children {
            if open.contains(&id) {
                stack.extend(k.iter().rev().map(|c| (c.clone(), depth + 1)));
            }
        }
        out.push(Row::new(id, depth));
    }
    out
}

/// A key the list takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nav {
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
}

/// What an arrow key does: the new selected row, and a folder to open or close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub index: usize,
    pub open: Option<Id>,
    pub close: Option<Id>,
}

impl Move {
    fn to(index: usize) -> Move {
        Move {
            index,
            open: None,
            close: None,
        }
    }
}

/// What an arrow key does on the rows (as in Ableton's browser): up and down move; right opens a
/// closed folder, or steps into an open one; left closes an open folder, or steps out to its
/// parent. None where there is no row.
pub fn navigate(
    tree: &Tree,
    rows: &[Row],
    index: usize,
    key: Nav,
    open: &HashSet<Id>,
) -> Option<Move> {
    let last = rows.len().saturating_sub(1);
    match key {
        Nav::Down => return Some(Move::to((index + 1).min(last))),
        Nav::Up => return Some(Move::to(index.saturating_sub(1))),
        Nav::Home => return Some(Move::to(0)),
        Nav::End => return Some(Move::to(last)),
        _ => {}
    }
    let row = rows.get(index)?;
    let n = tree.get(&row.id)?;
    if key == Nav::Right {
        if !is_folder(n) {
            return Some(Move::to(index));
        }
        if !open.contains(&n.id) {
            return Some(Move {
                open: Some(n.id.clone()),
                ..Move::to(index)
            });
        }
        let into = rows.get(index + 1).is_some_and(|r| r.depth > row.depth);
        return Some(Move::to(if into { index + 1 } else { index }));
    }
    if is_folder(n) && open.contains(&n.id) {
        return Some(Move {
            close: Some(n.id.clone()),
            ..Move::to(index)
        });
    }
    let up = (0..index).rev().find(|i| rows[*i].depth < row.depth);
    Some(Move::to(up.unwrap_or(index)))
}

// ---- Search ----

/// A name lower-cased with its accents taken off (the page's NFD fold): "Plàce" is "place".
pub fn fold(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        // Combining marks on their own go.
        if ('\u{300}'..='\u{36f}').contains(&c) {
            continue;
        }
        for l in c.to_lowercase() {
            match base_letter(l) {
                Some(b) => out.push(b),
                None => out.push(l),
            }
        }
    }
    out
}

/// The letter under an accented Latin letter (what NFD would leave).
fn base_letter(c: char) -> Option<char> {
    Some(match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' => 's',
        'ţ' | 'ť' => 't',
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        _ => return None,
    })
}

/// The search index: per entry its id, its folded name, and its name with its tags and the
/// folders it is in (built once; each query is then a scan of plain strings).
#[derive(Clone, Debug, Default)]
pub struct Index {
    pub ids: Vec<Id>,
    pub names: Vec<String>,
    pub hays: Vec<String>,
}

/// Builds the index over every searchable node (folders too: a device, a plug-in folder).
pub fn build_index(tree: &Tree) -> Index {
    let mut ix = Index::default();
    let mut stack: Vec<(Id, Rc<str>)> = tree
        .roots
        .iter()
        .rev()
        .map(|r| (r.clone(), Rc::from("")))
        .collect();
    while let Some((id, path)) = stack.pop() {
        let Some(n) = tree.get(&id) else { continue };
        let name = fold(&n.name);
        if !n.unsearchable {
            ix.hays.push(format!("{name} {} {path}", fold(&n.tags)));
            ix.names.push(name.clone());
            ix.ids.push(id.clone());
        }
        if let Some(k) = &n.children {
            let inner: Rc<str> = if path.is_empty() {
                name.into()
            } else {
                format!("{path} {name}").into()
            };
            stack.extend(k.iter().rev().map(|c| (c.clone(), inner.clone())));
        }
    }
    ix
}

/// How well an entry matches: lower is better; None: it doesn't. Every word of the query has
/// to be in its name or its folders; a name that starts with the query beats a word in the name
/// starting with it, which beats the query anywhere in the name, which beats a folder's name.
pub fn score(name: &str, hay: &str, words: &[&str], whole: &str) -> Option<u8> {
    if !words.iter().all(|w| hay.contains(w)) {
        return None;
    }
    if name.starts_with(whole) {
        return Some(0);
    }
    let w = words[0];
    let starts = |sep: char| {
        let mut p = String::with_capacity(w.len() + 1);
        p.push(sep);
        p.push_str(w);
        name.contains(&p)
    };
    if starts(' ') || starts('-') || starts('_') {
        return Some(1);
    }
    if words.iter().all(|w| name.contains(w)) {
        return Some(2);
    }
    Some(3)
}

/// The query folded, its spaces made single.
pub fn normalise(query: &str) -> String {
    fold(query).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The ids that match `query`, best first (then shorter names, then by name), at most `limit`.
/// `bias(id)`, when given, is added to each hit's score: what fits the selection ranks higher.
pub fn search(
    index: &Index,
    query: &str,
    limit: usize,
    bias: Option<&dyn Fn(&str) -> u8>,
) -> Vec<Id> {
    let whole = normalise(query);
    if whole.is_empty() {
        return Vec::new();
    }
    let words: Vec<&str> = whole.split(' ').collect();
    let mut hits: Vec<(u16, usize)> = Vec::new();
    for i in 0..index.ids.len() {
        if let Some(s) = score(&index.names[i], &index.hays[i], &words, &whole) {
            let b = bias.map_or(0, |f| f(&index.ids[i]));
            hits.push((s as u16 + b as u16, i));
        }
    }
    let names = &index.names;
    hits.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(names[a.1].len().cmp(&names[b.1].len()))
            .then(names[a.1].cmp(&names[b.1]))
    });
    hits.truncate(limit);
    hits.into_iter()
        .map(|(_, i)| index.ids[i].clone())
        .collect()
}

// ---- The virtual list ----

/// The rows a list `height` points tall shows when scrolled to `scroll`, with `overscan` rows
/// either side: `first..last` into `count` rows of `row_h`.
pub fn window_of(
    count: usize,
    row_h: f32,
    scroll: f32,
    height: f32,
    overscan: usize,
) -> std::ops::Range<usize> {
    let first = ((scroll / row_h).floor().max(0.0) as usize).saturating_sub(overscan);
    let last = (((scroll + height) / row_h).ceil().max(0.0) as usize + overscan).min(count);
    first..last.max(first)
}

/// The scroll that shows row `index` (unchanged if it shows already).
pub fn scroll_to(index: usize, row_h: f32, scroll: f32, height: f32) -> f32 {
    let top = index as f32 * row_h;
    if top < scroll {
        top
    } else if top + row_h > scroll + height {
        top + row_h - height
    } else {
        scroll
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: &str, name: &str, parent: Option<&str>) -> Node {
        Node::new(id, name, Item::Folder, parent)
    }

    fn sample() -> Tree {
        let mut t = Tree::default();
        t.add(n("sounds", "Sounds", None).folder());
        t.add(n("synth", "Synth", Some("sounds")).folder());
        t.add(n("bass", "Bass", Some("synth")));
        t.add(n("pad", "Pad", Some("synth")));
        t.add(n("drums", "Drum Rack", Some("sounds")).folder());
        t.add(n("kit", "Ripple Kit", Some("drums")));
        t.add(n("samples", "Samples", None).folder());
        t.add(n("kick", "Kick", Some("samples")));
        t.add(n("bassloop", "Deep Bassline 120", Some("samples")));
        t
    }

    fn ids(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| &*r.id).collect()
    }

    fn set(v: &[&str]) -> HashSet<Id> {
        v.iter().map(|s| Id::from(*s)).collect()
    }

    #[test]
    fn rows_show_open_folders_children_depth_first() {
        let t = sample();
        assert_eq!(
            ids(&visible_rows(&t, None, &set(&[]))),
            ["sounds", "samples"]
        );
        let rows = visible_rows(&t, None, &set(&["sounds", "synth"]));
        let got: Vec<(&str, u16)> = rows.iter().map(|r| (&*r.id, r.depth)).collect();
        assert_eq!(
            got,
            [
                ("sounds", 0),
                ("synth", 1),
                ("bass", 2),
                ("pad", 2),
                ("drums", 1),
                ("samples", 0)
            ]
        );
        assert_eq!(
            ids(&visible_rows(&t, Some("sounds"), &set(&[]))),
            ["synth", "drums"]
        );
        let p: Vec<&str> = t.path("bass").iter().map(|n| &*n.id).collect();
        assert_eq!(p, ["sounds", "synth"]);
    }

    #[test]
    fn arrow_keys_move_open_and_close_as_in_ableton() {
        let t = sample();
        let mut open = set(&["sounds"]);
        let rows = visible_rows(&t, None, &open);
        let m = navigate(&t, &rows, 1, Nav::Right, &open).unwrap();
        assert_eq!((m.index, m.open.as_deref()), (1, Some("synth")));
        open.insert("synth".into());
        let rows = visible_rows(&t, None, &open);
        assert_eq!(navigate(&t, &rows, 1, Nav::Right, &open).unwrap().index, 2);
        assert_eq!(
            navigate(&t, &rows, 2, Nav::Right, &open).unwrap(),
            Move::to(2)
        );
        assert_eq!(
            navigate(&t, &rows, 3, Nav::Left, &open).unwrap(),
            Move::to(1)
        );
        let m = navigate(&t, &rows, 1, Nav::Left, &open).unwrap();
        assert_eq!(m.close.as_deref(), Some("synth"));
        assert_eq!(navigate(&t, &rows, 0, Nav::Up, &open).unwrap().index, 0);
        assert_eq!(navigate(&t, &rows, 5, Nav::Down, &open).unwrap().index, 5);
        assert_eq!(navigate(&t, &rows, 2, Nav::Down, &open).unwrap().index, 3);
        assert_eq!(navigate(&t, &rows, 2, Nav::End, &open).unwrap().index, 5);
    }

    #[test]
    fn search_every_word_best_first_folders_count() {
        let t = sample();
        let ix = build_index(&t);
        let s = |q: &str| -> Vec<String> {
            search(&ix, q, 2000, None)
                .iter()
                .map(|x| x.to_string())
                .collect()
        };
        assert_eq!(s("bass"), ["bass", "bassloop"]);
        assert_eq!(s("BASS 120"), ["bassloop"]);
        assert_eq!(s("synth pad"), ["pad"], "a folder's name narrows");
        assert_eq!(s("kit"), ["kit"]);
        assert!(s("  ").is_empty());
        assert!(s("zzz").is_empty());
        assert_eq!(search(&ix, "a", 2, None).len(), 2);
    }

    #[test]
    fn a_bias_ranks_what_fits_first() {
        let t = sample();
        let ix = build_index(&t);
        let bias = |id: &str| if id == "bassloop" { 0 } else { 5 };
        let got = search(&ix, "bass", 10, Some(&bias));
        assert_eq!(&*got[0], "bassloop");
    }

    #[test]
    fn scores_rank_as_the_page_does() {
        let w = ["kick"];
        assert_eq!(score("kick 1", "kick 1  drums", &w, "kick"), Some(0));
        assert_eq!(score("deep kick", "deep kick  x", &w, "kick"), Some(1));
        assert_eq!(score("big-kick", "big-kick  x", &w, "kick"), Some(1));
        assert_eq!(score("bigkick", "bigkick  x", &w, "kick"), Some(2));
        assert_eq!(score("snare", "snare  kick", &w, "kick"), Some(3));
        assert_eq!(score("snare", "snare  hats", &w, "kick"), None);
    }

    #[test]
    fn twenty_thousand_entries_fill_and_search_quickly() {
        let mut t = Tree::default();
        t.add(n("p", "Plàce", None).folder());
        t.add(n("f", "Big Folder", Some("p")).folder());
        let t0 = std::time::Instant::now();
        for i in 0..20_000 {
            t.add(Node::new(
                &format!("s{i}"),
                &format!("Kick {i}"),
                Item::Folder,
                Some("f"),
            ));
        }
        assert!(t0.elapsed().as_millis() < 1000);
        assert_eq!(t.get("f").unwrap().children.as_ref().unwrap().len(), 20_000);
        // Added again: one entry; moved: it leaves its old folder.
        t.add(n("s5", "Kick 5 (new)", Some("f")));
        let c = t.get("f").unwrap().children.as_ref().unwrap();
        assert_eq!(c.iter().filter(|x| &***x == "s5").count(), 1);
        t.add(n("g", "Other", Some("p")).folder());
        t.add(n("s6", "Kick 6", Some("g")));
        assert_eq!(ids(&t.all(Some("g"))), ["s6"]);
        assert!(!t
            .get("f")
            .unwrap()
            .children
            .as_ref()
            .unwrap()
            .iter()
            .any(|x| &**x == "s6"));
        let ix = build_index(&t);
        let i = ix.ids.iter().position(|x| &**x == "s7").unwrap();
        assert_eq!(ix.hays[i], "kick 7  place big folder");
        let p = ix.ids.iter().position(|x| &**x == "p").unwrap();
        assert_eq!(ix.hays[p], "place  ");
        assert_eq!(ix.ids.len(), 20_003);
        let t1 = std::time::Instant::now();
        for q in ["k", "ki", "kic", "kick", "kick 1", "kick 19"] {
            assert!(!search(&ix, q, 2000, None).is_empty());
        }
        assert!(t1.elapsed().as_millis() < 2000);
    }

    #[test]
    fn the_virtual_list_shows_only_the_rows_in_view() {
        assert_eq!(window_of(10_000, 22.0, 0.0, 440.0, 5), 0..25);
        assert_eq!(window_of(10_000, 22.0, 2200.0, 440.0, 5), 95..125);
        assert_eq!(window_of(3, 22.0, 0.0, 440.0, 6), 0..3);
        assert_eq!(scroll_to(0, 22.0, 100.0, 440.0), 0.0);
        assert_eq!(scroll_to(30, 22.0, 0.0, 440.0), 31.0 * 22.0 - 440.0);
        assert_eq!(scroll_to(10, 22.0, 0.0, 440.0), 0.0);
    }

    #[test]
    fn a_folder_is_cleared_and_nodes_go_with_their_children() {
        let mut t = sample();
        t.clear("synth");
        assert!(t.get("bass").is_none());
        assert!(t
            .get("synth")
            .unwrap()
            .children
            .as_ref()
            .unwrap()
            .is_empty());
        t.remove("drums");
        assert!(t.get("kit").is_none());
        assert_eq!(ids(&t.all(Some("sounds"))), ["synth"]);
    }

    #[test]
    fn folds_accents() {
        assert_eq!(fold("Plàce Café ÉTÉ"), "place cafe ete");
    }
}
