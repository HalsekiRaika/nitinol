use async_trait::async_trait;

/// A resource the lifecycle releases at a fixed point of a process's
/// termination, whatever ended the process.
///
/// A process ends in this order: mailbox closed → `Stopping` → `on_stop` →
/// finalize → children stopped → unregistered → `Stopped` → `Terminated`.
/// `on_stop` is skipped on `poison()` and after a panic; finalize never is.
///
/// # Why not `Drop`
///
/// `Drop` releases what an owner holds when its ownership ends: synchronous,
/// infallible, ordered by the ownership structure. The lifecycle needs
/// something else:
///
/// - **The order is a contract.** Each step of the termination order above is
///   observable through `ProcessProxy::state()` and the watchers, so finalize
///   is one step in that sequence, and the lifecycle decides when it happens.
///   A drop happens at the end of a scope and cannot be placed in the
///   sequence.
/// - **Some resources are shared.** The stash queues are shared by the driver
///   and the `ProcessContext`, so they have no single point at which they are
///   dropped. Only the lifecycle can choose one.
/// - **It runs after a panic.** The unwind has already run the drops, in an
///   order the lifecycle did not choose. What is left is what the lifecycle
///   kept borrowing, and it needs a fixed point at which to be released.
/// - **It can be async.** Async drop is not stable, and a library driver may
///   need to await while releasing something, such as returning a lease.
///
/// Finalize does not replace `Drop`:
///
/// | Resource | Released by |
/// |---|---|
/// | the mailbox, reply oneshots, a proxy's sender, a pipe's pending futures | `Drop`. Each has one owner, and tokio defines what dropping it means |
/// | children, watchers, the registry entry | the lifecycle, explicitly, as before |
/// | the stash queues, the reply held for an in-flight `ask` | finalize |
///
/// A resource belongs to finalize when the lifecycle must guarantee something
/// about it on every way a process can end, and its owner's drop does not
/// happen at the point the lifecycle has chosen.
#[async_trait]
pub(crate) trait Finalize {
    async fn finalize(&mut self);
}

/// The resources a lifecycle finalizes, run in reverse order of registration
/// so a resource is released before those it was built on.
#[derive(Default)]
pub(crate) struct Finalizer {
    targets: Vec<Box<dyn Finalize + Send>>,
}

impl Finalizer {
    pub(crate) fn register(&mut self, target: Box<dyn Finalize + Send>) {
        self.targets.push(target);
    }

    /// Finalizes every registered resource once. A second call does nothing.
    pub(crate) async fn finalize(&mut self) {
        let targets = std::mem::take(&mut self.targets);
        for mut target in targets.into_iter().rev() {
            target.finalize().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;

    struct Recorder {
        id: u32,
        log: Arc<Mutex<Vec<u32>>>,
    }

    #[async_trait]
    impl Finalize for Recorder {
        async fn finalize(&mut self) {
            self.log.lock().expect("recorder log lock").push(self.id);
        }
    }

    fn finalizer_recording_into(log: &Arc<Mutex<Vec<u32>>>, ids: &[u32]) -> Finalizer {
        let mut finalizer = Finalizer::default();
        for &id in ids {
            finalizer.register(Box::new(Recorder {
                id,
                log: log.clone(),
            }));
        }
        finalizer
    }

    #[tokio::test]
    async fn finalizes_each_target_once_in_reverse_order_of_registration() {
        // Given
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut finalizer = finalizer_recording_into(&log, &[1, 2, 3]);

        // When
        finalizer.finalize().await;

        // Then
        assert_eq!(*log.lock().expect("recorder log lock"), vec![3, 2, 1]);
    }

    #[tokio::test]
    async fn a_second_finalize_does_nothing() {
        // Given
        let log = Arc::new(Mutex::new(Vec::new()));
        let mut finalizer = finalizer_recording_into(&log, &[1, 2, 3]);
        finalizer.finalize().await;

        // When
        finalizer.finalize().await;

        // Then
        assert_eq!(*log.lock().expect("recorder log lock"), vec![3, 2, 1]);
    }
}
