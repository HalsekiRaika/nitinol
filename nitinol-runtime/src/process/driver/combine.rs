use futures_util::future::Either;

use crate::process::driver::{Driver, PipeHandle, ProcessWaker};
use crate::process::{Process, ProcessContext};

/// Binary composition of two [`Driver`]s into one.
///
/// `Combine<L, R>` multiplexes events from `L` and `R` into a single
/// `Driver<P>` so the lifecycle loop sees exactly one source. Each delivered
/// event is tagged via [`Either`] and dispatched back to its originating
/// child's `apply`.
///
/// Use the [`combine_drivers!`](crate::combine_drivers) macro to assemble
/// 2+ Drivers at the call site; it right-folds into nested `Combine`s
/// (`combine_drivers!(A, B, C)` → `Combine::new(A, Combine::new(B, C))`).
///
/// - `next` is a `biased` `select!`: the left child is polled first, and the
///   right one only while the left is pending. The lifecycle loop's strict
///   precedence (see *Precedence* on [`Driver`]) is built from this.
/// - `supports_idle_timeout` is the AND of both children: one child that
///   returns `false` disables the idle timer for the whole loop.
/// - `pipe_handle` returns the first non-`None` child handle, preferring the
///   left.
/// - `attach_waker` hands a clone of the waker to both children.
pub struct Combine<L, R> {
    left: L,
    right: R,
}

impl<L, R> Combine<L, R> {
    /// Combines `left` and `right` into one driver.
    pub fn new(left: L, right: R) -> Self {
        Self { left, right }
    }
}

impl<P, L, R> Driver<P> for Combine<L, R>
where
    P: Process,
    L: Driver<P>,
    R: Driver<P>,
{
    type Event = Either<L::Event, R::Event>;

    async fn next(&mut self) -> Option<Self::Event> {
        tokio::select! {
            biased;
            ev = self.left.next() => ev.map(Either::Left),
            ev = self.right.next() => ev.map(Either::Right),
        }
    }

    async fn apply(&mut self, state: &mut P, ctx: &mut ProcessContext<P>, ev: Self::Event) {
        match ev {
            Either::Left(ev) => self.left.apply(state, ctx, ev).await,
            Either::Right(ev) => self.right.apply(state, ctx, ev).await,
        }
    }

    fn supports_idle_timeout(&self) -> bool {
        self.left.supports_idle_timeout() && self.right.supports_idle_timeout()
    }

    fn pipe_handle(&self) -> Option<PipeHandle<P>> {
        self.left.pipe_handle().or_else(|| self.right.pipe_handle())
    }

    fn attach_waker(&mut self, waker: ProcessWaker) {
        self.left.attach_waker(waker.clone());
        self.right.attach_waker(waker);
    }
}

/// Build a single Driver from 1+ child Drivers.
///
/// - `combine_drivers!(A)` is identity (no wrapping).
/// - `combine_drivers!(A, B)` is `Combine::new(A, B)`.
/// - `combine_drivers!(A, B, C, ...)` right-folds:
///   `Combine::new(A, Combine::new(B, Combine::new(C, ...)))`.
///
/// The order of the arguments is the order of precedence: `A` is polled
/// before `B`, and `B` before `C`, because every [`Combine`] polls its left
/// child first. See *Precedence* on [`Driver`](crate::process::Driver) for
/// where the combined driver then sits in the process's tree.
///
/// The macro is `#[macro_export]`ed at the crate root.
#[macro_export]
macro_rules! combine_drivers {
    ($single:expr $(,)?) => {
        $single
    };
    ($head:expr, $($rest:expr),+ $(,)?) => {
        $crate::process::Combine::new(
            $head,
            $crate::combine_drivers!($($rest),+),
        )
    };
}
