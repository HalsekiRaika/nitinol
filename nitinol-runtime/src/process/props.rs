mod capacity;
mod idle_timeout;
mod parts;
mod strategy;

pub use self::capacity::{MailboxCapacity, PipeCapacity, StashCapacity};
pub use self::idle_timeout::IdleTimeout;
pub use self::strategy::{RestartConfig, SupervisionStrategy};

pub(crate) use self::capacity::{resolve_mailbox, resolve_pipe, resolve_stash};
pub(crate) use self::idle_timeout::resolve_idle_timeout;
pub(crate) use self::parts::PropsParts;

use crate::ident::ProcessName;
use crate::process::driver::{DefaultDriver, Driver};
use crate::process::supervision::SupervisionConfig;
use crate::process::Process;

/// Aggregated declaration of every per-process resource the runtime needs to
/// spawn `P` — mailbox / stash / pipe capacity, the per-process driver,
/// supervision, idle timeout, and optional name.
///
/// The `D` type parameter (defaulting to [`DefaultDriver`]) holds the single
/// driver composed on top of the three built-in drivers (`MessageDriver`,
/// `PipeDriver`, `StashDriver`) at spawn time. To install a custom driver, call
/// [`Props::with_driver`]; the call transitions the type from
/// `Props<P, DefaultDriver>` to `Props<P, D2>`. Multi-driver composition is
/// done statically via the [`combine_drivers!`](crate::combine_drivers)
/// macro before passing the result to `with_driver` — there is no runtime
/// driver list.
///
/// Construct via [`Props::new`], then chain `with_*` calls. Each setter
/// consumes `self` and returns `Self` (or, for `with_driver`, `Props<P, D2>`)
/// so the whole declaration fits a single expression at the spawn call site.
pub struct Props<P: Process, D = DefaultDriver> {
    producer: Box<dyn Fn() -> P + Send + Sync>,
    supervision_strategy: SupervisionStrategy,
    idle_timeout: IdleTimeout,
    mailbox_capacity: MailboxCapacity,
    stash_capacity: StashCapacity,
    pipe_capacity: PipeCapacity,
    driver: D,
    name: Option<ProcessName>,
}

impl<P: Process> Props<P, DefaultDriver> {
    /// Creates props that build the process by calling `producer` when it is
    /// spawned and again on each restart.
    pub fn new(producer: impl Fn() -> P + Send + Sync + 'static) -> Self {
        Self {
            producer: Box::new(producer),
            supervision_strategy: SupervisionStrategy::Stop,
            idle_timeout: IdleTimeout::default(),
            mailbox_capacity: MailboxCapacity::Inherit,
            stash_capacity: StashCapacity::Inherit,
            pipe_capacity: PipeCapacity::Inherit,
            driver: DefaultDriver,
            name: None,
        }
    }
}

impl<P: Process, D> Props<P, D> {
    /// Sets what happens when the process declares a
    /// [`Failure`](crate::process::Failure).
    pub fn with_supervision_strategy(mut self, strategy: SupervisionStrategy) -> Self {
        self.supervision_strategy = strategy;
        self
    }

    /// Sets how long the process may go without a message before it stops.
    pub fn with_idle_timeout(mut self, timeout: IdleTimeout) -> Self {
        self.idle_timeout = timeout;
        self
    }

    /// Sets the capacity of the process's mailbox.
    pub fn with_mailbox_capacity(mut self, capacity: MailboxCapacity) -> Self {
        self.mailbox_capacity = capacity;
        self
    }

    /// Sets the capacity of the process's stash.
    pub fn with_stash_capacity(mut self, capacity: StashCapacity) -> Self {
        self.stash_capacity = capacity;
        self
    }

    /// Sets the capacity of the process's pipe-to-self channel.
    pub fn with_pipe_capacity(mut self, capacity: PipeCapacity) -> Self {
        self.pipe_capacity = capacity;
        self
    }

    /// Sets the name the process is registered under.
    pub fn with_name(mut self, name: ProcessName) -> Self {
        self.name = Some(name);
        self
    }

    /// Replace the per-process driver slot with `driver`, returning a
    /// `Props<P, D2>` whose `D` is the newly supplied driver's type.
    ///
    /// The slot is **single**. Calling `with_driver` twice keeps only the
    /// second driver's type — the first one is dropped. To run multiple
    /// drivers in the same process, build a single composite with
    /// [`combine_drivers!`](crate::combine_drivers) and pass it to a single
    /// `with_driver` call. The runtime then composes the user driver on top
    /// of the three built-in drivers (`MessageDriver`, `PipeDriver`,
    /// `StashDriver`) via [`Combine`](crate::process::Combine).
    ///
    /// The three built-in drivers cannot be left out, and the tree polls them
    /// before `driver`, as a strict priority: system signals, then the stash,
    /// the mailbox and `pipe_to_self`, and `driver` last (see *Precedence* on
    /// [`Driver`]). While the mailbox has messages, `driver` is not taken
    /// from. A `driver` whose `next` returns `None` does not end the process;
    /// the built-in drivers keep it alive until it is stopped.
    pub fn with_driver<D2>(self, driver: D2) -> Props<P, D2>
    where
        D2: Driver<P>,
    {
        Props {
            producer: self.producer,
            supervision_strategy: self.supervision_strategy,
            idle_timeout: self.idle_timeout,
            mailbox_capacity: self.mailbox_capacity,
            stash_capacity: self.stash_capacity,
            pipe_capacity: self.pipe_capacity,
            driver,
            name: self.name,
        }
    }
}

impl<P: Process, D: Driver<P>> Props<P, D> {
    /// Decompose into the underlying named-field parts.
    ///
    /// `pub(crate)` boundary keeps `PropsParts` an implementation detail of
    /// the spawn pipeline; users interact only through the builder methods.
    pub(crate) fn into_parts(self) -> PropsParts<P, D> {
        let initial = (self.producer)();
        let supervision = SupervisionConfig {
            producer: self.producer,
            strategy: self.supervision_strategy,
        };
        PropsParts {
            initial,
            supervision,
            idle_timeout: self.idle_timeout,
            mailbox_capacity: self.mailbox_capacity,
            stash_capacity: self.stash_capacity,
            pipe_capacity: self.pipe_capacity,
            driver: self.driver,
            name: self.name,
        }
    }
}

/// Type-position shortcut for `Props<P, ...>` with one or more drivers.
///
/// `Props![P; D1, D2, ..., Dn]` expands to
/// `Props<P, Combine<D1<P>, Combine<D2<P>, ..., D{n-1}<P>, Dn<P>>...>>`
/// — the same right-fold shape [`combine_drivers!`](crate::combine_drivers)
/// produces at the value level. With a single driver, `Props![P; D]` is
/// `Props<P, D<P>>` (no `Combine` wrapping).
///
/// - `P` may be a generic type (e.g. `MyProc<T, U>`).
/// - `D1..Dn` are driver type-constructors that take `P` as their only type
///   argument; they must be in scope as identifiers.
/// - At least one driver is required. `Props![P]` and `Props![P;]` are
///   compile errors — write the bare `Props<P>` instead.
/// - Type-position only. The macro does not construct values; build the
///   driver value with [`combine_drivers!`](crate::combine_drivers) and pass
///   it to [`Props::with_driver`].
///
/// ```compile_fail
/// # use nitinol_runtime::Props;
/// # use nitinol_runtime::process::Process;
/// # struct MyProc;
/// # impl Process for MyProc {}
/// // No drivers — must be a compile error.
/// type Bad = Props![MyProc];
/// ```
#[allow(non_snake_case)]
#[macro_export]
macro_rules! Props {
    // Internal: type-level right-fold of `Combine` for 1+ drivers.
    (@drivers $p:ty; $single:ident) => {
        $single<$p>
    };
    (@drivers $p:ty; $head:ident, $($rest:ident),+) => {
        $crate::process::Combine<$head<$p>, $crate::Props!(@drivers $p; $($rest),+)>
    };
    // Public: 1+ drivers required.
    ($p:ty; $($drivers:ident),+ $(,)?) => {
        $crate::process::Props<$p, $crate::Props!(@drivers $p; $($drivers),+)>
    };
}

#[cfg(doctest)]
mod compile_fail_fixtures {
    /// ```compile_fail
    /// # use nitinol_runtime::Props;
    /// # use nitinol_runtime::process::Process;
    /// # struct MyProc;
    /// # impl Process for MyProc {}
    /// // Empty driver list — must be a compile error.
    /// type Bad = Props![MyProc;];
    /// ```
    fn props_macro_empty_driver_list() {}
}
