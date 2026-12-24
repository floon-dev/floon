//! The cursors kept open, by id: each reads one statement of one database,
//! as opened; a few at most, since each holds a connection.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use crate::{driver::cursor::Cursor, open::Opened};

/// Most cursors open at once.
const MAX_CURSORS: usize = 6;

/// Most cursors open of one database: each holds one of its connections,
/// and the rest are for reading tables and for changes.
pub(crate) const MAX_OF_ONE: usize = 3;

pub(crate) struct Cursors {
    open: Mutex<HashMap<u64, Kept>>,
    next: AtomicU64,
}

/// The rows of a statement being read, and whose.
struct Kept {
    /// The database it reads, as opened then.
    database: Arc<Opened>,
    sql: String,
    cursor: Arc<Cursor>,
    used: Instant,
}

impl Default for Cursors {
    fn default() -> Self {
        Self { open: Mutex::default(), next: AtomicU64::new(1) }
    }
}

impl Cursors {
    /// Cursor `id`, if it reads `sql` of `database` as opened now.
    pub fn get(&self, database: &Arc<Opened>, sql: &str, id: u64) -> Option<Arc<Cursor>> {
        let mut open = self.lock();
        let kept = open.get_mut(&id)?;
        if !Arc::ptr_eq(&kept.database, database) || kept.sql != sql {
            return None;
        }
        kept.used = Instant::now();
        Some(Arc::clone(&kept.cursor))
    }

    /// Keeps `cursor` of `sql` open, closing the one used longest ago when
    /// too many are.
    pub fn keep(&self, database: &Arc<Opened>, sql: String, cursor: Cursor) -> (u64, Arc<Cursor>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let cursor = Arc::new(cursor);
        let mut open = self.lock();
        let of_one = open.values().filter(|kept| Arc::ptr_eq(&kept.database, database)).count();
        let oldest = if of_one >= MAX_OF_ONE {
            open.iter()
                .filter(|(_, kept)| Arc::ptr_eq(&kept.database, database))
                .min_by_key(|(_, kept)| kept.used)
        } else if open.len() >= MAX_CURSORS {
            open.iter().min_by_key(|(_, kept)| kept.used)
        } else {
            None
        };
        if let Some(oldest) = oldest.map(|(id, _)| *id) {
            open.remove(&oldest);
        }
        let kept = Kept {
            database: Arc::clone(database),
            sql,
            cursor: Arc::clone(&cursor),
            used: Instant::now(),
        };
        open.insert(id, kept);
        (id, cursor)
    }

    pub fn release(&self, id: u64) {
        let released = self.lock().remove(&id);
        drop(released);
    }

    /// Closes those of `database`: they hold its connections.
    pub fn close_of(&self, database: &Arc<Opened>) {
        self.lock().retain(|_, kept| !Arc::ptr_eq(&kept.database, database));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<u64, Kept>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
