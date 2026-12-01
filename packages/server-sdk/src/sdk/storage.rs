use std::collections::HashMap;

use serde::de::DeserializeOwned;

use crate::error::SdkError;
use crate::types::StorageSnapshot;
#[cfg(target_arch = "wasm32")]
use crate::types::host_io::{
    StoreCasInput, StoreCasOutput, StoreDeleteInput, StoreGetInput, StoreGetOutput, StoreScanInput,
    StoreSetEntry, StoreSetInput,
};

pub struct Storage {
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) inner: StorageMock,
}

#[cfg(target_arch = "wasm32")]
impl Storage {
    pub fn get(&self, keys: &[&str]) -> Result<HashMap<String, String>, SdkError> {
        if keys.is_empty() {
            return Ok(HashMap::new());
        }
        Ok(self.get_with_revisions(keys)?.values)
    }

    fn get_with_revisions(&self, keys: &[&str]) -> Result<StoreGetOutput, SdkError> {
        let input = StoreGetInput {
            keys: keys.iter().map(|k| k.to_string()).collect(),
        };
        let result_json = unsafe { crate::host::raw::store_get(serde_json::to_string(&input)?)? };
        Ok(serde_json::from_str(&result_json)?)
    }

    pub fn get_one(&self, key: &str) -> Result<Option<String>, SdkError> {
        let mut map = self.get(&[key])?;
        Ok(map.remove(key))
    }

    pub fn set(&self, entries: &[(&str, &str)]) -> Result<(), SdkError> {
        if entries.is_empty() {
            return Ok(());
        }
        let input = StoreSetInput {
            entries: entries
                .iter()
                .map(|(key, value)| StoreSetEntry {
                    key: key.to_string(),
                    value: value.to_string(),
                })
                .collect(),
        };
        unsafe { crate::host::raw::store_set(serde_json::to_string(&input)?)? };
        Ok(())
    }

    pub fn delete(&self, keys: &[&str]) -> Result<(), SdkError> {
        if keys.is_empty() {
            return Ok(());
        }
        let input = StoreDeleteInput {
            keys: keys.iter().map(|k| k.to_string()).collect(),
        };
        unsafe { crate::host::raw::store_delete(serde_json::to_string(&input)?)? };
        Ok(())
    }

    pub fn compare_and_set(
        &self,
        key: &str,
        expected: Option<&str>,
        new: &str,
    ) -> Result<bool, SdkError> {
        self.compare_and_set_input(StoreCasInput {
            key: key.to_string(),
            expected: expected.map(str::to_string),
            new: new.to_string(),
            expected_revision: None,
        })
    }

    fn compare_and_set_input(&self, input: StoreCasInput) -> Result<bool, SdkError> {
        let result_json =
            unsafe { crate::host::raw::store_compare_and_set(serde_json::to_string(&input)?)? };
        let output: StoreCasOutput = serde_json::from_str(&result_json)?;
        Ok(output.swapped)
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) struct StorageMock {
    data: std::cell::RefCell<HashMap<String, String>>,
    /// Number of `Storage::get()` calls made so far. Note this mock's
    /// `get_one` reads `data` directly rather than calling `get` (unlike the
    /// real wasm32 impl, where `get_one` is `get(&[key])`), so it does NOT
    /// bump this counter - only `get()` itself does. That asymmetry is
    /// exactly the point: it lets a plugin-side test assert that a batch of
    /// lookups issued exactly one real `get()` (one extism host-fn crossing
    /// on the wasm32 side) rather than one `get_one()` per key, as
    /// `host.db.queries()` does for batched SQL.
    get_calls: std::cell::RefCell<usize>,
    revisions: std::cell::RefCell<HashMap<String, i64>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl StorageMock {
    pub fn new() -> Self {
        Self {
            data: std::cell::RefCell::new(HashMap::new()),
            get_calls: std::cell::RefCell::new(0),
            revisions: std::cell::RefCell::new(HashMap::new()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage {
    pub fn get(&self, keys: &[&str]) -> Result<HashMap<String, String>, SdkError> {
        *self.inner.get_calls.borrow_mut() += 1;
        let data = self.inner.data.borrow();
        Ok(keys
            .iter()
            .filter_map(|k| data.get(*k).map(|v| (k.to_string(), v.clone())))
            .collect())
    }

    /// Number of `get()` calls made so far (test-only instrumentation - see
    /// `StorageMock::get_calls`'s doc comment).
    pub fn get_call_count(&self) -> usize {
        *self.inner.get_calls.borrow()
    }

    pub fn get_one(&self, key: &str) -> Result<Option<String>, SdkError> {
        Ok(self.inner.data.borrow().get(key).cloned())
    }

    pub fn set(&self, entries: &[(&str, &str)]) -> Result<(), SdkError> {
        let mut data = self.inner.data.borrow_mut();
        for (k, v) in entries {
            data.insert(k.to_string(), v.to_string());
            *self
                .inner
                .revisions
                .borrow_mut()
                .entry(k.to_string())
                .or_default() += 1;
        }
        Ok(())
    }

    pub fn delete(&self, keys: &[&str]) -> Result<(), SdkError> {
        let mut data = self.inner.data.borrow_mut();
        for key in keys {
            data.remove(*key);
        }
        Ok(())
    }

    pub fn compare_and_set(
        &self,
        key: &str,
        expected: Option<&str>,
        new: &str,
    ) -> Result<bool, SdkError> {
        let mut data = self.inner.data.borrow_mut();
        let current = data.get(key).map(|s| s.as_str());
        if current == expected {
            data.insert(key.to_string(), new.to_string());
            *self
                .inner
                .revisions
                .borrow_mut()
                .entry(key.to_string())
                .or_default() += 1;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn data(&self) -> HashMap<String, String> {
        self.inner.data.borrow().clone()
    }
}

impl Storage {
    /// The JSON records stored under `keys`, as `T`, keyed by the keys that
    /// hold one. A record that does not deserialize is an error, never a
    /// silent default: it means something wrote a shape the plugin no longer
    /// reads.
    pub fn get_json<T: DeserializeOwned>(
        &self,
        keys: &[&str],
    ) -> Result<HashMap<String, T>, SdkError> {
        self.get(keys)?
            .into_iter()
            .map(|(key, raw)| {
                let value = decode_record(&key, &raw)?;
                Ok((key, value))
            })
            .collect()
    }

    /// The JSON record stored under `key`, as `T`; `None` when nothing is
    /// stored. A record that does not deserialize is an error, as for
    /// [`Self::get_json`].
    pub fn get_one_json<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, SdkError> {
        self.get_one(key)?
            .map(|raw| decode_record(key, &raw))
            .transpose()
    }

    /// A storage revision changes on every write and atomic admission, even if
    /// the value stays identical. Plugins need not encode host counters in data.
    pub fn modify<T, F>(&self, key: &str, f: F) -> Result<T, SdkError>
    where
        T: serde::Serialize + DeserializeOwned + Default,
        F: Fn(&mut T) -> Result<(), SdkError>,
    {
        for _ in 0..100 {
            let snapshot = self.snapshot(key)?;
            let mut value: T = match &snapshot {
                Some(snapshot) => serde_json::from_str(&snapshot.value)?,
                None => T::default(),
            };
            f(&mut value)?;
            let new = serde_json::to_string(&value)?;
            if self.compare_and_set_snapshot(key, snapshot.as_ref(), &new)? {
                return Ok(value);
            }
        }
        Err(SdkError::Other("CAS retry limit exceeded".into()))
    }
}

fn decode_record<T: DeserializeOwned>(key: &str, raw: &str) -> Result<T, SdkError> {
    serde_json::from_str(raw).map_err(|e| {
        SdkError::Serialization(format!("stored record {key:?} does not deserialize: {e}"))
    })
}

#[cfg(target_arch = "wasm32")]
impl Storage {
    pub fn snapshot(&self, key: &str) -> Result<Option<StorageSnapshot>, SdkError> {
        let mut found = self.get_with_revisions(&[key])?;
        let Some(value) = found.values.remove(key) else {
            return Ok(None);
        };
        let revision = found
            .versions
            .remove(key)
            .ok_or_else(|| SdkError::Other("Host did not return a storage revision".into()))?;
        Ok(Some(StorageSnapshot { value, revision }))
    }
    pub fn compare_and_set_snapshot(
        &self,
        key: &str,
        expected: Option<&StorageSnapshot>,
        new: &str,
    ) -> Result<bool, SdkError> {
        self.compare_and_set_input(StoreCasInput {
            key: key.to_string(),
            expected: expected.map(|s| s.value.clone()),
            new: new.to_string(),
            expected_revision: expected.map(|s| s.revision),
        })
    }
    /// Bounded, lexicographically ordered scan of the caller's storage namespace.
    pub fn scan(
        &self,
        prefix: &str,
        after: Option<&str>,
    ) -> Result<HashMap<String, String>, SdkError> {
        let input = StoreScanInput {
            prefix: prefix.to_string(),
            after: after.map(str::to_string),
        };
        let json = unsafe { crate::host::raw::store_scan(serde_json::to_string(&input)?)? };
        Ok(serde_json::from_str(&json)?)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Storage {
    pub fn snapshot(&self, key: &str) -> Result<Option<StorageSnapshot>, SdkError> {
        Ok(self
            .inner
            .data
            .borrow()
            .get(key)
            .map(|value| StorageSnapshot {
                value: value.clone(),
                revision: self.inner.revisions.borrow().get(key).copied().unwrap_or(0),
            }))
    }
    pub fn compare_and_set_snapshot(
        &self,
        key: &str,
        expected: Option<&StorageSnapshot>,
        new: &str,
    ) -> Result<bool, SdkError> {
        let current = self.snapshot(key)?;
        if current.as_ref().map(|s| (&s.value, s.revision))
            != expected.map(|s| (&s.value, s.revision))
        {
            return Ok(false);
        }
        self.compare_and_set(key, expected.map(|s| s.value.as_str()), new)
    }
    pub fn scan(
        &self,
        prefix: &str,
        after: Option<&str>,
    ) -> Result<HashMap<String, String>, SdkError> {
        let mut keys: Vec<_> = self
            .inner
            .data
            .borrow()
            .keys()
            .filter(|key| key.starts_with(prefix) && after.is_none_or(|after| key.as_str() > after))
            .cloned()
            .collect();
        keys.sort();
        keys.truncate(100);
        self.get(&keys.iter().map(String::as_str).collect::<Vec<_>>())
    }
}

#[cfg(test)]
mod revision_tests {
    #[test]
    fn identical_value_writes_invalidate_old_snapshots() {
        let host = crate::Host::mock();
        host.storage.set(&[("document", "opaque bytes")]).unwrap();
        let snapshot = host.storage.snapshot("document").unwrap().unwrap();
        host.storage.set(&[("document", "opaque bytes")]).unwrap();
        assert!(
            !host
                .storage
                .compare_and_set_snapshot("document", Some(&snapshot), "new")
                .unwrap()
        );
    }

    #[test]
    fn a_json_record_that_does_not_deserialize_is_an_error() {
        let host = crate::Host::mock();
        host.storage
            .set(&[("good", "[1,2]"), ("bad", "{\"not\": \"a list\"}")])
            .unwrap();
        let good: Option<Vec<i32>> = host.storage.get_one_json("good").unwrap();
        assert_eq!(good, Some(vec![1, 2]));
        assert_eq!(
            host.storage.get_one_json::<Vec<i32>>("missing").unwrap(),
            None
        );
        assert!(host.storage.get_one_json::<Vec<i32>>("bad").is_err());
        assert!(host.storage.get_json::<Vec<i32>>(&["good", "bad"]).is_err());
        let found = host
            .storage
            .get_json::<Vec<i32>>(&["good", "missing"])
            .unwrap();
        assert_eq!(found.len(), 1);
    }
}
