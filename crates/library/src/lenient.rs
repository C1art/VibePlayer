//! Reading persisted files that are partly damaged, or written by a newer version, without
//! losing the parts that are fine.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// Reads `text`, leaving fields that don't fit at their defaults. `None` when it isn't JSON.
pub(crate) fn from_json<T>(text: &str) -> Option<T>
where
    T: Default + Serialize + DeserializeOwned,
{
    if let Ok(value) = serde_json::from_str(text) {
        return Some(value);
    }
    let found = serde_json::from_str(text).ok()?;
    let mut merged = serde_json::to_value(T::default()).ok()?;
    merge(&mut merged, "", found, &|candidate| {
        T::deserialize(candidate).is_ok()
    });
    serde_json::from_value(merged).ok()
}

/// Puts `found` at `pointer` in `root` if it `fits`, else as much of what is in it as does.
fn merge(root: &mut Value, pointer: &str, found: Value, fits: &impl Fn(&Value) -> bool) {
    let Some(slot) = root.pointer_mut(pointer) else {
        return;
    };
    let default = std::mem::replace(slot, found.clone());
    if fits(root) {
        return;
    }
    let has_fields = default.is_object();
    if let Some(slot) = root.pointer_mut(pointer) {
        *slot = default;
    }
    if let (Value::Object(fields), true) = (found, has_fields) {
        for (name, value) in fields {
            let name = name.replace('~', "~0").replace('/', "~1");
            merge(root, &format!("{pointer}/{name}"), value, fits);
        }
    }
}

/// For a list whose damaged entries are left out.
pub(crate) fn readable_entries<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let entries = Vec::<Value>::deserialize(deserializer)?;
    let read = entries.into_iter().map(serde_json::from_value);
    Ok(read.filter_map(Result::ok).collect())
}
