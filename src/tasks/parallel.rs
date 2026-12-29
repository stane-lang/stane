//! Two simultaneous reads, one continuation. Neither worker receives the
//! evaluator, the owner, a mutable adapter, or permission to perform an action.
use super::{Adapter, Ask, Budget, Reply, Request, Run, Value};
use std::io::{self, Write};
use std::sync::atomic::Ordering;
use std::thread;

/// A trusted, concurrent inference binding. Enforce transport deadlines and
/// authorisation at the host. Never retry, invoke a tool or follow a reply.
/// The zero-based position is the ask's position on the selected task path
/// in declaration order, including earlier serial and delegated calls.
pub trait Reader: Sync {
    fn read(&self, position: usize, request: Request<'_>, reply: &mut dyn Write) -> io::Result<()>;
}

impl Run<'_> {
    pub(super) fn parallel(
        &self,
        pair: &[Ask; 2],
        value: Value,
        left: &mut Budget,
        adapter: &(impl Adapter + ?Sized),
    ) -> Result<Value, String> {
        let reader = adapter.reader().ok_or("ST330 missing parallel binding")?;
        let message = value.render().ok_or("ST310 agent input exceeds the value limit")?;
        left.reserve(Budget { calls: 2, input: 2 * message.len(), output: 0 })?;
        if left.output < 2 {
            return Err("ST310 task output exhausted".into());
        }
        // Partition *before* scheduling. The faster reader cannot spend its
        // sibling's allowance. Return unused bytes to the parent after joining.
        let limits = [left.output.div_ceil(2), left.output / 2];
        let expected = self.task.program.schema(&pair[0].reply);
        let position = self.position;
        let open = self.open;
        let read = |i: usize| -> Result<Vec<u8>, String> {
            let mut reply = Reply { bytes: Vec::new(), limit: limits[i], overflow: false };
            let request = Request {
                agent: &pair[i].agent,
                input: &message,
                expected: &expected,
                max_reply_bytes: limits[i],
            };
            if !open.load(Ordering::Acquire) {
                return Err("ST331 task input is unset or changing".into());
            }
            let result = reader.read(position + i, request, &mut reply);
            if reply.overflow {
                return Err("ST310 task output exhausted".into());
            }
            result.map_err(|_| "ST330 parallel read failed, outcome unresolved")?;
            Ok(reply.bytes)
        };
        (self.current)()?;
        self.unresolved.store(true, Ordering::Release);
        let results = thread::scope(|scope| {
            let start = |i| thread::Builder::new().spawn_scoped(scope, move || read(i));
            let first = start(0).map_err(|_| "ST330 could not start reader")?;
            let second = start(1);
            // Join both workers even if one fails. Never detach a reader.
            let a = first.join();
            let b = second.map_err(|_| "ST330 could not start reader")?.join();
            let fail = "ST330 parallel reader interrupted, outcome unresolved";
            Ok::<_, String>([a.map_err(|_| fail)??, b.map_err(|_| fail)??])
        });
        // The owner can withdraw while either reader is still running.
        (self.current)()?;
        let [a, b] = results?;
        self.unresolved.store(false, Ordering::Release);
        left.output -= a.len() + b.len();
        let decode = |bytes: &[u8], ask: &Ask| {
            self.task.decode(bytes, &ask.reply)
                .map_err(|_| format!("ST320 invalid reply from {}", ask.agent))
        };
        let replies = [decode(&a, &pair[0])?, decode(&b, &pair[1])?];
        Ok(Value::List(pair[0].reply.clone(), replies.into()))
    }
}
