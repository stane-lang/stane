//! A parent owns one typed input. Child views can read but never edit or dispatch.
//! No reference to an agent or to a remote resource is stored here.
use super::{Adapter, Task, Value};
use std::sync::atomic::{AtomicBool, Ordering};

const CLOSED: &str = "ST331 task input is unset or changing";
const SPENT: &str = "ST332 task run already started";

/// The trusted host creates one owner per logical run. The owner cannot be cloned.
///
/// ```
/// use stane::tasks::compile;
/// let task = compile(include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/tasks/triage.stane"))).unwrap();
/// let mut parent = task.input_owner();
/// assert!(parent.borrow().is_none());
/// parent.set(br#""Check this issue""#).unwrap();
/// let child = parent.borrow().unwrap();
/// assert_eq!(child.read().unwrap(), r#""Check this issue""#);
/// parent.begin_change();
/// assert!(child.read().is_err());
/// assert!(parent.borrow().is_none());
/// ```
///
/// A host must resolve resource aliases and control the creation of new runs.
pub struct TaskInput<'task> {
    task: &'task Task,
    value: Option<Value>,
    open: AtomicBool,
    started: AtomicBool,
    cancelled: AtomicBool,
    unresolved: AtomicBool,
}

/// Only the permitted input can be read through this view. A reference cannot
/// outlive the parent or overlap an exclusive replacement of its value.
pub struct InputLoan<'a> {
    value: &'a Value,
    open: &'a AtomicBool,
}

impl Task {
    /// Begin with no input and no outstanding readers.
    pub fn input_owner(&self) -> TaskInput<'_> {
        TaskInput {
            task: self,
            value: None,
            open: AtomicBool::new(false),
            started: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            unresolved: AtomicBool::new(false),
        }
    }
}

impl TaskInput<'_> {
    /// Stop new loans immediately. Existing views also see the closed state.
    /// Opening again requires exclusive access, so an old loan cannot revive.
    pub fn begin_change(&self) {
        self.open.store(false, Ordering::Release);
    }

    /// Close all views and prevent even a replacement input from reopening
    /// this run. An adapter already executing may still do work remotely.
    pub fn cancel(&self) {
        self.begin_change();
        self.cancelled.store(true, Ordering::Release);
    }

    /// True while a call is in flight or if it ended without a confirmed
    /// reply. Reconcile with the host before authorising any independent run.
    pub fn unresolved(&self) -> bool {
        self.unresolved.load(Ordering::Acquire)
    }

    /// Validate and publish a complete replacement. Even failed validation
    /// withdraws the old value. Only the owner can obtain this mutable borrow.
    ///
    /// ```compile_fail,E0502
    /// use stane::tasks::TaskInput;
    /// fn replace_while_reading(parent: &mut TaskInput<'_>) {
    ///     let child = parent.borrow().unwrap();
    ///     parent.set(b"123").unwrap();
    ///     let _ = child.read();
    /// }
    /// ```
    pub fn set(&mut self, input: &[u8]) -> Result<(), String> {
        self.begin_change();
        self.value = None;
        if *self.cancelled.get_mut() {
            return Err(CLOSED.into());
        }
        let value = self.task.decode(input, &self.task.root.input)
            .map_err(|_| "ST300 invalid task input")?;
        self.value = Some(value);
        *self.open.get_mut() = true;
        Ok(())
    }

    /// Issue a read-only view. Every child sees the same settled version.
    pub fn borrow(&self) -> Option<InputLoan<'_>> {
        if !self.open.load(Ordering::Acquire) {
            return None;
        }
        Some(InputLoan { value: self.value.as_ref()?, open: &self.open })
    }

    /// Only the parent dispatches the typed chain. One attempt per owner, even
    /// on failure. Changing the input cannot reset a call or byte budget.
    pub fn run(&self, adapter: &mut (impl Adapter + ?Sized)) -> Result<String, String> {
        self.run_checked(adapter, || true)
    }

    /// Poll trusted host state at handoffs, on both sides of each adapter call
    /// and before publishing the result. A failed check withdraws all loans.
    /// The host must still enforce deadlines and authority at the destination.
    pub fn run_checked(
        &self,
        adapter: &mut (impl Adapter + ?Sized),
        current: impl Fn() -> bool,
    ) -> Result<String, String> {
        let loan = self.borrow().ok_or(CLOSED)?;
        if self.started.swap(true, Ordering::AcqRel) {
            return Err(SPENT.into());
        }
        let check = || {
            loan.check()?;
            if !current() {
                self.begin_change();
            }
            loan.check()
        };
        self.task.run_value(loan.value.clone(), adapter, check, &self.unresolved, &self.open)
    }
}

impl InputLoan<'_> {
    fn check(&self) -> Result<(), String> {
        if self.open.load(Ordering::Acquire) { Ok(()) } else { Err(CLOSED.into()) }
    }

    /// Render a copy for an authorised reader. Closing a loan cannot retract
    /// bytes already disclosed. Supply only the fields a child may see.
    pub fn read(&self) -> Result<String, String> {
        self.check()?;
        let text = self.value.render().ok_or("ST310 agent input exceeds the value limit")?;
        self.check()?;
        Ok(text)
    }
}
