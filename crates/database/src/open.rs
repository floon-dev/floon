//! The databases open: each opened once, with the columns of its tables
//! as last read, and opened again once its settings change.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use protocol::ColumnInfo;

use crate::{
    driver::{self, Driver},
    ssh::Tunnel,
    target::{Place, Server, Target},
};

/// A database opened, as it was set up when opened.
pub(crate) struct Opened {
    pub target: Target,
    pub driver: Arc<dyn Driver>,
    /// The SSH tunnel the driver connects through, if it is reached so.
    tunnel: Option<Tunnel>,
    /// The columns of its tables, as last read.
    columns: Mutex<HashMap<String, Arc<Vec<ColumnInfo>>>>,
}

/// The databases open, by project folder and connection.
#[derive(Default)]
pub(crate) struct Open {
    open: Mutex<HashMap<(PathBuf, String), Arc<Opened>>>,
}

impl Open {
    /// Connection `id` of the project at `root`, opened for `target`; and
    /// the one it replaces, opened for other settings, to close.
    pub fn open(
        &self,
        root: &Path,
        id: &str,
        target: Target,
    ) -> driver::Result<(Arc<Opened>, Option<Arc<Opened>>)> {
        let key = (root.to_owned(), id.to_owned());
        let mut open = self.lock();
        if let Some(opened) = open.get(&key).filter(|opened| opened.target == target) {
            return Ok((Arc::clone(opened), None));
        }
        let (driver, tunnel) = connect(&target)?;
        let opened = Arc::new(Opened { driver, tunnel, target, columns: Mutex::default() });
        let replaced = open.insert(key, Arc::clone(&opened));
        Ok((opened, replaced))
    }

    /// Connection `id` of the project at `root`, if open.
    pub fn get(&self, root: &Path, id: &str) -> Option<Arc<Opened>> {
        self.lock().get(&(root.to_owned(), id.to_owned())).cloned()
    }

    pub fn remove(&self, root: &Path, id: &str) -> Option<Arc<Opened>> {
        self.lock().remove(&(root.to_owned(), id.to_owned()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<(PathBuf, String), Arc<Opened>>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Opened {
    /// Its SSH tunnel connected, if it has one.
    pub async fn ready(&self) -> driver::Result<()> {
        if let Some(tunnel) = &self.tunnel {
            tunnel.ready().await.map_err(|err| err.message())?;
        }
        Ok(())
    }

    /// What went wrong in its SSH tunnel since `since`: it says more than
    /// what the driver saw of it, a connection closed.
    pub fn tunnel_failure(&self, since: Instant) -> Option<String> {
        self.tunnel.as_ref()?.failure_since(since)
    }

    /// The columns of `table`: as read last, or read now.
    pub async fn columns(&self, table: &str) -> driver::Result<Arc<Vec<ColumnInfo>>> {
        match self.cached_columns(table) {
            Some(columns) => Ok(columns),
            None => self.read_columns(table).await,
        }
    }

    pub fn cached_columns(&self, table: &str) -> Option<Arc<Vec<ColumnInfo>>> {
        self.columns.lock().unwrap_or_else(PoisonError::into_inner).get(table).cloned()
    }

    pub async fn read_columns(&self, table: &str) -> driver::Result<Arc<Vec<ColumnInfo>>> {
        let columns = Arc::new(self.driver.columns(table).await?);
        let mut cache = self.columns.lock().unwrap_or_else(PoisonError::into_inner);
        cache.insert(table.to_owned(), Arc::clone(&columns));
        Ok(columns)
    }

    pub fn forget_columns(&self) {
        self.columns.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Lets go of its connections, beside: closing waits for those still
    /// being made.
    pub fn close(self: Arc<Self>) {
        tokio::spawn(async move { self.driver.close().await });
    }
}

/// The driver of `target`, and the SSH tunnel it connects through if it
/// is reached through one: the driver then connects to the tunnel.
pub(crate) fn connect(target: &Target) -> driver::Result<(Arc<dyn Driver>, Option<Tunnel>)> {
    let Place::Server(server @ Server { via: Some(hop), .. }) = &target.place else {
        return Ok((driver::open(target)?, None));
    };
    let tunnel = Tunnel::open(hop.clone(), server.host.clone(), server.port)?;
    let local =
        Server { host: "127.0.0.1".into(), port: tunnel.port(), via: None, ..server.clone() };
    let driver = driver::open(&Target { kind: target.kind, place: Place::Server(local) })?;
    Ok((driver, Some(tunnel)))
}
