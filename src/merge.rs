// oxycash-rs - merge.rs
// Three-way merge of two copies of a budget, using the last synchronised one as reference.
use serde_json::{Map, Value};

/// Merged as one block: the lines of the projection table have no identity.
const WHOLE: &str = "viabilite";

/// When both sides changed the same value, `local` wins.
pub fn merge(base: &Value, local: &Value, remote: &Value) -> Value {
    if local == remote || remote == base {
        return local.clone();
    }
    if local == base {
        return remote.clone();
    }
    match (local, remote) {
        (Value::Object(l), Value::Object(r)) => Value::Object(objects(base, l, r)),
        (Value::Array(l), Value::Array(r)) => {
            let b = base.as_array().map(Vec::as_slice).unwrap_or_default();
            Value::Array(arrays(b, l, r))
        }
        _ => local.clone(),
    }
}

fn objects(
    base: &Value,
    local: &Map<String, Value>,
    remote: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = Map::new();
    let added = remote.keys().filter(|k| !local.contains_key(*k));
    for key in local.keys().chain(added) {
        let b = base.get(key);
        // An empty list is left out of the file
        let empty = Value::Array(Vec::new());
        let mut l = local.get(key);
        let mut r = remote.get(key);
        if l.or(r).is_some_and(Value::is_array) {
            l = l.or(Some(&empty));
            r = r.or(Some(&empty));
        }
        let value = match (l, r) {
            (Some(l), Some(r)) if key == WHOLE => Some(if b == Some(l) { r } else { l }.clone()),
            (Some(l), Some(r)) => Some(merge(b.unwrap_or(&Value::Null), l, r)),
            // Removed on one side: it stays only if the other side changed it
            (Some(x), None) | (None, Some(x)) => (b != Some(x)).then(|| x.clone()),
            (None, None) => None,
        };
        if let Some(value) = value {
            out.insert(key.clone(), value);
        }
    }
    out
}

fn arrays(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
    let all = || base.iter().chain(local).chain(remote);
    if all().all(Value::is_number) {
        if local.len() != remote.len() {
            return local.to_vec();
        }
        local
            .iter()
            .zip(remote)
            .enumerate()
            .map(|(i, (l, r))| merge(base.get(i).unwrap_or(&Value::Null), l, r))
            .collect()
    } else if all().all(|v| name(v).is_some()) {
        items(base, local, remote)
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
                .filter(|(k, _)| *k != "id")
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

fn items(base: &[Value], local: &[Value], remote: &[Value]) -> Vec<Value> {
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
                let b = from.map_or(&Value::Null, |i| &base[i]);
                out.push(merge(b, l, &remote[j]));
            }
            (None, Some(i)) if content(l) == content(&base[*i]) => {}
            (None, _) => out.push(l.clone()),
        }
    }
    for (j, r) in remote.iter().enumerate() {
        let removed_here = in_remote[j].is_some_and(|i| content(r) == content(&base[i]));
        if !taken[j] && !removed_here {
            out.push(r.clone());
        }
    }
    let key = |v: &Value| name(v).unwrap_or_default().to_lowercase();
    if local.is_sorted_by_key(key) {
        out.sort_by_key(key);
    }
    out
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
}
