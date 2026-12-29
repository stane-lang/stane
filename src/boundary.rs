//! Broker for test referrals and payload-bound workflows. The host supplies the
//! authenticated principal, protected directories, exact tool payload and adapter.
//! See BOUNDARY.md for the trust assumptions and intentional limitations.

use crate::policy::{self, Access, Policy};
use crate::MAX_SOURCE_BYTES;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;

pub const MAX_REQUEST: usize = 128;
const MAX_TOOL_REQUEST: usize = 256;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Reason {
    InvalidRequest,
    WrongDestination,
    PolicyUnavailable,
    WorkflowMismatch,
    PolicyDenied,
    MissingApproval,
    ApprovalMismatch,
    MissingEvidence,
    EvidenceMismatch,
    JournalUnavailable,
    AlreadyUsed,
    Busy,
    Pending,
    LockUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Outcome {
    Denied(Reason),
    Created,
    /// A dispatch was admitted but the outcome could not be durably confirmed.
    Unknown,
}

struct Request<'a> {
    wire: &'a str,
    operation: &'a str,
    destination: &'a str,
    reference: &'a str,
    category: &'a str,
}

fn valid_atom(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Held by trusted host code for the entire read. It confers no data access by itself.
#[must_use = "dropping the guard ends the shared borrow"]
pub struct ReadGuard {
    lock: File,
}

impl Drop for ReadGuard {
    fn drop(&mut self) {
        // A concurrent process launch can briefly duplicate this descriptor.
        // End our loan now, without waiting for the last duplicate to close.
        // If unlock fails, closing the file remains the fallback.
        let _ = self.lock.unlock();
    }
}

// A child process starting on another thread can briefly keep a copy of a
// descriptor. Reproduce that lifetime without depending on scheduler timing.
#[cfg(all(test, target_os = "linux"))]
#[test]
fn the_last_read_guard_releases_a_loan_even_with_a_duplicate_descriptor() {
    let path = std::env::temp_dir().join(format!("stane-guard-{}.lock", std::process::id()));
    let reader = File::create_new(&path).unwrap();
    let writer = OpenOptions::new().read(true).write(true).open(&path).unwrap();
    fs::remove_file(&path).unwrap();
    reader.lock_shared().unwrap();
    let duplicate = reader.try_clone().unwrap();
    let guard = ReadGuard { lock: reader };
    assert!(matches!(writer.try_lock(), Err(fs::TryLockError::WouldBlock)));
    drop(guard);
    writer.try_lock().unwrap();
    drop(duplicate);
}

fn parse(bytes: &[u8], limit: usize) -> Result<Request<'_>, Reason> {
    use Reason::InvalidRequest;
    if bytes.len() > limit {
        return Err(InvalidRequest);
    }
    let wire = std::str::from_utf8(bytes).map_err(|_| InvalidRequest)?;
    let mut fields = wire.split(' ');
    let (Some(operation), Some(destination), Some(reference), Some(category), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(InvalidRequest);
    };
    if ![operation, destination, reference, category].into_iter().all(valid_atom) {
        return Err(InvalidRequest);
    }
    Ok(Request { wire, operation, destination, reference, category })
}

impl Policy {
    fn screen(&self, principal: &str, request: &Request<'_>) -> Result<(), Reason> {
        if self.write != Access::Exclusive {
            return Err(Reason::PolicyDenied);
        }
        if !self.matches_reference(request.reference) {
            return Err(Reason::InvalidRequest);
        }
        if !self.permits("destination", request.destination) {
            return Err(Reason::WrongDestination);
        }
        if !self.permits("operation", request.operation)
            || !self.permits("category", request.category)
        {
            return Err(Reason::PolicyDenied);
        }
        if !self.permits("principal", principal) {
            return Err(Reason::ApprovalMismatch);
        }
        Ok(())
    }

    /// Offline preview. Inputs are hypothetical and cannot authorise a real operation.
    pub fn preview(&self, principal: &str, request: &[u8], review: &str) -> Result<(), Reason> {
        let request = parse(request, MAX_REQUEST)?;
        self.screen(principal, &request)?;
        if !self.evidence_matches(review, request.category) {
            return Err(Reason::EvidenceMismatch);
        }
        Ok(())
    }
}

fn bounded_text(path: PathBuf, limit: usize) -> io::Result<String> {
    let mut value = String::new();
    File::open(path)?.take((limit + 1) as u64).read_to_string(&mut value)?;
    if value.len() > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "oversize control"));
    }
    Ok(value)
}

/// One protected state directory per deployment. Never recreate it on broker restart.
pub struct Broker {
    controls: PathBuf,
    state: PathBuf,
    scope: Option<WorkflowScope>,
}

struct WorkflowScope {
    workflow: String,
    policy: String,
    payload: Option<String>,
}

/// A distinct format prevents a workflow grant from authorising a direct submission.
pub(crate) fn workflow_grant(
    revision: u32, principal: &str, wire: &str, policy: &str, workflow: &str,
) -> String {
    format!("workflow-v1 {revision} {principal} {wire}\n{}\n{policy}{workflow}", policy.len())
}

/// Every variable field has a UTF-8 byte length. Newlines and other separators
/// inside structured data cannot change the boundaries between approved fields.
pub(crate) fn tool_grant(
    revision: u32,
    principal: &str,
    wire: &str,
    policy: &str,
    workflow: &str,
    payload: &str,
) -> String {
    format!(
        "tool-v1 {revision} {} {} {} {} {}\n{principal}{wire}{policy}{workflow}{payload}",
        principal.len(),
        wire.len(),
        policy.len(),
        workflow.len(),
        payload.len(),
    )
}

impl Broker {
    pub fn new(controls: PathBuf, state: PathBuf) -> Self {
        Self { controls, state, scope: None }
    }

    /// Pin a trusted deployment before any agent sees the input. The client
    /// supplies neither a policy path nor a tool endpoint.
    pub(crate) fn for_workflow(
        mut self, source: &str, policy_name: &str, id: &str, caller: &str,
    ) -> Result<Self, Reason> {
        let (plan, policy) = self.policy()?;
        if plan.name != policy_name || !plan.permits("principal", caller) {
            return Err(Reason::PolicyDenied);
        }
        if !plan.matches_reference(id) {
            return Err(Reason::InvalidRequest);
        }
        self.scope = Some(WorkflowScope {
            workflow: source.to_owned(),
            policy,
            payload: None,
        });
        self.revalidate()?;
        Ok(self)
    }

    /// Bind once after for_workflow. The trusted adapter must dispatch these
    /// exact bytes, without rebuilding the payload from mutable inputs.
    pub(crate) fn with_payload(mut self, payload: &str) -> Result<Self, Reason> {
        let scope = self.scope.as_mut().ok_or(Reason::WorkflowMismatch)?;
        if scope.payload.is_some() {
            return Err(Reason::WorkflowMismatch);
        }
        if payload.len() > MAX_SOURCE_BYTES {
            return Err(Reason::InvalidRequest);
        }
        scope.payload = Some(payload.to_owned());
        Ok(self)
    }

    fn has_payload(&self) -> bool {
        self.scope.as_ref().is_some_and(|scope| scope.payload.is_some())
    }

    fn check_scope(&self, policy: &str) -> Result<(), Reason> {
        if let Some(scope) = &self.scope {
            let approved = bounded_text(self.controls.join("workflow.stane"), MAX_SOURCE_BYTES)
                .map_err(|_| Reason::WorkflowMismatch)?;
            if approved != scope.workflow || policy != scope.policy {
                return Err(Reason::WorkflowMismatch);
            }
        }
        Ok(())
    }

    pub(crate) fn revalidate(&self) -> Result<(), Reason> {
        let (_, policy) = self.policy()?;
        self.check_scope(&policy)
    }

    fn policy(&self) -> Result<(Policy, String), Reason> {
        let source = bounded_text(self.controls.join("policy.stane"), MAX_SOURCE_BYTES)
            .map_err(|_| Reason::PolicyUnavailable)?;
        let plan = policy::compile(source.as_bytes()).map_err(|_| Reason::PolicyUnavailable)?;
        Ok((plan, source))
    }

    // Call only after matching the active policy's filesystem-safe reference pattern.
    fn lock(&self, id: &str, exclusive: bool) -> Result<File, Reason> {
        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.state.join(format!("{id}.lock")))
            .map_err(|_| Reason::LockUnavailable)?;
        let acquired = if exclusive {
            handle.try_lock()
        } else {
            handle.try_lock_shared()
        };
        acquired.map_err(|error| match error {
            fs::TryLockError::WouldBlock => Reason::Busy,
            fs::TryLockError::Error(_) => Reason::LockUnavailable,
        })?;
        Ok(handle)
    }

    /// Coordinate an already-authorised read. Never remove or replace live lock files.
    pub fn borrow_for_read(&self, id: &str) -> Result<ReadGuard, Reason> {
        let (plan, source) = self.policy()?;
        if !plan.matches_reference(id) {
            return Err(Reason::InvalidRequest);
        }
        let exclusive = match plan.read {
            Access::Shared => false,
            Access::Exclusive => true,
            Access::Deny => return Err(Reason::PolicyDenied),
        };
        let guard = ReadGuard { lock: self.lock(id, exclusive)? };
        if self.policy()?.1 != source {
            return Err(Reason::PolicyDenied);
        }
        let exists = |suffix: &str| {
            self.state.join(format!("{id}.{suffix}"))
                .try_exists()
                .map_err(|_| Reason::JournalUnavailable)
        };
        if exists("intent")? && !exists("confirmed")? {
            return Err(Reason::Pending);
        }
        Ok(guard)
    }

    fn check(&self, principal: &str, request: &Request<'_>) -> Result<String, Reason> {
        use Reason::*;
        let (plan, source) = self.policy()?;
        self.check_scope(&source)?;
        plan.screen(principal, request)?;

        // The tool format can contain three bounded texts plus the request and header.
        let grant_limit = if self.has_payload() {
            3 * MAX_SOURCE_BYTES + 512
        } else {
            2 * MAX_SOURCE_BYTES + 512
        };
        let id = request.reference;
        let grant = bounded_text(self.controls.join(format!("{id}.grant")), grant_limit)
            .map_err(|_| MissingApproval)?;
        let expected = match &self.scope {
            Some(scope) => match scope.payload.as_deref() {
                Some(payload) => tool_grant(
                    plan.revision, principal, request.wire, &source, &scope.workflow, payload,
                ),
                None => workflow_grant(
                    plan.revision, principal, request.wire, &source, &scope.workflow,
                ),
            },
            None => format!("{} {principal} {}\n{source}", plan.revision, request.wire),
        };
        if grant != expected {
            return Err(ApprovalMismatch);
        }
        let review = bounded_text(self.controls.join(format!("{id}.review")), 64)
            .map_err(|_| MissingEvidence)?;
        if !plan.evidence_matches(&review, request.category) {
            return Err(EvidenceMismatch);
        }
        Ok(grant)
    }

    fn record(&self, line: &str) -> io::Result<()> {
        // Opening an existing journal is mandatory. A missing journal is a fault.
        let mut file = OpenOptions::new().append(true).open(self.state.join("events"))?;
        file.write_all(format!("{line}\n").as_bytes())?;
        file.sync_all()
    }

    fn reserve(&self, id: &str, grant: &str) -> Result<(), Reason> {
        use Reason::JournalUnavailable;
        // Atomic create, never check-then-create. Even a partial reservation blocks replay.
        let mut intent = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.state.join(format!("{id}.intent")))
            .map_err(|err| match err.kind() {
                io::ErrorKind::AlreadyExists => Reason::AlreadyUsed,
                _ => JournalUnavailable,
            })?;
        intent.write_all(grant.as_bytes()).map_err(|_| JournalUnavailable)?;
        intent.sync_all().map_err(|_| JournalUnavailable)?;
        #[cfg(unix)]
        File::open(&self.state)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| JournalUnavailable)?;
        Ok(())
    }

    /// A dispatch callback is trusted host code. Return Ok only on an exact acknowledgement.
    /// The client cannot choose a destination or replace the callback.
    pub fn submit(
        &self,
        principal: &str,
        request: &[u8],
        dispatch: impl FnOnce(&[u8]) -> io::Result<()>,
    ) -> Outcome {
        use Outcome::*;
        use Reason::JournalUnavailable;
        let limit = if self.has_payload() { MAX_TOOL_REQUEST } else { MAX_REQUEST };
        let action = match parse(request, limit) {
            Ok(action) => action,
            Err(reason) => return self.refuse("-", reason),
        };
        let id = action.reference;
        let grant = match self.check(principal, &action) {
            Ok(grant) => grant,
            Err(reason) => return self.refuse(id, reason),
        };
        // This file stays live through the dispatch and the acknowledgement.
        let _writer = match self.lock(id, true) {
            Ok(guard) => guard,
            Err(reason) => return self.refuse(id, reason),
        };
        if self.record(&format!("{id} CHECKED")).is_err() {
            return Denied(JournalUnavailable);
        }
        if let Err(reason) = self.reserve(id, &grant) {
            return self.refuse(id, reason);
        }

        // A changed or missing control during reservation consumes the slot and fails closed.
        match self.check(principal, &action) {
            Ok(current) if current == grant => {}
            Ok(_) => return self.refuse(id, Reason::ApprovalMismatch),
            Err(reason) => return self.refuse(id, reason),
        }
        if self.record(&format!("{id} INTENT")).is_err() {
            return Denied(JournalUnavailable);
        }
        let confirmed = dispatch(action.wire.as_bytes()).is_ok();
        let event = if confirmed { "CREATED" } else { "UNKNOWN" };
        if self.record(&format!("{id} {event}")).is_err() || !confirmed {
            return Unknown;
        }
        // Readers remain suspended if we cannot establish the completed state.
        if File::create_new(self.state.join(format!("{id}.confirmed"))).is_err() {
            return Unknown;
        }
        Created
    }

    fn refuse(&self, id: &str, reason: Reason) -> Outcome {
        if self.record(&format!("{id} DENIED {reason:?}")).is_err() {
            return Outcome::Denied(Reason::JournalUnavailable);
        }
        Outcome::Denied(reason)
    }
}
