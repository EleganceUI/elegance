//! The dependency graph and the scheduler.
//!
//! Nodes live in an arena owned by a thread-local [`Runtime`]; handles refer to them by id and
//! generation, so a stale handle never reaches a reused slot. No `RefCell` borrow is held while
//! user code runs, so user code may freely read and write reactive state.
//!
//! A node is clean, possibly stale (`Check`: a source further up changed) or `Dirty` (a direct
//! source changed). Reading a computed value brings it up to date first. Writing a signal marks
//! its observers dirty and schedules the effects among them; effects run only in a flush.

use crate::scope::ScopeInner;
use elg_core::{AppCode, AppException, report_app_exception, reporting_app_errors, throw_usage};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::rc::{Rc, Weak};

/// How many effects one flush may run before it gives up.
const MAX_EFFECT_RUNS: usize = 100_000;

/// An opaque token that effects scheduled inside a transaction carry, such as an animation.
pub type Transaction = Rc<dyn Any>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeId {
    index: u32,
    generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Clean,
    Check,
    Dirty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Signal,
    Computed,
    Effect,
}

/// What running a node's function produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    Changed,
    Unchanged,
    /// The function panicked and the node kept the panic to rethrow on reads.
    Threw,
}

type RunFn = Box<dyn FnMut() -> Outcome>;

struct Node {
    kind: Kind,
    status: Status,
    queued: bool,
    priority: bool,
    owner: Option<Weak<ScopeInner>>,
    sources: Vec<NodeId>,
    observers: Vec<NodeId>,
    transaction: Option<Transaction>,
    run: Option<RunFn>,
}

struct Slot {
    generation: u32,
    node: Option<Node>,
}

#[derive(Default)]
pub(crate) struct Runtime {
    nodes: RefCell<Vec<Slot>>,
    free: RefCell<Vec<u32>>,
    observer: Cell<Option<NodeId>>,
    hidden_observers: RefCell<Vec<Option<NodeId>>>,
    pub(crate) scope: RefCell<Option<Rc<ScopeInner>>>,
    batch_depth: Cell<u32>,
    running: Cell<u32>,
    flushing: Cell<bool>,
    priority_pending: RefCell<VecDeque<NodeId>>,
    pending: RefCell<VecDeque<NodeId>>,
    waker: RefCell<Option<Rc<dyn Fn()>>>,
    transaction: RefCell<Option<Transaction>>,
    running_animation: RefCell<Option<Transaction>>,
    flush_animation: RefCell<Option<Transaction>>,
    update_number: Cell<u64>,
}

thread_local! {
    static RUNTIME: Runtime = Runtime { update_number: Cell::new(1), ..Runtime::default() };
}

/// Runs `f` with this thread's runtime.
pub(crate) fn with_runtime<R>(f: impl FnOnce(&Runtime) -> R) -> R {
    RUNTIME.with(f)
}

/// Like [`with_runtime`], but does nothing once the thread is shutting down.
pub(crate) fn try_with_runtime(f: impl FnOnce(&Runtime)) {
    let _ = RUNTIME.try_with(f);
}

impl Runtime {
    fn with_node<R>(&self, id: NodeId, f: impl FnOnce(&mut Node) -> R) -> Option<R> {
        let mut nodes = self.nodes.borrow_mut();
        let slot = nodes.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_mut().map(f)
    }

    pub(crate) fn exists(&self, id: NodeId) -> bool {
        self.with_node(id, |_| ()).is_some()
    }

    pub(crate) fn new_node(
        &self,
        kind: Kind,
        run: Option<RunFn>,
        owner: Option<Weak<ScopeInner>>,
        priority: bool,
    ) -> NodeId {
        let node = Node {
            kind,
            status: if kind == Kind::Signal {
                Status::Clean
            } else {
                Status::Dirty
            },
            queued: false,
            priority,
            owner,
            sources: Vec::new(),
            observers: Vec::new(),
            transaction: None,
            run,
        };
        let mut nodes = self.nodes.borrow_mut();
        if let Some(index) = self.free.borrow_mut().pop() {
            let slot = &mut nodes[index as usize];
            slot.node = Some(node);
            NodeId {
                index,
                generation: slot.generation,
            }
        } else {
            nodes.push(Slot {
                generation: 0,
                node: Some(node),
            });
            NodeId {
                index: (nodes.len() - 1) as u32,
                generation: 0,
            }
        }
    }

    /// Removes a node. Nothing refers to it afterwards, it is unscheduled, and what its function
    /// captured is dropped outside every borrow.
    pub(crate) fn dispose(&self, id: NodeId) {
        let node = {
            let mut nodes = self.nodes.borrow_mut();
            let Some(slot) = nodes.get_mut(id.index as usize) else {
                return;
            };
            if slot.generation != id.generation {
                return;
            }
            let Some(node) = slot.node.take() else { return };
            slot.generation = slot.generation.wrapping_add(1);
            self.free.borrow_mut().push(id.index);
            node
        };
        for &source in &node.sources {
            self.with_node(source, |s| s.observers.retain(|o| *o != id));
        }
        for &observer in &node.observers {
            self.with_node(observer, |o| o.sources.retain(|s| *s != id));
        }
        if node.queued {
            self.priority_pending.borrow_mut().retain(|n| *n != id);
            self.pending.borrow_mut().retain(|n| *n != id);
        }
        drop(node);
    }

    fn link(&self, observer: Option<NodeId>, source: NodeId) {
        let Some(observer) = observer else { return };
        if observer == source || !self.exists(observer) || !self.exists(source) {
            return;
        }
        let new = self
            .with_node(observer, |o| {
                if o.sources.contains(&source) {
                    false
                } else {
                    o.sources.push(source);
                    true
                }
            })
            .unwrap_or(false);
        if new {
            self.with_node(source, |s| s.observers.push(observer));
        }
    }

    fn unlink_sources(&self, id: NodeId) {
        let sources = self
            .with_node(id, |n| std::mem::take(&mut n.sources))
            .unwrap_or_default();
        for source in sources {
            self.with_node(source, |s| s.observers.retain(|o| *o != id));
        }
    }

    /// Makes the running node (if any) depend on `id`, after bringing `id` up to date.
    pub(crate) fn track(&self, id: NodeId) {
        if self.with_node(id, |n| n.kind) != Some(Kind::Signal) {
            self.update(id);
        }
        self.link(self.observer.get(), id);
    }

    /// Brings a computed value up to date without making the running node depend on it.
    pub(crate) fn refresh(&self, id: NodeId) {
        if self.with_node(id, |n| n.kind) != Some(Kind::Signal) {
            self.update(id);
        }
    }

    /// Tells the observers of a signal that it changed.
    pub(crate) fn notify_changed(&self, id: NodeId) {
        let observers = self
            .with_node(id, |n| n.observers.clone())
            .unwrap_or_default();
        for observer in observers {
            self.mark(observer, Status::Dirty);
        }
    }

    fn mark(&self, id: NodeId, status: Status) {
        let mut stack = vec![(id, status)];
        while let Some((id, status)) = stack.pop() {
            let mut wake = false;
            let propagate = self.with_node(id, |node| {
                if node.status >= status {
                    return None;
                }
                let was_clean = node.status == Status::Clean;
                node.status = status;
                if node.kind == Kind::Effect {
                    if let Some(transaction) = self.transaction.borrow().clone() {
                        node.transaction = Some(transaction);
                    }
                    if !node.queued {
                        node.queued = true;
                        let mut priority = self.priority_pending.borrow_mut();
                        let mut normal = self.pending.borrow_mut();
                        wake = priority.is_empty() && normal.is_empty();
                        if node.priority {
                            priority.push_back(id)
                        } else {
                            normal.push_back(id)
                        }
                    }
                }
                was_clean.then(|| node.observers.clone())
            });
            if wake {
                let waker = self.waker.borrow().clone();
                if let Some(waker) = waker {
                    waker();
                }
            }
            if let Some(Some(observers)) = propagate {
                for observer in observers.into_iter().rev() {
                    stack.push((observer, Status::Check));
                }
            }
        }
    }

    /// Brings a node up to date. Returns false when the node is a computed value that panicked.
    pub(crate) fn update(&self, id: NodeId) -> bool {
        let Some(status) = self.with_node(id, |n| n.status) else {
            return true;
        };
        if status == Status::Check {
            let mut i = 0;
            loop {
                let source = self
                    .with_node(id, |n| {
                        if n.status == Status::Dirty {
                            None
                        } else {
                            n.sources.get(i).copied()
                        }
                    })
                    .flatten();
                let Some(source) = source else { break };
                if !self.update(source) {
                    self.with_node(id, |n| n.status = Status::Dirty);
                }
                i += 1;
            }
        }
        let mut ok = true;
        if self.with_node(id, |n| n.status) == Some(Status::Dirty) {
            ok = self.run(id);
        }
        self.with_node(id, |n| n.status = Status::Clean);
        ok
    }

    /// Runs `f` with the node as what reads, so that it depends on what `f` reads instead of on
    /// what it read before.
    pub(crate) fn run_reading<R>(&self, id: NodeId, f: impl FnOnce() -> R) -> R {
        self.unlink_sources(id);

        let previous = self.observer.replace(Some(id));

        self.running.set(self.running.get() + 1);

        let result = catch_unwind(AssertUnwindSafe(f));

        self.observer.set(previous);
        self.running.set(self.running.get() - 1);
        self.with_node(id, |n| n.status = Status::Clean);

        match result {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn run(&self, id: NodeId) -> bool {
        let Some((kind, f)) = self.with_node(id, |n| (n.kind, n.run.take())) else {
            return true;
        };
        let Some(mut f) = f else {
            throw_usage("a reactive value depends on itself");
        };
        self.unlink_sources(id);
        let previous = self.observer.replace(Some(id));
        self.running.set(self.running.get() + 1);
        let result = catch_unwind(AssertUnwindSafe(&mut f));
        self.observer.set(previous);
        self.running.set(self.running.get() - 1);
        let mut f = Some(f);
        self.with_node(id, |n| n.run = f.take());
        drop(f);
        match result {
            Err(payload) => {
                self.with_node(id, |n| n.status = Status::Clean);
                resume_unwind(payload)
            }
            Ok(outcome) => {
                if kind == Kind::Computed && outcome != Outcome::Unchanged {
                    let observers = self
                        .with_node(id, |n| n.observers.clone())
                        .unwrap_or_default();
                    for observer in observers {
                        self.with_node(observer, |o| o.status = Status::Dirty);
                    }
                }
                outcome != Outcome::Threw
            }
        }
    }

    pub(crate) fn begin_untracked(&self) {
        self.hidden_observers
            .borrow_mut()
            .push(self.observer.take());
    }

    pub(crate) fn end_untracked(&self) {
        let previous = self.hidden_observers.borrow_mut().pop().flatten();
        self.observer.set(previous);
    }

    pub(crate) fn begin_batch(&self) {
        self.batch_depth.set(self.batch_depth.get() + 1);
    }

    pub(crate) fn end_batch(&self, flush: bool) {
        self.batch_depth.set(self.batch_depth.get() - 1);
        if flush && self.batch_depth.get() == 0 {
            self.flush_effects();
        }
    }

    pub(crate) fn has_scheduled_effects(&self) -> bool {
        !self.priority_pending.borrow().is_empty() || !self.pending.borrow().is_empty()
    }

    pub(crate) fn set_waker(&self, waker: Option<Rc<dyn Fn()>>) {
        *self.waker.borrow_mut() = waker;
    }

    pub(crate) fn begin_transaction(
        &self,
        transaction: Option<Transaction>,
    ) -> Option<Transaction> {
        self.transaction.replace(transaction)
    }

    pub(crate) fn end_transaction(&self, previous: Option<Transaction>) {
        *self.transaction.borrow_mut() = previous;
    }

    pub(crate) fn current_animation(&self) -> Option<Transaction> {
        self.running_animation.borrow().clone()
    }

    pub(crate) fn take_flush_animation(&self) -> Option<Transaction> {
        self.flush_animation.borrow_mut().take()
    }

    pub(crate) fn current_update(&self) -> u64 {
        self.update_number.get()
    }

    pub(crate) fn end_update(&self) {
        self.update_number.set(self.update_number.get() + 1);
    }

    fn pop_scheduled(&self) -> Option<NodeId> {
        let priority = self.priority_pending.borrow_mut().pop_front();
        priority.or_else(|| self.pending.borrow_mut().pop_front())
    }

    fn clear_scheduled(&self) {
        for id in self
            .priority_pending
            .take()
            .into_iter()
            .chain(self.pending.take())
        {
            // Back to clean as well, or a later write would find the effect dirty already and
            // never schedule it again.
            self.with_node(id, |n| {
                n.queued = false;
                n.status = Status::Clean;
            });
        }
    }

    /// Runs the scheduled effects, priority ones first and otherwise in scheduling order, unless
    /// something forbids a flush right now (a batch, a running effect or computed value, or
    /// another flush). Effects scheduled while it runs run in the same flush.
    pub(crate) fn flush_effects(&self) {
        if self.batch_depth.get() > 0
            || self.running.get() > 0
            || self.flushing.get()
            || !self.has_scheduled_effects()
        {
            return;
        }
        struct Flushing<'a>(&'a Cell<bool>);
        impl Drop for Flushing<'_> {
            fn drop(&mut self) {
                self.0.set(false);
            }
        }
        self.flushing.set(true);
        let _flushing = Flushing(&self.flushing);
        let mut runs = 0;
        while self.has_scheduled_effects() {
            if runs >= MAX_EFFECT_RUNS {
                self.clear_scheduled();
                throw_usage(
                    "effects keep re-triggering each other; an effect probably writes state it also reads",
                );
            }
            runs += 1;
            let Some(id) = self.pop_scheduled() else {
                break;
            };
            let Some((transaction, owner)) = self.with_node(id, |n| {
                n.queued = false;
                (
                    n.transaction.take(),
                    n.owner.as_ref().and_then(Weak::upgrade),
                )
            }) else {
                continue;
            };
            if let Some(transaction) = &transaction {
                *self.flush_animation.borrow_mut() = Some(transaction.clone());
            }
            let previous_animation = self.running_animation.replace(transaction);
            let previous_scope = owner.map(|owner| self.scope.replace(Some(owner)));
            let result = catch_unwind(AssertUnwindSafe(|| self.update(id)));
            if let Some(previous) = previous_scope {
                *self.scope.borrow_mut() = previous;
            }
            *self.running_animation.borrow_mut() = previous_animation;
            if let Err(payload) = result {
                if !reporting_app_errors() {
                    resume_unwind(payload);
                }
                report_app_exception(AppException::new(payload), AppCode::Effect);
            }
        }
    }
}
