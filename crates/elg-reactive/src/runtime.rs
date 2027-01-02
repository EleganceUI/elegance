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

struct Edge {
    node: NodeId,
    /// Index of the matching reverse edge in `node`'s `observers` (for `sources`) or `sources`
    /// (for `observers`), enabling O(1) swap-remove unlinking.
    back_index: usize,
}

struct Node {
    kind: Kind,
    status: Status,
    queued: bool,
    priority: bool,
    /// Set when `clear_scheduled` cleared a downstream effect while this `Computed` remained
    /// dirty/check, so the next write still propagates through it.
    repropagate: bool,
    /// Stamp of the last transactional `notify_changed` that visited this node.
    tx_stamp: u64,
    owner: Option<Weak<ScopeInner>>,
    sources: Vec<Edge>,
    observers: Vec<Edge>,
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
    mark_stack: RefCell<Vec<(NodeId, Status)>>,
    tx_stamp: Cell<u64>,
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
    fn slot_mut(nodes: &mut [Slot], id: NodeId) -> Option<&mut Node> {
        let slot = nodes.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_mut()
    }

    fn slot_ref(nodes: &[Slot], id: NodeId) -> Option<&Node> {
        let slot = nodes.get(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        slot.node.as_ref()
    }

    fn remove_observer_at(nodes: &mut [Slot], source: NodeId, idx: usize) {
        let moved = {
            let Some(src) = Self::slot_mut(nodes, source) else {
                return;
            };
            if idx >= src.observers.len() {
                return;
            }
            src.observers.swap_remove(idx);
            src.observers.get(idx).map(|e| (e.node, e.back_index))
        };
        if let Some((moved_obs, moved_src_idx)) = moved
            && let Some(obs) = Self::slot_mut(nodes, moved_obs)
            && let Some(edge) = obs.sources.get_mut(moved_src_idx)
        {
            edge.back_index = idx;
        }
    }

    fn remove_source_at(nodes: &mut [Slot], observer: NodeId, idx: usize) {
        let moved = {
            let Some(obs) = Self::slot_mut(nodes, observer) else {
                return;
            };
            if idx >= obs.sources.len() {
                return;
            }
            obs.sources.swap_remove(idx);
            obs.sources.get(idx).map(|e| (e.node, e.back_index))
        };
        if let Some((moved_src, moved_obs_idx)) = moved
            && let Some(src) = Self::slot_mut(nodes, moved_src)
            && let Some(edge) = src.observers.get_mut(moved_obs_idx)
        {
            edge.back_index = idx;
        }
    }

    fn with_node<R>(&self, id: NodeId, f: impl FnOnce(&mut Node) -> R) -> Option<R> {
        let mut nodes = self.nodes.borrow_mut();
        Self::slot_mut(&mut nodes, id).map(f)
    }

    /// Whether the node is still there.
    pub(crate) fn contains(&self, id: NodeId) -> bool {
        Self::slot_ref(&self.nodes.borrow(), id).is_some()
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
            repropagate: false,
            tx_stamp: 0,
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
            for edge in &node.sources {
                Self::remove_observer_at(&mut nodes, edge.node, edge.back_index);
            }
            for edge in &node.observers {
                Self::remove_source_at(&mut nodes, edge.node, edge.back_index);
            }
            node
        };
        drop(node);
    }

    fn link(&self, observer: Option<NodeId>, source: NodeId) {
        let Some(observer) = observer else { return };
        if observer == source {
            return;
        }
        let mut nodes = self.nodes.borrow_mut();
        if Self::slot_ref(&nodes, observer).is_none() || Self::slot_ref(&nodes, source).is_none() {
            return;
        }
        let already = Self::slot_ref(&nodes, observer)
            .is_some_and(|o| o.sources.iter().any(|e| e.node == source));
        if already {
            return;
        }
        let obs_src_idx = Self::slot_ref(&nodes, observer).map_or(0, |o| o.sources.len());
        let src_obs_idx = Self::slot_ref(&nodes, source).map_or(0, |s| s.observers.len());
        if let Some(o) = Self::slot_mut(&mut nodes, observer) {
            o.sources.push(Edge {
                node: source,
                back_index: src_obs_idx,
            });
        }
        if let Some(s) = Self::slot_mut(&mut nodes, source) {
            s.observers.push(Edge {
                node: observer,
                back_index: obs_src_idx,
            });
        }
    }

    fn unlink_sources(&self, id: NodeId) {
        let mut nodes = self.nodes.borrow_mut();
        let sources = match Self::slot_mut(&mut nodes, id) {
            Some(n) => std::mem::take(&mut n.sources),
            None => return,
        };
        for edge in sources {
            Self::remove_observer_at(&mut nodes, edge.node, edge.back_index);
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
        let transaction = self.transaction.borrow().clone();
        let tx_stamp = if transaction.is_some() {
            let next = self.tx_stamp.get().wrapping_add(1).max(1);
            self.tx_stamp.set(next);
            next
        } else {
            0
        };
        let mut wake = false;
        let mut replaced_txs: Vec<Transaction> = Vec::new();
        {
            let mut nodes = self.nodes.borrow_mut();
            let mut stack = self.mark_stack.borrow_mut();
            stack.clear();
            if let Some(node) = Self::slot_ref(&nodes, id) {
                for edge in node.observers.iter().rev() {
                    stack.push((edge.node, Status::Dirty));
                }
            }
            while let Some((curr, status)) = stack.pop() {
                let Some(node) = Self::slot_mut(&mut nodes, curr) else {
                    continue;
                };
                let status_upgraded = node.status < status;
                let was_clean = node.status == Status::Clean;
                let repropagate = node.repropagate;
                let tx_fresh = transaction.is_some() && node.tx_stamp != tx_stamp;
                if !status_upgraded && !repropagate && !tx_fresh {
                    continue;
                }
                if status_upgraded {
                    node.status = status;
                }
                if repropagate {
                    node.repropagate = false;
                }
                if tx_fresh {
                    node.tx_stamp = tx_stamp;
                }
                if node.kind == Kind::Effect {
                    if let Some(tx) = &transaction
                        && let Some(old) = node.transaction.replace(tx.clone())
                    {
                        replaced_txs.push(old);
                    }
                    if !node.queued {
                        node.queued = true;
                        let mut priority = self.priority_pending.borrow_mut();
                        let mut normal = self.pending.borrow_mut();
                        wake |= priority.is_empty() && normal.is_empty();
                        if node.priority {
                            priority.push_back(curr);
                        } else {
                            normal.push_back(curr);
                        }
                    }
                }
                if was_clean || repropagate || tx_fresh {
                    for edge in node.observers.iter().rev() {
                        stack.push((edge.node, Status::Check));
                    }
                }
            }
        }
        drop(replaced_txs);
        if wake {
            let waker = self.waker.borrow().clone();
            if let Some(waker) = waker {
                waker();
            }
        }
    }

    /// Brings a node up to date. Returns false when the node is a computed value that panicked.
    pub(crate) fn update(&self, id: NodeId) -> bool {
        let Some((status, kind, is_running)) =
            self.with_node(id, |n| (n.status, n.kind, n.run.is_none()))
        else {
            return true;
        };
        if kind != Kind::Signal && is_running {
            throw_usage("a reactive value depends on itself");
        }
        if status == Status::Check {
            let mut i = 0;
            loop {
                let source = self
                    .with_node(id, |n| {
                        if n.status == Status::Dirty {
                            None
                        } else {
                            n.sources.get(i).map(|e| e.node)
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
        match self.with_node(id, |n| n.status) {
            Some(Status::Dirty) => self.run(id),
            Some(Status::Check) => {
                self.with_node(id, |n| n.status = Status::Clean);
                true
            }
            _ => true,
        }
    }

    /// Runs `f` with the node as what reads, so that it depends on what `f` reads instead of on
    /// what it read before.
    pub(crate) fn run_reading<R>(&self, id: NodeId, f: impl FnOnce() -> R) -> R {
        self.unlink_sources(id);
        self.with_node(id, |n| n.status = Status::Clean);

        self.run_reading_also(id, f)
    }

    /// Runs `f` with the node as what reads, so that it depends on what `f` reads as well as on what it read before.
    pub(crate) fn run_reading_also<R>(&self, id: NodeId, f: impl FnOnce() -> R) -> R {
        let previous = self.observer.replace(Some(id));

        self.running.set(self.running.get() + 1);

        let result = catch_unwind(AssertUnwindSafe(f));

        self.observer.set(previous);
        self.running.set(self.running.get() - 1);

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
        // Clear `Dirty` before invoking `f` so writes made by `f` to signals it reads re-mark and
        // re-queue this node instead of being swallowed and overwritten with `Clean`.
        self.with_node(id, |n| {
            n.status = Status::Clean;
            n.repropagate = false;
        });
        let previous = self.observer.replace(Some(id));
        self.running.set(self.running.get() + 1);
        let result = catch_unwind(AssertUnwindSafe(&mut f));
        self.observer.set(previous);
        self.running.set(self.running.get() - 1);
        let mut f = Some(f);
        self.with_node(id, |n| n.run = f.take());
        drop(f);
        match result {
            Err(payload) => resume_unwind(payload),
            Ok(outcome) => {
                if kind == Kind::Computed && outcome != Outcome::Unchanged {
                    let mut wake = false;
                    {
                        let mut nodes = self.nodes.borrow_mut();
                        let obs_count = Self::slot_ref(&nodes, id).map_or(0, |n| n.observers.len());
                        for i in 0..obs_count {
                            let Some(observer) = Self::slot_ref(&nodes, id)
                                .and_then(|n| n.observers.get(i))
                                .map(|e| e.node)
                            else {
                                break;
                            };
                            if let Some(o) = Self::slot_mut(&mut nodes, observer) {
                                o.status = Status::Dirty;
                                if o.kind == Kind::Effect && !o.queued {
                                    o.queued = true;
                                    let mut priority = self.priority_pending.borrow_mut();
                                    let mut normal = self.pending.borrow_mut();
                                    wake |= priority.is_empty() && normal.is_empty();
                                    if o.priority {
                                        priority.push_back(observer);
                                    } else {
                                        normal.push_back(observer);
                                    }
                                }
                            }
                        }
                    }
                    if wake {
                        let waker = self.waker.borrow().clone();
                        if let Some(waker) = waker {
                            waker();
                        }
                    }
                }
                outcome != Outcome::Threw
            }
        }
    }

    pub(crate) fn is_tracking(&self) -> bool {
        self.observer.get().is_some()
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

    fn prune_queue(nodes: &[Slot], queue: &mut VecDeque<NodeId>) {
        while let Some(&front) = queue.front() {
            if Self::slot_ref(nodes, front).is_some_and(|n| n.queued) {
                break;
            }
            queue.pop_front();
        }
    }

    pub(crate) fn has_scheduled_effects(&self) -> bool {
        let nodes = self.nodes.borrow();
        let mut priority = self.priority_pending.borrow_mut();
        Self::prune_queue(&nodes, &mut priority);
        if !priority.is_empty() {
            return true;
        }
        let mut normal = self.pending.borrow_mut();
        Self::prune_queue(&nodes, &mut normal);
        !normal.is_empty()
    }

    pub(crate) fn set_waker(&self, waker: Option<Rc<dyn Fn()>>) {
        let _old = self.waker.replace(waker);
    }

    pub(crate) fn begin_transaction(
        &self,
        transaction: Option<Transaction>,
    ) -> Option<Transaction> {
        self.transaction.replace(transaction)
    }

    pub(crate) fn open_transaction(&self) -> Option<Transaction> {
        self.transaction.borrow().clone()
    }

    pub(crate) fn end_transaction(&self, previous: Option<Transaction>) {
        let _old = self.transaction.replace(previous);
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
        let mut nodes = self.nodes.borrow_mut();
        let mut ancestors: Vec<NodeId> = Vec::new();
        for id in self
            .priority_pending
            .take()
            .into_iter()
            .chain(self.pending.take())
        {
            // Back to clean as well, or a later write would find the effect dirty already and
            // never schedule it again. Also flag dirty/check upstream computeds to repropagate on
            // the next write so effects are never permanently detached from them.
            if let Some(n) = Self::slot_mut(&mut nodes, id) {
                n.queued = false;
                n.status = Status::Clean;
                for edge in &n.sources {
                    ancestors.push(edge.node);
                }
            }
        }
        while let Some(src) = ancestors.pop() {
            if let Some(n) = Self::slot_mut(&mut nodes, src)
                && n.kind == Kind::Computed
                && n.status != Status::Clean
                && !n.repropagate
            {
                n.repropagate = true;
                for edge in &n.sources {
                    ancestors.push(edge.node);
                }
            }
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
                    n.owner
                        .as_ref()
                        .and_then(Weak::upgrade)
                        .filter(|s| !s.is_ended()),
                )
            }) else {
                continue;
            };
            if let Some(transaction) = &transaction {
                let _old = self.flush_animation.replace(Some(transaction.clone()));
            }
            let previous_animation = self.running_animation.replace(transaction);
            let previous_scope = owner.map(|owner| self.scope.replace(Some(owner)));
            let result = catch_unwind(AssertUnwindSafe(|| self.update(id)));
            if let Some(previous) = previous_scope {
                let _old = self.scope.replace(previous);
            }
            let _old = self.running_animation.replace(previous_animation);
            if let Err(payload) = result {
                if !reporting_app_errors() {
                    resume_unwind(payload);
                }
                report_app_exception(AppException::new(payload), AppCode::Effect);
            }
        }
    }
}
