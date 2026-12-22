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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Root {
    Room,
    Item(usize),
    Link(usize),
    Comment(usize),
    Files,
    Head,
}

/// A step into a value: an object's key or an array's index.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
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
    /// Every op applied since last taken (when on): what a page's copy of the song replays to
    /// stay in step (docs/song.md, phase 2).
    log: Option<Vec<Op>>,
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
            log: None,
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
    /// A step that no longer applies (the song was changed under it without a step:
    /// [`Song::apply_quiet`]) clears the history instead, and the song is left as it was.
    pub fn undo(&mut self) -> Option<String> {
        self.end_step();
        let s = self.undos.pop_back()?;
        let Ok(back) = self.try_revert(s) else {
            self.clear_history();
            return None;
        };
        let label = back.label.clone();
        self.redos.push(back);
        Some(label)
    }
    /// Makes the last undone step again.
    pub fn redo(&mut self) -> Option<String> {
        self.end_step();
        let s = self.redos.pop()?;
        let Ok(again) = self.try_revert(s) else {
            self.clear_history();
            return None;
        };
        let label = again.label.clone();
        self.push_undo(again);
        Some(label)
    }

    fn revert(&mut self, s: Step) -> Step {
        self.try_revert(s)
            .expect("a change's own ops are taken back on the song they were made on")
    }

    /// Applies a step's ops last first; the step that takes them back. If one fails, those
    /// already applied are taken back and the song is as it was.
    fn try_revert(&mut self, s: Step) -> Result<Step, Error> {
        let mut back = Vec::with_capacity(s.ops.len());
        for op in s.ops.into_iter().rev() {
            match self.apply_op(op) {
                Ok(b) => back.push(b),
                Err(e) => {
                    for b in back.into_iter().rev() {
                        let _ = self.apply_op(b);
                    }
                    return Err(e);
                }
            }
        }
        Ok(Step {
            label: s.label,
            ops: back,
        })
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
    /// Ends the step [`Song::begin_step`] started (nothing if it changed nothing). Whether it
    /// became an undo step.
    pub fn end_step(&mut self) -> bool {
        if let Some(s) = self.open.take() {
            if !s.ops.is_empty() {
                self.push_undo(s);
                self.redos.clear();
                return true;
            }
        }
        false
    }

    /// Takes back everything the open step changed and drops it (a change the page refused:
    /// a frozen track's, a tempo change while recording). The redo history stays. Whether
    /// there was one.
    pub fn abort_step(&mut self) -> bool {
        match self.open.take() {
            Some(s) => {
                self.revert(s);
                true
            }
            None => false,
        }
    }

    /// Whether a step [`Song::begin_step`] started is open (a gesture under way).
    pub fn step_open(&self) -> bool {
        self.open.is_some()
    }

    /// Where the open step is now (how many edits it holds): [`Song::rollback_step`] takes back
    /// what it made after. 0 with no open step.
    pub fn step_mark(&self) -> usize {
        self.open.as_ref().map_or(0, |s| s.ops.len())
    }
    /// Takes back what the open step made since [`Song::step_mark`] gave `mark` (one edit of a
    /// live gesture the page refused: a frozen track's), the rest of the step kept open.
    /// Whether anything was.
    pub fn rollback_step(&mut self, mark: usize) -> bool {
        let Some(open) = self.open.as_mut() else {
            return false;
        };
        if open.ops.len() <= mark {
            return false;
        }
        let ops = open.ops.split_off(mark);
        let label = open.label.clone();
        self.revert(Step { label, ops });
        true
    }

    /// Runs a command without making it an undo step (a tempo followed from outside, a
    /// plug-in's settings read back before saving). The open step, if any, stays open.
    /// Steps made before it that it makes impossible to take back clear the history when
    /// undone (see [`Song::undo`]).
    pub fn apply_quiet(&mut self, cmd: &Value) -> Result<Value, Error> {
        let open = self.open.replace(Step {
            label: String::new(),
            ops: Vec::new(),
        });
        let r = self.apply(cmd);
        self.open = open;
        r
    }

    /// Whether the song notes the ops it applies (see [`Song::take_log`]).
    pub fn set_logging(&mut self, on: bool) {
        self.log = if on {
            Some(self.log.take().unwrap_or_default())
        } else {
            None
        };
    }
    /// The ops applied since last asked, in order, as they were applied (commands, undo and
    /// redo, aborted steps): a copy of the song kept elsewhere replays them to stay the same.
    /// An entry of a list written again later in the same batch is sent only as written last
    /// (see [`coalesce`]): a track command that renumbers 500 tracks writes each twice.
    pub fn take_log(&mut self) -> Vec<Op> {
        coalesce(self.log.as_mut().map(std::mem::take).unwrap_or_default())
    }
    /// Applies one op another song logged (see [`Song::take_log`]) to this copy of it: how a
    /// native client's mirror follows the song (docs/song.md "The API a native client uses").
    /// Not an undo step, never logged; an op that doesn't apply changes nothing.
    pub fn replay(&mut self, op: Op) -> Result<(), Error> {
        self.apply_op_now(op).map(|_| ())
    }
    /// The files, taken out of the song (the page keeps them; see [`Song::save_with_files`]).
    pub fn take_files(&mut self) -> Value {
        std::mem::replace(&mut self.files, Value::Obj(Obj::new()))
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
        let Some(mut log) = self.log.take() else {
            return self.apply_op_now(op);
        };
        let r = self.apply_op_now(op.clone());
        if r.is_ok() {
            log.push(op);
        }
        self.log = Some(log);
        r
    }

    fn apply_op_now(&mut self, op: Op) -> Result<Op, Error> {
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
                let same_id = match root {
                    Root::Item(i) => self
                        .items
                        .get(i)
                        .is_some_and(|o| o.get("id") == value.get("id")),
                    _ => true,
                };
                if !same_id {
                    self.touches_ids(root, &[], None);
                }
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

impl Root {
    fn to_value(self, o: &mut Obj) {
        let (r, i) = match self {
            Root::Room => ("room", None),
            Root::Item(i) => ("items", Some(i)),
            Root::Link(i) => ("links", Some(i)),
            Root::Comment(i) => ("comments", Some(i)),
            Root::Files => ("files", None),
            Root::Head => ("head", None),
        };
        o.insert("r", Value::from(r));
        if let Some(i) = i {
            o.insert("i", Value::Num(i as f64));
        }
    }
}

fn list_name(l: List) -> &'static str {
    match l {
        List::Items => "items",
        List::Links => "links",
        List::Comments => "comments",
    }
}

fn path_value(path: &[Seg]) -> Value {
    Value::Arr(
        path.iter()
            .map(|s| match s {
                Seg::Key(k) => Value::from(k.as_str()),
                Seg::Idx(i) => Value::Num(*i as f64),
            })
            .collect(),
    )
}

impl Op {
    /// The op as JSON for a copy of the song kept elsewhere (the page's, app/web/lite/
    /// songstore.js): `{ op, r, i?, path?, key?, idx?, pos?, list?, value? }`, `r` the root
    /// ("room", "items", "links", "comments", "files", "head") and `i` its entry.
    pub fn to_value(&self) -> Value {
        let mut o = Obj::new();
        match self {
            Op::Put {
                root,
                path,
                key,
                value,
            }
            | Op::PutAt {
                root,
                path,
                key,
                value,
                ..
            } => {
                o.insert(
                    "op",
                    Value::from(if matches!(self, Op::Put { .. }) {
                        "put"
                    } else {
                        "putAt"
                    }),
                );
                root.to_value(&mut o);
                o.insert("path", path_value(path));
                o.insert("key", Value::from(key.as_str()));
                o.insert("value", value.clone());
                if let Op::PutAt { pos, .. } = self {
                    o.insert("pos", Value::Num(*pos as f64));
                }
            }
            Op::Del { root, path, key } => {
                o.insert("op", Value::from("del"));
                root.to_value(&mut o);
                o.insert("path", path_value(path));
                o.insert("key", Value::from(key.as_str()));
            }
            Op::ArrSet {
                root,
                path,
                idx,
                value,
            }
            | Op::ArrIns {
                root,
                path,
                idx,
                value,
            } => {
                o.insert(
                    "op",
                    Value::from(if matches!(self, Op::ArrSet { .. }) {
                        "arrSet"
                    } else {
                        "arrIns"
                    }),
                );
                root.to_value(&mut o);
                o.insert("path", path_value(path));
                o.insert("idx", Value::Num(*idx as f64));
                o.insert("value", value.clone());
            }
            Op::ArrDel { root, path, idx } => {
                o.insert("op", Value::from("arrDel"));
                root.to_value(&mut o);
                o.insert("path", path_value(path));
                o.insert("idx", Value::Num(*idx as f64));
            }
            Op::SetRoot { root, value } => {
                o.insert("op", Value::from("setRoot"));
                root.to_value(&mut o);
                o.insert("value", value.clone());
            }
            Op::ListIns { list, idx, value } => {
                o.insert("op", Value::from("listIns"));
                o.insert("list", Value::from(list_name(*list)));
                o.insert("idx", Value::Num(*idx as f64));
                o.insert("value", value.clone());
            }
            Op::ListDel { list, idx } => {
                o.insert("op", Value::from("listDel"));
                o.insert("list", Value::from(list_name(*list)));
                o.insert("idx", Value::Num(*idx as f64));
            }
        }
        Value::Obj(o)
    }
}

/// The ops as the JSON list of their [`Op::to_value`]s, written straight out (the page asks for
/// them after every command: a renumbering of 500 tracks is a thousand ops).
pub fn ops_json(ops: &[Op]) -> String {
    use crate::json::{write_str, write_value};
    use std::fmt::Write;
    fn head(out: &mut String, op: &str, root: Root) {
        let (r, i) = match root {
            Root::Room => ("room", None),
            Root::Item(i) => ("items", Some(i)),
            Root::Link(i) => ("links", Some(i)),
            Root::Comment(i) => ("comments", Some(i)),
            Root::Files => ("files", None),
            Root::Head => ("head", None),
        };
        let _ = write!(out, r#"{{"op":"{op}","r":"{r}""#);
        if let Some(i) = i {
            let _ = write!(out, r#","i":{i}"#);
        }
    }
    fn path(out: &mut String, path: &[Seg]) {
        out.push_str(r#","path":["#);
        for (n, s) in path.iter().enumerate() {
            if n > 0 {
                out.push(',');
            }
            match s {
                Seg::Key(k) => write_str(k, out),
                Seg::Idx(i) => {
                    let _ = write!(out, "{i}");
                }
            }
        }
        out.push(']');
    }
    let mut out = String::with_capacity(ops.len() * 64);
    out.push('[');
    for (n, op) in ops.iter().enumerate() {
        if n > 0 {
            out.push(',');
        }
        match op {
            Op::Put {
                root,
                path: p,
                key,
                value,
            }
            | Op::PutAt {
                root,
                path: p,
                key,
                value,
                ..
            } => {
                let put = matches!(op, Op::Put { .. });
                head(&mut out, if put { "put" } else { "putAt" }, *root);
                path(&mut out, p);
                out.push_str(r#","key":"#);
                write_str(key, &mut out);
                out.push_str(r#","value":"#);
                write_value(value, &mut out);
                if let Op::PutAt { pos, .. } = op {
                    let _ = write!(out, r#","pos":{pos}"#);
                }
            }
            Op::Del { root, path: p, key } => {
                head(&mut out, "del", *root);
                path(&mut out, p);
                out.push_str(r#","key":"#);
                write_str(key, &mut out);
            }
            Op::ArrSet {
                root,
                path: p,
                idx,
                value,
            }
            | Op::ArrIns {
                root,
                path: p,
                idx,
                value,
            } => {
                let set = matches!(op, Op::ArrSet { .. });
                head(&mut out, if set { "arrSet" } else { "arrIns" }, *root);
                path(&mut out, p);
                let _ = write!(out, r#","idx":{idx},"value":"#);
                write_value(value, &mut out);
            }
            Op::ArrDel { root, path: p, idx } => {
                head(&mut out, "arrDel", *root);
                path(&mut out, p);
                let _ = write!(out, r#","idx":{idx}"#);
            }
            Op::SetRoot { root, value } => {
                head(&mut out, "setRoot", *root);
                out.push_str(r#","value":"#);
                write_value(value, &mut out);
            }
            Op::ListIns { list, idx, value } => {
                let _ = write!(
                    out,
                    r#"{{"op":"listIns","list":"{}","idx":{idx},"value":"#,
                    list_name(*list)
                );
                write_value(value, &mut out);
            }
            Op::ListDel { list, idx } => {
                let _ = write!(
                    out,
                    r#"{{"op":"listDel","list":"{}","idx":{idx}"#,
                    list_name(*list)
                );
            }
        }
        out.push('}');
    }
    out.push(']');
    out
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
    /// The ops that take back what this change made since it had made `n` (M30 songrec,
    /// additive): no longer part of the change (the caller makes them, or drops them).
    pub(crate) fn take_since(&mut self, n: usize) -> Vec<Op> {
        self.ops.split_off(n.min(self.ops.len()))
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

/// The ops without each `arr[idx] = value` that a later one sets again, when replaying the rest
/// still reaches the same song: nothing between them goes inside that entry or moves the
/// entries of its list (or of a list above it), and no whole root or list entry changes.
pub fn coalesce(ops: Vec<Op>) -> Vec<Op> {
    // Nothing to drop unless an entry is set twice (the usual case: looked at in one pass).
    let mut seen = std::collections::HashSet::new();
    let twice = ops.iter().any(|op| match op {
        Op::ArrSet {
            root, path, idx, ..
        } => !seen.insert((*root, path.as_slice(), *idx)),
        _ => false,
    });
    if !twice {
        return ops;
    }
    // The ArrSets after the op being looked at that still stand: (root, path, idx).
    let mut later: Vec<(Root, &[Seg], usize)> = Vec::new();
    let mut drop = vec![false; ops.len()];
    for (i, op) in ops.iter().enumerate().rev() {
        match op {
            Op::SetRoot { .. } | Op::ListIns { .. } | Op::ListDel { .. } => later.clear(),
            Op::ArrSet {
                root, path, idx, ..
            } => {
                if later
                    .iter()
                    .any(|(r, p, j)| r == root && *p == path.as_slice() && j == idx)
                {
                    drop[i] = true;
                    continue;
                }
                later.retain(|l| !blocks(*root, path, Some(*idx), false, l));
                later.push((*root, path, *idx));
            }
            Op::ArrIns { root, path, .. } | Op::ArrDel { root, path, .. } => {
                later.retain(|l| !blocks(*root, path, None, true, l));
            }
            Op::Put { root, path, .. }
            | Op::Del { root, path, .. }
            | Op::PutAt { root, path, .. } => {
                later.retain(|l| !blocks(*root, path, None, false, l));
            }
        }
    }
    if !drop.contains(&true) {
        return ops;
    }
    ops.into_iter()
        .zip(drop)
        .filter_map(|(o, d)| (!d).then_some(o))
        .collect()
}

/// Whether an op at `path` (an ArrSet's `idx`; `moves`: it inserts or deletes in the list at
/// `path`) stands between an earlier and a later write of entry `l`: it goes inside the entry, or
/// it moves the entries of the entry's list or of a list above it.
fn blocks(
    root: Root,
    path: &[Seg],
    idx: Option<usize>,
    moves: bool,
    l: &(Root, &[Seg], usize),
) -> bool {
    let (r, p, j) = *l;
    if r != root {
        return false;
    }
    // Inside the entry: the op's path starts with p + [j].
    let inside = path.len() > p.len() && path.starts_with(p) && path[p.len()] == Seg::Idx(j);
    let itself = idx == Some(j) && path == p;
    inside || itself || (moves && p.starts_with(path))
}

#[cfg(test)]
mod coalesce_tests {
    use super::*;

    fn set(path: &[&str], idx: usize, v: f64) -> Op {
        Op::ArrSet {
            root: Root::Room,
            path: path.iter().map(|&k| Seg::from(k)).collect(),
            idx,
            value: Value::Num(v),
        }
    }
    fn values(ops: &[Op]) -> Vec<f64> {
        ops.iter()
            .filter_map(|o| match o {
                Op::ArrSet {
                    value: Value::Num(v),
                    ..
                } => Some(*v),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn an_entry_written_twice_is_sent_once_unless_something_comes_between() {
        // Written again: only the last write goes; other entries and lists are untouched.
        let ops = vec![
            set(&["tracks"], 0, 1.0),
            set(&["tracks"], 1, 2.0),
            set(&["midi"], 0, 3.0),
            set(&["tracks"], 0, 4.0),
        ];
        assert_eq!(values(&coalesce(ops)), [2.0, 3.0, 4.0]);
        // The list's entries moved between the writes: both go.
        let ins = Op::ArrIns {
            root: Root::Room,
            path: vec![Seg::from("tracks")],
            idx: 0,
            value: Value::Null,
        };
        let ops = vec![
            set(&["tracks"], 0, 1.0),
            ins.clone(),
            set(&["tracks"], 0, 4.0),
        ];
        assert_eq!(coalesce(ops).len(), 3);
        // An edit inside the entry between the writes: both go.
        let inside = Op::Put {
            root: Root::Room,
            path: vec![Seg::from("tracks"), Seg::Idx(0)],
            key: "gain".into(),
            value: Value::Num(1.0),
        };
        let ops = vec![set(&["tracks"], 0, 1.0), inside, set(&["tracks"], 0, 4.0)];
        assert_eq!(coalesce(ops).len(), 3);
        // A list above it moved: both go.
        let above = Op::ArrDel {
            root: Root::Room,
            path: vec![Seg::from("tracks")],
            idx: 2,
        };
        let deep = |v| Op::ArrSet {
            root: Root::Room,
            path: vec![Seg::from("tracks"), Seg::Idx(3), Seg::from("devices")],
            idx: 0,
            value: Value::Num(v),
        };
        assert_eq!(coalesce(vec![deep(1.0), above, deep(2.0)]).len(), 3);
        // Another root's entry 0 is another entry.
        let item = Op::ArrSet {
            root: Root::Item(0),
            path: vec![Seg::from("tracks")],
            idx: 0,
            value: Value::Num(9.0),
        };
        assert_eq!(
            values(&coalesce(vec![
                set(&["tracks"], 0, 1.0),
                item,
                set(&["tracks"], 0, 4.0)
            ])),
            [9.0, 4.0]
        );
    }
}

#[cfg(test)]
mod ops_json_tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn written_as_their_values_are() {
        let v = parse(r#"{"a":[1,2.5,-3e-7,"x\"y\n"],"b":null,"c":true,"d":1e21,"e":-0}"#).unwrap();
        let p = vec![
            Seg::Key("tracks".into()),
            Seg::Idx(37),
            Seg::Key("ü \"k\"".into()),
        ];
        let ops = vec![
            Op::Put {
                root: Root::Room,
                path: p.clone(),
                key: "lane".into(),
                value: Value::Num(38.0),
            },
            Op::Put {
                root: Root::Item(4),
                path: vec![],
                key: "k".into(),
                value: v.clone(),
            },
            Op::Del {
                root: Root::Link(2),
                path: p.clone(),
                key: "color".into(),
            },
            Op::PutAt {
                root: Root::Comment(9),
                path: vec![],
                key: "x".into(),
                value: v.clone(),
                pos: 3,
            },
            Op::ArrSet {
                root: Root::Room,
                path: p.clone(),
                idx: 5,
                value: v.clone(),
            },
            Op::ArrIns {
                root: Root::Files,
                path: vec![],
                idx: 0,
                value: Value::Num(0.1 + 0.2),
            },
            Op::ArrDel {
                root: Root::Head,
                path: p.clone(),
                idx: 7,
            },
            Op::SetRoot {
                root: Root::Room,
                value: v.clone(),
            },
            Op::ListIns {
                list: List::Items,
                idx: 2,
                value: v.clone(),
            },
            Op::ListDel {
                list: List::Comments,
                idx: 1,
            },
        ];
        assert_eq!(
            ops_json(&ops),
            Value::Arr(ops.iter().map(Op::to_value).collect()).to_json()
        );
        assert_eq!(ops_json(&[]), "[]");
    }

    #[test]
    fn whole_numbers_as_javascript_writes_them() {
        use crate::json::num_to_string;
        for (x, s) in [
            (38.0, "38"),
            (-12.0, "-12"),
            (1_765_000_000_000.0, "1765000000000"),
            (9_007_199_254_740_992.0, "9007199254740992"),
            (1e20, "100000000000000000000"),
            (1e21, "1e+21"),
            (0.5, "0.5"),
            (-0.0, "0"),
        ] {
            assert_eq!(num_to_string(x), s);
        }
    }
}
