//! The open song, the primitive edits every command is made of, and undo.
//!
//! Every command changes the song only through a [`Tx`], which applies primitive [`Op`]s and
//! keeps, for each, the op that takes it back. A step's undo applies those in reverse and keeps
//! what takes *them* back (its redo), so undo and redo are exact (field order included) and cost
//! what the edit cost, never a copy of the song.

use std::collections::{HashMap, VecDeque};

use crate::js::Ids;
use crate::json::{Obj, Value};

/// How many steps undo keeps (app/web/lite/song.js UNDO_LIMIT).
pub const UNDO_LIMIT: usize = 200;

/// Which of the song's lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum List {
    Items,
    Links,
    Comments,
}

/// Where an op starts: the room, an entry of one of the lists (by position), the files, or the
/// file's own top-level fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Room,
    Item(usize),
    Link(usize),
    Comment(usize),
    Files,
    Head,
}

/// A step into a value: an object's key or an array's index.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    Key(String),
    Idx(usize),
}

impl From<&str> for Seg {
    fn from(s: &str) -> Self {
        Seg::Key(s.to_string())
    }
}
impl From<usize> for Seg {
    fn from(i: usize) -> Self {
        Seg::Idx(i)
    }
}

/// A primitive edit. Applying one returns the op that takes it back.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// `obj[key] = value` (in place, or a new key where JavaScript puts it).
    Put {
        root: Root,
        path: Vec<Seg>,
        key: String,
        value: Value,
    },
    /// `delete obj[key]`.
    Del {
        root: Root,
        path: Vec<Seg>,
        key: String,
    },
    /// Puts a key back where it was (the undo of Del).
    PutAt {
        root: Root,
        path: Vec<Seg>,
        key: String,
        value: Value,
        pos: usize,
    },
    /// `arr[idx] = value`.
    ArrSet {
        root: Root,
        path: Vec<Seg>,
        idx: usize,
        value: Value,
    },
    /// `arr.splice(idx, 0, value)`.
    ArrIns {
        root: Root,
        path: Vec<Seg>,
        idx: usize,
        value: Value,
    },
    /// `arr.splice(idx, 1)`.
    ArrDel {
        root: Root,
        path: Vec<Seg>,
        idx: usize,
    },
    /// Replaces the whole value at a root (the room, an item...).
    SetRoot { root: Root, value: Value },
    /// Puts an entry into one of the lists.
    ListIns {
        list: List,
        idx: usize,
        value: Value,
    },
    /// Takes an entry out of one of the lists.
    ListDel { list: List, idx: usize },
}

/// Why a command or op could not be made. Nothing has changed when one is returned.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(pub String);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

pub(crate) fn err<T>(s: impl Into<String>) -> Result<T, Error> {
    Err(Error(s.into()))
}

/// One undo step: its name and the ops that revert it (applied last first).
#[derive(Clone, Debug)]
pub struct Step {
    pub label: String,
    ops: Vec<Op>,
}

impl Step {
    pub fn len(&self) -> usize {
        self.ops.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

/// Where the song's time comes from: the system clock, or a time the caller sets (the wasm
/// build, whose caller passes Date.now(); tests).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clock {
    System,
    Fixed(f64),
}

/// A song: one room of the ripple/2 format with its items, links, comments and files, and its
/// undo history.
#[derive(Clone, Debug)]
pub struct Song {
    /// The file's own top-level fields other than the room, lists and files (format, saved and
    /// any a newer app wrote), kept as they came.
    pub(crate) head: Obj,
    pub(crate) room: Value,
    pub(crate) items: Vec<Value>,
    pub(crate) links: Vec<Value>,
    pub(crate) comments: Vec<Value>,
    pub(crate) files: Value,
    pub(crate) ids: Ids,
    pub(crate) clock: Clock,
    index: HashMap<String, usize>,
    index_ok: bool,
    undos: VecDeque<Step>,
    redos: Vec<Step>,
    open: Option<Step>,
    pub undo_limit: usize,
}

/// The key an id is indexed by (ids are compared as `===` does).
pub(crate) fn id_key(v: &Value) -> String {
    match v {
        Value::Str(s) => format!("s{s}"),
        v => format!("j{}", v.to_json()),
    }
}

impl Song {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        head: Obj,
        room: Value,
        items: Vec<Value>,
        links: Vec<Value>,
        comments: Vec<Value>,
        files: Value,
        ids: Ids,
        clock: Clock,
    ) -> Self {
        Song {
            head,
            room,
            items,
            links,
            comments,
            files,
            ids,
            clock,
            index: HashMap::new(),
            index_ok: false,
            undos: VecDeque::new(),
            redos: Vec::new(),
            open: None,
            undo_limit: UNDO_LIMIT,
        }
    }

    // ---- Reading ----

    pub fn room(&self) -> &Value {
        &self.room
    }
    pub fn items(&self) -> &[Value] {
        &self.items
    }
    pub fn links(&self) -> &[Value] {
        &self.links
    }
    pub fn comments(&self) -> &[Value] {
        &self.comments
    }
    pub fn files(&self) -> &Value {
        &self.files
    }
    pub fn head(&self) -> &Obj {
        &self.head
    }
    pub fn room_id(&self) -> Value {
        self.room.get("id").cloned().unwrap_or(Value::Null)
    }
    pub(crate) fn room_obj(&self) -> &Obj {
        self.room.as_obj().expect("the room is an object")
    }

    /// The time now (ms since 1970), as Date.now() gives it.
    pub fn now(&self) -> f64 {
        match self.clock {
            Clock::Fixed(t) => t,
            Clock::System => system_now(),
        }
    }
    pub fn set_clock(&mut self, c: Clock) {
        self.clock = c;
    }
    /// Seeds the ids' random part and counter (tests that compare with model.js newId).
    pub fn seed_ids(&mut self, seed: u32, counter: u32) {
        self.ids = Ids::new(seed);
        self.ids.counter = counter;
    }
    pub(crate) fn new_id(&mut self, prefix: &str, now: f64) -> String {
        self.ids.next(prefix, now)
    }

    /// Where the item with this id is (the first, as `find` does).
    pub fn item_pos(&mut self, id: &Value) -> Option<usize> {
        if !self.index_ok {
            self.index.clear();
            for (i, it) in self.items.iter().enumerate() {
                if let Some(id) = it.get("id") {
                    self.index.entry(id_key(id)).or_insert(i);
                }
            }
            self.index_ok = true;
        }
        self.index.get(&id_key(id)).copied()
    }
    pub fn item(&mut self, id: &Value) -> Option<&Value> {
        let i = self.item_pos(id)?;
        self.items.get(i)
    }

    // ---- Undo ----

    pub fn can_undo(&self) -> bool {
        !self.undos.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redos.is_empty()
    }
    pub fn undo_labels(&self) -> Vec<String> {
        self.undos.iter().map(|s| s.label.clone()).collect()
    }
    pub fn redo_labels(&self) -> Vec<String> {
        self.redos.iter().map(|s| s.label.clone()).collect()
    }
    /// Forgets the history (a song just opened).
    pub fn clear_history(&mut self) {
        self.undos.clear();
        self.redos.clear();
        self.open = None;
    }

    /// Takes the last step back. Its label, or None with nothing to undo.
    pub fn undo(&mut self) -> Option<String> {
        self.end_step();
        let s = self.undos.pop_back()?;
        let back = self.revert(s);
        let label = back.label.clone();
        self.redos.push(back);
        Some(label)
    }
    /// Makes the last undone step again.
    pub fn redo(&mut self) -> Option<String> {
        self.end_step();
        let s = self.redos.pop()?;
        let again = self.revert(s);
        let label = again.label.clone();
        self.push_undo(again);
        Some(label)
    }

    fn revert(&mut self, s: Step) -> Step {
        let mut back = Vec::with_capacity(s.ops.len());
        for op in s.ops.into_iter().rev() {
            back.push(
                self.apply_op(op)
                    .expect("an undo step applies to the song it was made on"),
            );
        }
        Step {
            label: s.label,
            ops: back,
        }
    }

    fn push_undo(&mut self, s: Step) {
        self.undos.push_back(s);
        while self.undos.len() > self.undo_limit.max(1) {
            self.undos.pop_front();
        }
    }

    /// Starts a step that the next commands join until [`Song::end_step`] (a knob turned live,
    /// a drag): one undo step for all of them.
    pub fn begin_step(&mut self, label: &str) {
        self.end_step();
        self.open = Some(Step {
            label: label.to_string(),
            ops: Vec::new(),
        });
    }
    /// Ends the step [`Song::begin_step`] started (nothing if it changed nothing).
    pub fn end_step(&mut self) {
        if let Some(s) = self.open.take() {
            if !s.ops.is_empty() {
                self.push_undo(s);
                self.redos.clear();
            }
        }
    }

    /// Makes `f`'s changes as one undo step named `label` (or part of the open step). All or
    /// nothing: if `f` fails, what it changed is taken back.
    pub fn edit<R>(
        &mut self,
        label: &str,
        f: impl FnOnce(&mut Tx) -> Result<R, Error>,
    ) -> Result<R, Error> {
        let mut tx = Tx {
            song: self,
            ops: Vec::new(),
        };
        match f(&mut tx) {
            Ok(r) => {
                let ops = std::mem::take(&mut tx.ops);
                if !ops.is_empty() {
                    if let Some(open) = self.open.as_mut() {
                        open.ops.extend(ops);
                    } else {
                        self.push_undo(Step {
                            label: label.to_string(),
                            ops,
                        });
                        self.redos.clear();
                    }
                }
                Ok(r)
            }
            Err(e) => {
                let ops = std::mem::take(&mut tx.ops);
                self.revert(Step {
                    label: String::new(),
                    ops,
                });
                Err(e)
            }
        }
    }

    // ---- Applying ops ----

    fn list_mut(&mut self, l: List) -> &mut Vec<Value> {
        match l {
            List::Items => &mut self.items,
            List::Links => &mut self.links,
            List::Comments => &mut self.comments,
        }
    }

    fn root_mut(&mut self, r: Root) -> Result<&mut Value, Error> {
        let v = match r {
            Root::Room => Some(&mut self.room),
            Root::Item(i) => self.items.get_mut(i),
            Root::Link(i) => self.links.get_mut(i),
            Root::Comment(i) => self.comments.get_mut(i),
            Root::Files => Some(&mut self.files),
            Root::Head => return err("the head is not a value"),
        };
        v.ok_or_else(|| Error(format!("no {r:?}")))
    }

    fn at_mut(&mut self, r: Root, path: &[Seg]) -> Result<&mut Value, Error> {
        let mut v = self.root_mut(r)?;
        for s in path {
            v = match (s, v) {
                (Seg::Key(k), Value::Obj(o)) => {
                    o.get_mut(k).ok_or_else(|| Error(format!("no field {k}")))?
                }
                (Seg::Idx(i), Value::Arr(a)) => a
                    .get_mut(*i)
                    .ok_or_else(|| Error(format!("no entry {i}")))?,
                (s, _) => return err(format!("can't step into {s:?}")),
            };
        }
        Ok(v)
    }

    fn obj_mut(&mut self, r: Root, path: &[Seg]) -> Result<&mut Obj, Error> {
        if r == Root::Head {
            if !path.is_empty() {
                return err("the head has no paths");
            }
            return Ok(&mut self.head);
        }
        self.at_mut(r, path)?
            .as_obj_mut()
            .ok_or_else(|| Error("not an object".into()))
    }

    fn arr_mut(&mut self, r: Root, path: &[Seg]) -> Result<&mut Vec<Value>, Error> {
        self.at_mut(r, path)?
            .as_arr_mut()
            .ok_or_else(|| Error("not a list".into()))
    }

    fn touches_ids(&mut self, r: Root, path: &[Seg], key: Option<&str>) {
        if matches!(r, Root::Item(_)) && path.is_empty() && key.is_none_or(|k| k == "id") {
            self.index_ok = false;
        }
    }

    /// Applies one op; returns the op that takes it back.
    pub(crate) fn apply_op(&mut self, op: Op) -> Result<Op, Error> {
        Ok(match op {
            Op::Put {
                root,
                path,
                key,
                value,
            } => {
                self.touches_ids(root, &path, Some(&key));
                let o = self.obj_mut(root, &path)?;
                match o.insert(key.clone(), value) {
                    Some(old) => Op::Put {
                        root,
                        path,
                        key,
                        value: old,
                    },
                    None => Op::Del { root, path, key },
                }
            }
            Op::Del { root, path, key } => {
                self.touches_ids(root, &path, Some(&key));
                let o = self.obj_mut(root, &path)?;
                let (pos, value) = o
                    .remove(&key)
                    .ok_or_else(|| Error(format!("no field {key}")))?;
                Op::PutAt {
                    root,
                    path,
                    key,
                    value,
                    pos,
                }
            }
            Op::PutAt {
                root,
                path,
                key,
                value,
                pos,
            } => {
                self.touches_ids(root, &path, Some(&key));
                let o = self.obj_mut(root, &path)?;
                if o.has(&key) {
                    return err(format!("{key} is already there"));
                }
                o.insert_at(pos, key.clone(), value);
                Op::Del { root, path, key }
            }
            Op::ArrSet {
                root,
                path,
                idx,
                value,
            } => {
                let a = self.arr_mut(root, &path)?;
                let slot = a
                    .get_mut(idx)
                    .ok_or_else(|| Error(format!("no entry {idx}")))?;
                let old = std::mem::replace(slot, value);
                Op::ArrSet {
                    root,
                    path,
                    idx,
                    value: old,
                }
            }
            Op::ArrIns {
                root,
                path,
                idx,
                value,
            } => {
                let a = self.arr_mut(root, &path)?;
                if idx > a.len() {
                    return err("past the end");
                }
                a.insert(idx, value);
                Op::ArrDel { root, path, idx }
            }
            Op::ArrDel { root, path, idx } => {
                let a = self.arr_mut(root, &path)?;
                if idx >= a.len() {
                    return err("past the end");
                }
                let value = a.remove(idx);
                Op::ArrIns {
                    root,
                    path,
                    idx,
                    value,
                }
            }
            Op::SetRoot { root, value } => {
                self.touches_ids(root, &[], None);
                let slot = self.root_mut(root)?;
                let old = std::mem::replace(slot, value);
                Op::SetRoot { root, value: old }
            }
            Op::ListIns { list, idx, value } => {
                let n = self.list_mut(list).len();
                if idx > n {
                    return err("past the end");
                }
                if list == List::Items {
                    if idx == n && self.index_ok {
                        if let Some(id) = value.get("id") {
                            self.index.entry(id_key(id)).or_insert(idx);
                        }
                    } else {
                        self.index_ok = false;
                    }
                }
                self.list_mut(list).insert(idx, value);
                Op::ListDel { list, idx }
            }
            Op::ListDel { list, idx } => {
                let l = self.list_mut(list);
                if idx >= l.len() {
                    return err("past the end");
                }
                let value = l.remove(idx);
                if list == List::Items {
                    let last = idx == self.items.len();
                    match value.get("id") {
                        // The last entry going: only its own key (if it was the one indexed).
                        Some(id) if last && self.index_ok => {
                            let k = id_key(id);
                            if self.index.get(&k) == Some(&idx) {
                                self.index.remove(&k);
                            }
                        }
                        _ => self.index_ok = false,
                    }
                }
                Op::ListIns { list, idx, value }
            }
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn system_now() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as f64)
        .unwrap_or(0.0)
}
#[cfg(target_arch = "wasm32")]
fn system_now() -> f64 {
    0.0
}

/// A change being made: applies ops to the song and keeps how to take each back.
pub struct Tx<'a> {
    pub(crate) song: &'a mut Song,
    ops: Vec<Op>,
}

impl Tx<'_> {
    pub fn song(&self) -> &Song {
        self.song
    }
    pub fn song_mut(&mut self) -> &mut Song {
        self.song
    }
    pub fn now(&self) -> f64 {
        self.song.now()
    }
    pub fn new_id(&mut self, prefix: &str, now: f64) -> String {
        self.song.new_id(prefix, now)
    }
    /// Applies an op (kept for undo).
    pub fn op(&mut self, op: Op) -> Result<(), Error> {
        let back = self.song.apply_op(op)?;
        self.ops.push(back);
        Ok(())
    }
    /// How many ops this change has made so far.
    pub fn len(&self) -> usize {
        self.ops.len()
    }
    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }

    fn current(&mut self, root: Root, path: &[Seg]) -> Option<&Value> {
        self.song.at_mut(root, path).ok().map(|v| &*v)
    }

    /// `obj[key] = value` at root/path; nothing if it already holds that.
    pub fn put(&mut self, root: Root, path: &[Seg], key: &str, value: Value) -> Result<(), Error> {
        let same = if root == Root::Head {
            self.song.head.get(key) == Some(&value)
        } else {
            self.current(root, path).and_then(|v| v.get(key)) == Some(&value)
        };
        if same {
            return Ok(());
        }
        self.op(Op::Put {
            root,
            path: path.to_vec(),
            key: key.to_string(),
            value,
        })
    }
    /// `delete obj[key]`; nothing if it isn't there.
    pub fn del(&mut self, root: Root, path: &[Seg], key: &str) -> Result<(), Error> {
        let has = if root == Root::Head {
            self.song.head.has(key)
        } else {
            self.current(root, path)
                .and_then(|v| v.as_obj())
                .is_some_and(|o| o.has(key))
        };
        if !has {
            return Ok(());
        }
        self.op(Op::Del {
            root,
            path: path.to_vec(),
            key: key.to_string(),
        })
    }
    /// Sets (Some) or deletes (None, JavaScript's undefined) a field.
    pub fn set(
        &mut self,
        root: Root,
        path: &[Seg],
        key: &str,
        value: Option<Value>,
    ) -> Result<(), Error> {
        match value {
            Some(v) => self.put(root, path, key, v),
            None => self.del(root, path, key),
        }
    }
    pub fn arr_set(
        &mut self,
        root: Root,
        path: &[Seg],
        idx: usize,
        value: Value,
    ) -> Result<(), Error> {
        if self
            .current(root, path)
            .and_then(|v| v.as_arr())
            .and_then(|a| a.get(idx))
            == Some(&value)
        {
            return Ok(());
        }
        self.op(Op::ArrSet {
            root,
            path: path.to_vec(),
            idx,
            value,
        })
    }
    pub fn arr_ins(
        &mut self,
        root: Root,
        path: &[Seg],
        idx: usize,
        value: Value,
    ) -> Result<(), Error> {
        self.op(Op::ArrIns {
            root,
            path: path.to_vec(),
            idx,
            value,
        })
    }
    pub fn arr_del(&mut self, root: Root, path: &[Seg], idx: usize) -> Result<(), Error> {
        self.op(Op::ArrDel {
            root,
            path: path.to_vec(),
            idx,
        })
    }
    pub fn set_root(&mut self, root: Root, value: Value) -> Result<(), Error> {
        if self.current(root, &[]) == Some(&value) {
            return Ok(());
        }
        self.op(Op::SetRoot { root, value })
    }
    pub fn push(&mut self, list: List, value: Value) -> Result<usize, Error> {
        let idx = self.song.list_mut(list).len();
        self.op(Op::ListIns { list, idx, value })?;
        Ok(idx)
    }
    pub fn list_ins(&mut self, list: List, idx: usize, value: Value) -> Result<(), Error> {
        self.op(Op::ListIns { list, idx, value })
    }
    pub fn list_del(&mut self, list: List, idx: usize) -> Result<(), Error> {
        self.op(Op::ListDel { list, idx })
    }
    /// `list = list.filter(keep)`, as removals from the end.
    pub fn retain(&mut self, list: List, keep: impl Fn(&Value) -> bool) -> Result<usize, Error> {
        let gone: Vec<usize> = self
            .song
            .list_mut(list)
            .iter()
            .enumerate()
            .filter(|(_, v)| !keep(v))
            .map(|(i, _)| i)
            .collect();
        for &i in gone.iter().rev() {
            self.list_del(list, i)?;
        }
        Ok(gone.len())
    }

    // Shorthands.
    pub fn room_put(&mut self, key: &str, value: impl Into<Value>) -> Result<(), Error> {
        self.put(Root::Room, &[], key, value.into())
    }
    pub fn item_put(&mut self, i: usize, key: &str, value: impl Into<Value>) -> Result<(), Error> {
        self.put(Root::Item(i), &[], key, value.into())
    }
    pub fn item_del(&mut self, i: usize, key: &str) -> Result<(), Error> {
        self.del(Root::Item(i), &[], key)
    }
}
