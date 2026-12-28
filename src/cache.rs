//! What was worked out once is kept, so that changing one setting only redoes what depends on
//! it: each step of the treatment of a track is filed under what went into it and how it was
//! set. The oldest steps make way when the room runs out.

use std::any::Any;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

/// The most the kept sound may weigh, in bytes.
const ROOM: usize = 2 << 30;

struct Kept {
    value: Arc<dyn Any + Send + Sync>,
    bytes: usize,
    used: u64,
}

#[derive(Default)]
struct Store {
    kept: HashMap<u64, Kept>,
    bytes: usize,
    clock: u64,
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Mutex::default)
}

/// One number for what a step depends on.
pub fn key(parts: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    parts.hash(&mut hasher);
    hasher.finish()
}

/// A file as it is now: another length or another date is another file.
pub fn file(path: &Path) -> u64 {
    let (length, changed) = std::fs::metadata(path)
        .map(|data| (data.len(), data.modified().ok()))
        .unwrap_or((0, None));
    key(&(path, length, changed))
}

/// How much a sound weighs, in bytes.
pub fn weight(channels: &[Vec<f32>]) -> usize {
    channels.iter().map(|channel| channel.len() * 4).sum()
}

/// What is filed under `key`, made now if it is not there. `bytes` says what it weighs.
pub fn kept<T: Any + Send + Sync>(key: u64, bytes: impl Fn(&T) -> usize, make: impl FnOnce() -> T) -> Arc<T> {
    if let Ok(mut store) = store().lock() {
        store.clock += 1;
        let clock = store.clock;
        if let Some(kept) = store.kept.get_mut(&key) {
            if let Ok(value) = kept.value.clone().downcast::<T>() {
                kept.used = clock;
                return value;
            }
        }
    }
    let value = Arc::new(make());
    let weight = bytes(&value);
    if let Ok(mut store) = store().lock() {
        store.clock += 1;
        let clock = store.clock;
        let kept = Kept {
            value: value.clone(),
            bytes: weight,
            used: clock,
        };
        if let Some(old) = store.kept.insert(key, kept) {
            store.bytes -= old.bytes;
        }
        store.bytes += weight;
        // The steps used longest ago go first; the one just made stays.
        while store.bytes > ROOM && store.kept.len() > 1 {
            let Some(oldest) = store.kept.iter().min_by_key(|(_, kept)| kept.used).map(|(key, _)| *key) else {
                break;
            };
            if let Some(gone) = store.kept.remove(&oldest) {
                store.bytes -= gone.bytes;
            }
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_step_is_made_once_and_another_setting_is_another_step() {
        let made = AtomicUsize::new(0);
        let make = |setting: f64| {
            *kept(
                key(&("a test of the cache", setting.to_bits())),
                |_| 8,
                || {
                    made.fetch_add(1, Ordering::Relaxed);
                    setting * 2.0
                },
            )
        };
        assert_eq!(make(1.5), 3.0);
        assert_eq!(make(1.5), 3.0);
        assert_eq!(made.load(Ordering::Relaxed), 1);
        assert_eq!(make(2.0), 4.0);
        assert_eq!(made.load(Ordering::Relaxed), 2);
    }
}
