use std::collections::HashMap;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use tokio::sync::watch;

use crate::ident::{Pid, ProcessName};
use crate::process::AnyProxy;

/// Where a registered process came from, matching the [`SpawnEnv`] that
/// started it.
///
/// [`SpawnEnv`]: crate::process::spawn::SpawnEnv
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    /// Spawned through a `ProcessSystem`; no process owns its lifetime.
    TopLevel,
    /// Spawned by the process with this pid, which stops it.
    Child(Pid),
    /// Spawned by the runtime for itself, outside any hierarchy.
    Detached,
}

impl Origin {
    pub(crate) fn parent(self) -> Option<Pid> {
        match self {
            Origin::Child(parent) => Some(parent),
            Origin::TopLevel | Origin::Detached => None,
        }
    }
}

/// The registry has been closed, so the process was not registered.
#[derive(Debug)]
pub(crate) struct RegistryClosed;

#[derive(Clone)]
pub(crate) struct ProcessRegistry(Arc<RegistryInner>);

struct RegistryInner {
    // A std lock rather than tokio's: `ProcessSystem::state` reads it from a
    // synchronous fn, and no holder awaits while holding it. One lock for the
    // whole table also puts the closed check and the insert of `register`
    // under the same guard as `close`.
    table: RwLock<Table>,
    unregistered: watch::Sender<()>,
}

struct Entry {
    proxy: AnyProxy,
    origin: Origin,
}

#[derive(Default)]
struct Table {
    processes: HashMap<Pid, Entry>,
    aliases: HashMap<ProcessName, Pid>,
    closed: bool,
}

const TABLE_LOCK: &str = "no registry lock holder runs code that can panic";

impl ProcessRegistry {
    pub fn new() -> Self {
        let (unregistered, _) = watch::channel(());
        Self(Arc::new(RegistryInner {
            table: RwLock::new(Table::default()),
            unregistered,
        }))
    }

    fn read(&self) -> RwLockReadGuard<'_, Table> {
        self.0.table.read().expect(TABLE_LOCK)
    }

    fn write(&self) -> RwLockWriteGuard<'_, Table> {
        self.0.table.write().expect(TABLE_LOCK)
    }

    /// Registers `proxy` under `pid`, and under `name` when given.
    ///
    /// # Errors
    ///
    /// Returns [`RegistryClosed`] without registering anything once
    /// [`close`](Self::close) has been called.
    pub async fn register(
        &self,
        pid: Pid,
        proxy: AnyProxy,
        name: Option<&ProcessName>,
        origin: Origin,
    ) -> Result<(), RegistryClosed> {
        let mut table = self.write();
        if table.closed {
            return Err(RegistryClosed);
        }
        table.processes.insert(pid, Entry { proxy, origin });
        if let Some(name) = name {
            table.aliases.insert(name.clone(), pid);
        }
        Ok(())
    }

    pub async fn unregister(&self, pid: Pid, name: Option<&ProcessName>) {
        {
            let mut table = self.write();
            table.processes.remove(&pid);
            if let Some(name) = name {
                if table.aliases.get(name).copied() == Some(pid) {
                    table.aliases.remove(name);
                }
            }
        }
        // `send_replace` rather than `send`: the latter does nothing while no
        // receiver is subscribed, and a waiter subscribes only when it waits.
        self.0.unregistered.send_replace(());
    }

    pub async fn lookup(&self, pid: Pid) -> Option<AnyProxy> {
        self.read()
            .processes
            .get(&pid)
            .map(|entry| entry.proxy.clone())
    }

    pub async fn lookup_by_name(&self, name: &ProcessName) -> Option<AnyProxy> {
        let table = self.read();
        let pid = table.aliases.get(name)?;
        table.processes.get(pid).map(|entry| entry.proxy.clone())
    }

    /// Refuses every later [`register`](Self::register). Closing a closed
    /// registry does nothing.
    pub(crate) fn close(&self) {
        self.write().closed = true;
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.read().closed
    }

    /// The pid of every registered process.
    pub(crate) fn pids(&self) -> Vec<Pid> {
        self.read().processes.keys().copied().collect()
    }

    /// The pid of every registered process whose origin is
    /// [`Origin::TopLevel`].
    pub(crate) fn top_level_pids(&self) -> Vec<Pid> {
        self.read()
            .processes
            .iter()
            .filter(|(_, entry)| entry.origin == Origin::TopLevel)
            .map(|(pid, _)| *pid)
            .collect()
    }

    /// A receiver whose `changed` resolves after the next
    /// [`unregister`](Self::unregister).
    ///
    /// Subscribe before reading the registry, so an unregister between the
    /// read and the wait is not missed.
    pub(crate) fn subscribe_unregistered(&self) -> watch::Receiver<()> {
        self.0.unregistered.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::mpsc;

    use super::*;
    use crate::process::signal::SystemSignal;
    use crate::process::task::UserTask;
    use crate::process::watch::SharedProcessState;
    use crate::process::{Process, ProcessProxy};

    struct Idle;

    impl Process for Idle {}

    fn proxy(registry: &ProcessRegistry, pid: Pid) -> AnyProxy {
        let (user_tx, _) = mpsc::channel::<UserTask<Idle>>(1);
        let (sys_tx, _) = mpsc::channel::<SystemSignal>(1);
        ProcessProxy::<Idle> {
            pid,
            user_tx,
            sys_tx,
            dead_letter: None,
            registry: registry.clone(),
            state: SharedProcessState::new(),
        }
        .into()
    }

    async fn register(
        registry: &ProcessRegistry,
        origin: Origin,
        name: Option<&ProcessName>,
    ) -> Result<Pid, RegistryClosed> {
        let pid = Pid::next();
        registry
            .register(pid, proxy(registry, pid), name, origin)
            .await
            .map(|()| pid)
    }

    #[tokio::test]
    async fn a_closed_registry_refuses_a_register_and_records_nothing() {
        let registry = ProcessRegistry::new();
        let name = ProcessName::new("registry-closed-name");
        let open = register(&registry, Origin::TopLevel, None)
            .await
            .expect("an open registry accepts a register");

        registry.close();
        let pid = Pid::next();
        let refused = registry
            .register(pid, proxy(&registry, pid), Some(&name), Origin::TopLevel)
            .await;

        assert!(refused.is_err(), "a closed registry refuses a register");
        assert!(registry.lookup(pid).await.is_none());
        assert!(registry.lookup_by_name(&name).await.is_none());
        assert_eq!(registry.pids(), vec![open]);
    }

    #[tokio::test]
    async fn a_closed_registry_still_looks_up_and_unregisters() {
        let registry = ProcessRegistry::new();
        let name = ProcessName::new("registry-still-named");
        let pid = register(&registry, Origin::TopLevel, Some(&name))
            .await
            .expect("an open registry accepts a register");

        registry.close();
        registry.close();

        assert!(registry.is_closed(), "closing twice leaves it closed");
        assert!(registry.lookup(pid).await.is_some());
        assert!(registry.lookup_by_name(&name).await.is_some());
        registry.unregister(pid, Some(&name)).await;
        assert!(registry.lookup(pid).await.is_none());
        assert!(registry.lookup_by_name(&name).await.is_none());
        assert!(registry.pids().is_empty());
    }

    #[tokio::test]
    async fn top_level_pids_names_only_what_was_registered_as_top_level() {
        let registry = ProcessRegistry::new();
        assert!(!registry.is_closed(), "a new registry is open");
        let top = register(&registry, Origin::TopLevel, None)
            .await
            .expect("open");
        let child = register(&registry, Origin::Child(top), None)
            .await
            .expect("open");
        let detached = register(&registry, Origin::Detached, None)
            .await
            .expect("open");

        assert_eq!(registry.top_level_pids(), vec![top]);
        let mut all = registry.pids();
        all.sort_by_key(|pid| pid.to_string());
        let mut expected = vec![top, child, detached];
        expected.sort_by_key(|pid| pid.to_string());
        assert_eq!(all, expected);
    }

    #[tokio::test]
    async fn an_unregister_wakes_a_receiver_subscribed_before_it() {
        let registry = ProcessRegistry::new();
        let pid = register(&registry, Origin::Detached, None)
            .await
            .expect("open");
        let unregistered = registry.subscribe_unregistered();

        registry.unregister(pid, None).await;

        assert!(
            unregistered
                .has_changed()
                .expect("the registry holds the sender"),
            "an unregister after the subscription is seen as a change"
        );
    }

    #[test]
    fn only_a_child_names_a_parent() {
        let parent = Pid::next();

        assert_eq!(Origin::Child(parent).parent(), Some(parent));
        assert_eq!(Origin::TopLevel.parent(), None);
        assert_eq!(Origin::Detached.parent(), None);
    }
}
