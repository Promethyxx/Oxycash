// oxycash-rs - merge.rs
// Three-way merge of two copies of a budget, using the last synchronised one as reference.
use serde_json::{Map, Value};

/// Merged as one block: the lines of the projection table have no identity.
const WHOLE: &str = "viabilite";

/// Settings of the screen, never worth a question.
const SILENT: [&str; 3] = ["tabs", "tutorial", "categories_seeded"];
/// The date of an entry, which follows its content.
const DATE: &str = "modified";

/// Where a value sits in a budget.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Key(String),
    Entry { id: String, name: String },
}

/// Something both sides changed differently. `None` is a removal.
#[derive(Debug, Clone, PartialEq)]
pub struct Conflict {
    pub path: Vec<Step>,
    pub local: Option<Value>,
    pub remote: Option<Value>,
    pub local_date: u64,
    pub remote_date: u64,
}

/// What each conflicting value is settled with.
#[derive(Clone, Copy, PartialEq)]
enum Keep {
    Local,
    Remote,
    Base,
    /// Nobody is asked: the local value, or the one that was edited rather than removed
    Either,
}

struct Walk {
    keep: Keep,
    path: Vec<Step>,
    /// Dates of the entries around the current value
    dates: Vec<(u64, u64)>,
    conflicts: Vec<Conflict>,
}

impl Walk {
    fn new(keep: Keep) -> Self {
        Self {
            keep,
            path: Vec::new(),
            dates: Vec::new(),
            conflicts: Vec::new(),
        }
    }

    fn conflict(
        &mut self,
        base: Option<&Value>,
        local: Option<&Value>,
        remote: Option<&Value>,
    ) -> Option<Value> {
        let (local_date, remote_date) = self.dates.last().copied().unwrap_or_default();
        self.conflicts.push(Conflict {
            path: self.path.clone(),
            local: local.cloned(),
            remote: remote.cloned(),
            local_date,
            remote_date,
        });
        match self.keep {
            Keep::Local => local,
            Keep::Remote => remote,
            Keep::Base => base,
            Keep::Either => local.or(remote),
        }
        .cloned()
    }
}

/// The outcome of a merge that leaves the choices to the user.
pub struct Split {
    /// For this device: its own value wherever there is a conflict
    pub local: Value,
    /// For the server: the value it already had
    pub remote: Value,
    /// The new reference, unchanged on conflicts so that they are found again
    pub base: Value,
    pub conflicts: Vec<Conflict>,
}

pub fn split(base: &Value, local: &Value, remote: &Value) -> Split {
    let run = |keep| {
        let mut walk = Walk::new(keep);
        let value = node(&mut walk, Some(base), local, remote, false).unwrap_or_default();
        (value, walk.conflicts)
    };
    let (mine, conflicts) = run(Keep::Local);
    Split {
        local: mine,
        remote: run(Keep::Remote).0,
        base: run(Keep::Base).0,
        conflicts,
    }
}

/// When both sides changed the same value, `local` wins.
pub fn merge(base: &Value, local: &Value, remote: &Value) -> Value {
    node(
        &mut Walk::new(Keep::Either),
        Some(base),
        local,
        remote,
        false,
    )
    .unwrap_or_default()
}

/// `known` tells that what holds this value was there at the last synchronisation.
fn node(
    walk: &mut Walk,
    base: Option<&Value>,
    local: &Value,
    remote: &Value,
    known: bool,
) -> Option<Value> {
    if local == remote || Some(remote) == base {
        return Some(local.clone());
    }
    if Some(local) == base {
        return Some(remote.clone());
    }
    match (local, remote) {
        (Value::Object(l), Value::Object(r)) => Some(Value::Object(objects(walk, base, l, r))),
        (Value::Array(l), Value::Array(r)) => {
            let b = base
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default();
            Some(Value::Array(arrays(walk, b, l, r)))
        }
        _ if known => walk.conflict(base, Some(local), Some(remote)),
        _ => Some(local.clone()),
    }
}

fn date(entry: Option<&Value>) -> u64 {
    entry
        .and_then(|v| v.get(DATE)?.as_u64())
        .unwrap_or_default()
}

fn objects(
    walk: &mut Walk,
    base: Option<&Value>,
    local: &Map<String, Value>,
    remote: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = Map::new();
    let known = base.is_some_and(Value::is_object);
    let added = remote.keys().filter(|k| !local.contains_key(*k));
    let dated = local.contains_key(DATE) || remote.contains_key(DATE);
    let dates = |side: &Map<String, Value>| side.get(DATE).and_then(Value::as_u64).unwrap_or(0);
    if dated {
        walk.dates.push((dates(local), dates(remote)));
    }
    let before = walk.conflicts.len();
    for key in local.keys().chain(added).filter(|k| *k != DATE) {
        let b = base.and_then(|v| v.get(key));
        // An empty list is left out of the file
        let empty = Value::Array(Vec::new());
        let mut l = local.get(key);
        let mut r = remote.get(key);
        if l.or(r).is_some_and(Value::is_array) {
            l = l.or(Some(&empty));
            r = r.or(Some(&empty));
        }
        let asks = known && !SILENT.contains(&key.as_str());
        walk.path.push(Step::Key(key.clone()));
        let value = match (l, r) {
            (Some(l), Some(r)) if key == WHOLE => {
                if l == r || b == Some(r) {
                    Some(l.clone())
                } else if b == Some(l) {
                    Some(r.clone())
                } else if asks {
                    walk.conflict(b, Some(l), Some(r))
                } else {
                    Some(l.clone())
                }
            }
            (Some(l), Some(r)) => node(walk, b, l, r, asks),
            // Removed on one side and left alone on the other
            (Some(x), None) | (None, Some(x)) if b == Some(x) => None,
            // Removed on one side and changed on the other
            (l, r) if asks && b.is_some() => walk.conflict(b, l, r),
            (l, r) => l.or(r).cloned(),
        };
        walk.path.pop();
        if let Some(value) = value {
            out.insert(key.clone(), value);
        }
    }
    if dated {
        walk.dates.pop();
        let (l, r) = (dates(local), dates(remote));
        let date = match walk.keep {
            _ if walk.conflicts.len() == before => l.max(r),
            Keep::Either => l.max(r),
            Keep::Local => l,
            Keep::Remote => r,
            Keep::Base => self::date(base),
        };
        if date > 0 {
            out.insert(DATE.to_string(), date.into());
        }
    }
    out
}

fn arrays(walk: &mut Walk, base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
    let all = || base.iter().chain(local).chain(remote);
    if all().all(Value::is_number) {
        if local.len() != remote.len() {
            return local.to_vec();
        }
        local
            .iter()
            .zip(remote)
            .enumerate()
            .map(|(i, (l, r))| node(walk, base.get(i), l, r, false).unwrap_or_default())
            .collect()
    } else if all().all(|v| name(v).is_some()) {
        items(walk, base, local, remote)
    } else {
        counted(base, local, remote)
    }
}

/// Entries without identity, such as payments: what each side added or removed is applied.
fn counted(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
    let count = |list: &[Value], v: &Value| list.iter().filter(|x| *x == v).count();
    let mut out: Vec<Value> = Vec::new();
    for v in local.iter().chain(remote) {
        let (b, l, r) = (count(base, v), count(local, v), count(remote, v));
        let wanted = if l == r || r == b {
            l
        } else if l == b {
            r
        } else {
            l.max(r)
        };
        if count(&out, v) < wanted {
            out.push(v.clone());
        }
    }
    out
}

fn name(v: &Value) -> Option<&str> {
    ["name", "label", "creancier"]
        .iter()
        .find_map(|key| v.get(*key)?.as_str())
}

fn id(v: &Value) -> &str {
    v.get("id").and_then(Value::as_str).unwrap_or_default()
}

/// The content without identifiers.
fn content(v: &Value) -> Value {
    match v {
        Value::Object(o) => Value::Object(
            o.iter()
                .filter(|(k, _)| *k != "id" && *k != DATE)
                .map(|(k, v)| (k.clone(), content(v)))
                .collect(),
        ),
        Value::Array(a) => Value::Array(a.iter().map(content).collect()),
        other => other.clone(),
    }
}

/// For each entry, its counterpart in `base`: by identifier, else by name.
fn pair(list: &[Value], base: &[Value]) -> Vec<Option<usize>> {
    let mut used = vec![false; base.len()];
    let mut found = vec![None; list.len()];
    for by_id in [true, false] {
        for (i, v) in list.iter().enumerate() {
            if found[i].is_some() {
                continue;
            }
            let hit = base.iter().enumerate().position(|(j, b)| {
                !used[j]
                    && if by_id {
                        !id(v).is_empty() && id(v) == id(b)
                    } else {
                        (id(v).is_empty() || id(b).is_empty()) && name(v) == name(b)
                    }
            });
            if let Some(j) = hit {
                used[j] = true;
                found[i] = Some(j);
            }
        }
    }
    found
}

fn step(entry: &Value) -> Step {
    Step::Entry {
        id: id(entry).to_string(),
        name: name(entry).unwrap_or_default().to_string(),
    }
}

/// An entry removed on one side and changed on the other since `base`.
fn removed(
    walk: &mut Walk,
    base: &Value,
    local: Option<&Value>,
    remote: Option<&Value>,
) -> Option<Value> {
    walk.path.extend(local.or(remote).map(step));
    walk.dates.push((date(local), date(remote)));
    let value = walk.conflict(Some(base), local, remote);
    walk.dates.pop();
    walk.path.pop();
    value
}

fn items(walk: &mut Walk, base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
    let in_local = pair(local, base);
    let in_remote = pair(remote, base);
    let mut taken = vec![false; remote.len()];
    let mut out = Vec::new();
    for (l, from) in local.iter().zip(&in_local) {
        let other = remote.iter().enumerate().position(|(j, r)| {
            !taken[j]
                && match from {
                    Some(_) => in_remote[j] == *from,
                    // Added on both sides
                    None => {
                        in_remote[j].is_none()
                            && ((!id(l).is_empty() && id(l) == id(r))
                                || ((id(l).is_empty() || id(r).is_empty())
                                    && content(l) == content(r)))
                    }
                }
        });
        match (other, from) {
            (Some(j), _) => {
                taken[j] = true;
                let b = from.map(|i| &base[i]);
                walk.path.push(step(l));
                out.extend(node(walk, b, l, &remote[j], b.is_some()));
                walk.path.pop();
            }
            (None, Some(i)) if content(l) == content(&base[*i]) => {}
            (None, Some(i)) => out.extend(removed(walk, &base[*i], Some(l), None)),
            (None, None) => out.push(l.clone()),
        }
    }
    for (j, r) in remote.iter().enumerate() {
        if taken[j] {
            continue;
        }
        match in_remote[j] {
            Some(i) if content(r) == content(&base[i]) => {}
            Some(i) => out.extend(removed(walk, &base[i], None, Some(r))),
            None => out.push(r.clone()),
        }
    }
    let key = |v: &Value| name(v).unwrap_or_default().to_lowercase();
    if local.is_sorted_by_key(key) {
        out.sort_by_key(key);
    }
    out
}

/// Set the value found at `path`, or remove it. False when what holds it is gone.
pub fn patch(target: &mut Value, path: &[Step], value: Option<&Value>) -> bool {
    let Some((step, rest)) = path.split_first() else {
        return false;
    };
    match step {
        Step::Key(key) => {
            let Some(map) = target.as_object_mut() else {
                return false;
            };
            if rest.is_empty() {
                match value {
                    Some(value) => map.insert(key.clone(), value.clone()),
                    None => map.remove(key),
                };
                return true;
            }
            let child = map
                .entry(key.clone())
                .or_insert_with(|| match rest.first() {
                    Some(Step::Entry { .. }) => Value::Array(Vec::new()),
                    _ => Value::Object(Map::new()),
                });
            patch(child, rest, value)
        }
        Step::Entry {
            id: wanted,
            name: called,
        } => {
            let Some(list) = target.as_array_mut() else {
                return false;
            };
            let found = list
                .iter()
                .position(|v| !wanted.is_empty() && id(v) == wanted)
                .or_else(|| {
                    list.iter().position(|v| {
                        (wanted.is_empty() || id(v).is_empty()) && name(v) == Some(called)
                    })
                });
            match (found, rest.is_empty(), value) {
                (Some(i), true, Some(value)) => list[i] = value.clone(),
                (Some(i), true, None) => {
                    list.remove(i);
                }
                (Some(i), false, _) => return patch(&mut list[i], rest, value),
                (None, true, Some(value)) => list.push(value.clone()),
                (None, true, None) => {}
                (None, false, _) => return false,
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(id: &str, name: &str, bank: u32) -> Value {
        json!({ "id": id, "name": name, "bank": bank })
    }

    #[test]
    fn changes_from_both_sides_are_kept() {
        let base = json!({ "l": [line("1", "a", 1), line("2", "b", 2), line("3", "c", 3)] });
        let local = json!({ "l": [line("1", "a", 10), line("2", "b", 2), line("4", "d", 4)] });
        let remote = json!({ "l": [
            line("1", "a", 1), line("2", "b2", 2), line("3", "c", 3), line("5", "e", 5)
        ] });
        assert_eq!(
            merge(&base, &local, &remote),
            json!({ "l": [
                line("1", "a", 10), line("2", "b2", 2), line("4", "d", 4), line("5", "e", 5)
            ] })
        );
    }

    #[test]
    fn conflicts_go_to_the_local_side_and_edits_survive_removal() {
        let base = json!([line("1", "a", 1), line("2", "b", 2)]);
        let local = json!([line("1", "a", 10)]);
        let remote = json!([line("1", "a", 20), line("2", "b", 9)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([line("1", "a", 10), line("2", "b", 9)])
        );
    }

    #[test]
    fn lines_saved_before_identifiers_are_matched_by_name() {
        let base = json!([line("", "a", 1), line("", "b", 2)]);
        let local = json!([line("x", "a", 1), line("y", "b", 5)]);
        let remote = json!([line("z", "a", 7)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([line("x", "a", 7), line("y", "b", 5)])
        );
    }

    #[test]
    fn a_list_emptied_on_one_side_keeps_what_the_other_added() {
        let base = json!({ "rebates": [line("1", "a", 1)] });
        let local = json!({});
        let remote = json!({ "rebates": [line("1", "a", 1), line("2", "b", 2)] });
        assert_eq!(
            merge(&base, &local, &remote),
            json!({ "rebates": [line("2", "b", 2)] })
        );
    }

    #[test]
    fn payments_from_both_sides_add_up() {
        let pay = |n| json!({ "date": "2026-01-01", "amount": n });
        let base = json!([pay(1), pay(2)]);
        let local = json!([pay(1), pay(2), pay(3)]);
        let remote = json!([pay(2), pay(4)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([pay(2), pay(3), pay(4)])
        );
    }

    fn split_line(bank: u32, cash: u32) -> Value {
        json!({ "id": "1", "name": "rent", "banque": bank, "cash": cash })
    }

    #[test]
    fn bank_and_cash_edited_on_different_sides_are_both_kept() {
        let base = json!([split_line(100, 0)]);
        let local = json!([split_line(150, 0)]);
        let remote = json!([split_line(100, 50)]);
        assert_eq!(merge(&base, &local, &remote), json!([split_line(150, 50)]));
    }

    #[test]
    fn bank_edited_on_both_sides_keeps_the_local_value() {
        let base = json!([split_line(100, 0)]);
        let local = json!([split_line(150, 0)]);
        let remote = json!([split_line(120, 30)]);
        assert_eq!(merge(&base, &local, &remote), json!([split_line(150, 30)]));
    }

    #[test]
    fn an_unchanged_side_returns_the_other() {
        let base = json!({ "a": 1 });
        let changed = json!({ "a": 2 });
        assert_eq!(merge(&base, &base, &changed), changed);
        assert_eq!(merge(&base, &changed, &base), changed);
        assert_eq!(merge(&base, &changed, &changed), changed);
    }

    #[test]
    fn the_projection_is_taken_as_one_block() {
        let table = |v: [u32; 2]| json!({ "viabilite": { "v": v } });
        let (base, local, remote) = (table([1, 2]), table([5, 2]), table([1, 9]));
        assert_eq!(merge(&base, &local, &remote), table([5, 2]));
        let touched = json!({ "viabilite": { "v": [1, 2] }, "x": 2 });
        let base = json!({ "viabilite": { "v": [1, 2] }, "x": 1 });
        assert_eq!(
            merge(
                &base,
                &touched,
                &json!({ "viabilite": { "v": [9, 9] }, "x": 1 })
            ),
            json!({ "viabilite": { "v": [9, 9] }, "x": 2 })
        );
    }

    #[test]
    fn number_lists_merge_by_position_unless_their_length_differs() {
        assert_eq!(
            merge(&json!([1, 2]), &json!([5, 2]), &json!([1, 9])),
            json!([5, 9])
        );
        assert_eq!(
            merge(&json!([1, 2]), &json!([1, 2, 3]), &json!([1, 5])),
            json!([1, 2, 3])
        );
    }

    #[test]
    fn a_key_removed_on_one_side_returns_only_if_the_other_edited_it() {
        let base = json!({ "a": 1, "b": 2 });
        let local = json!({ "a": 1 });
        assert_eq!(
            merge(&base, &local, &json!({ "a": 2, "b": 2 })),
            json!({ "a": 2 })
        );
        assert_eq!(
            merge(&base, &local, &json!({ "a": 1, "b": 3 })),
            json!({ "a": 1, "b": 3 })
        );
    }

    #[test]
    fn a_line_added_on_both_sides_is_not_duplicated() {
        let base = json!([line("0", "z", 0)]);
        let local = json!([line("0", "z", 0), line("1", "a", 1)]);
        let remote = json!([line("0", "z", 0), line("1", "a", 1), line("2", "b", 2)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([line("0", "z", 0), line("1", "a", 1), line("2", "b", 2)])
        );

        let base = json!([line("", "x", 0)]);
        let local = json!([line("", "x", 0), line("", "n", 1)]);
        let remote = json!([line("", "x", 0), line("", "n", 1), line("", "m", 2)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([line("", "x", 0), line("", "n", 1), line("", "m", 2)])
        );
    }

    #[test]
    fn a_sorted_list_stays_sorted_after_the_merge() {
        let base = json!([line("1", "a", 1)]);
        let local = json!([line("1", "a", 1), line("3", "c", 3)]);
        let remote = json!([line("1", "a", 1), line("2", "b", 2)]);
        assert_eq!(
            merge(&base, &local, &remote),
            json!([line("1", "a", 1), line("2", "b", 2), line("3", "c", 3)])
        );
    }

    #[test]
    fn a_payment_removed_on_each_side_is_removed() {
        let pay = |n| json!({ "date": "2026-01-01", "amount": n });
        let base = json!([pay(1), pay(2), pay(3)]);
        let local = json!([pay(1), pay(3)]);
        let remote = json!([pay(1), pay(2)]);
        assert_eq!(merge(&base, &local, &remote), json!([pay(1)]));
    }

    #[test]
    fn values_of_different_types_keep_the_local_one() {
        let base = json!({ "a": 1 });
        let local = json!({ "a": "x" });
        let remote = json!({ "a": [1] });
        assert_eq!(merge(&base, &local, &remote), json!({ "a": "x" }));
    }

    #[test]
    fn a_value_changed_on_both_sides_is_left_to_the_user() {
        let doc = |bank, date: u64| json!({ "l": [{ "id": "1", "name": "rent", "bank": bank, "modified": date }] });
        let out = split(&doc(1, 5), &doc(2, 6), &doc(3, 7));
        assert_eq!(out.conflicts.len(), 1);
        assert_eq!(
            (out.conflicts[0].local_date, out.conflicts[0].remote_date),
            (6, 7)
        );
        assert_eq!(out.local, doc(2, 6));
        assert_eq!(out.remote, doc(3, 7));
        assert_eq!(out.base, doc(1, 5));
        // Choosing this device moves the reference to the server value
        let mut base = out.base;
        let spot = &out.conflicts[0];
        assert!(patch(&mut base, &spot.path, spot.remote.as_ref()));
        let next = split(&base, &out.local, &out.remote);
        assert!(next.conflicts.is_empty());
        assert_eq!(next.remote, doc(2, 7));
    }

    #[test]
    fn a_removal_against_an_edit_stays_on_each_side() {
        let base = json!({ "l": [line("1", "a", 1)] });
        let gone = json!({ "l": [] });
        let edited = json!({ "l": [line("1", "a", 9)] });
        for (local, remote) in [(&gone, &edited), (&edited, &gone)] {
            let out = split(&base, local, remote);
            assert_eq!(out.conflicts.len(), 1);
            assert_eq!(&out.local, local);
            assert_eq!(&out.remote, remote);
            assert_eq!(out.base, base);
        }
    }

    #[test]
    fn without_a_reference_nothing_is_asked() {
        let out = split(&Value::Null, &json!({ "a": 1 }), &json!({ "a": 2 }));
        assert!(out.conflicts.is_empty());
    }
}
