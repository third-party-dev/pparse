//! Running a parser whose node state stays in the plugin (spec/step-contract.md, "Live state").

use crate::pool::{POp, PReq, PStatus, PV, Plan, Pool};
use crate::sessions::Sessions;
use alloc::vec::Vec;
use pparse_cbor::Value;
use pparse_msg::{ErrorCode, Input, Output, Span, Status, StepError};

/// What a node's parser keeps between steps.
pub trait State: Sized {
    /// The state from its Value; null is a node that has not run.
    fn decode(v: &Value, span: Span) -> Option<Self>;
    /// The state as a Value, for a node that is saved.
    fn encode(&self, pool: &mut Pool) -> PV;
}

/// How a step ended.
pub enum Flow {
    Again,
    /// The step's ops are kept, so what was read is reported before what is asked.
    Wait(Vec<PReq>),
    Done(u64),
    Fail(ErrorCode, &'static str),
}

/// The output being planned.
pub struct Cx<'p> {
    pub pool: &'p mut Pool,
    pub ops: Vec<POp>,
}

/// The states of a plugin's running nodes, and the pool its outputs are made in.
pub struct Live<S> {
    pool: Pool,
    sessions: Sessions<S>,
}

impl<S> Default for Live<S> {
    fn default() -> Self {
        Live { pool: Pool::default(), sessions: Sessions::default() }
    }
}

impl<S: State> Live<S> {
    /// One step: find the node's state, `run` it, keep the state unless the node ended. A step that
    /// only saves the state does not run.
    pub fn step<'a>(&'a mut self, input: &Input, run: impl FnOnce(&mut Cx, &mut S) -> Flow) -> Output<'a> {
        self.pool.clear();
        let st = if input.live { self.sessions.take(input) } else { S::decode(&input.state, input.span) };
        let Some(mut st) = st else {
            let status = Status::Failed(StepError { code: ErrorCode::Internal, message: "unknown state" });
            return Output { live: false, state: Value::Null, ops: Vec::new(), requests: Vec::new(), status };
        };
        let plan = if input.save {
            Plan { state: Some(st.encode(&mut self.pool)), ops: Vec::new(), requests: Vec::new(), status: PStatus::Again }
        } else {
            let mut cx = Cx { pool: &mut self.pool, ops: Vec::new() };
            let flow = run(&mut cx, &mut st);
            let ops = cx.ops;
            let (requests, status) = match flow {
                Flow::Again => (Vec::new(), PStatus::Again),
                Flow::Wait(r) => (r, PStatus::Wait),
                Flow::Done(n) => (Vec::new(), PStatus::Done(n)),
                Flow::Fail(c, m) => (Vec::new(), PStatus::Failed(c, m)),
            };
            let ended = matches!(status, PStatus::Done(_) | PStatus::Failed(..));
            if !ended {
                self.sessions.put(input, st);
            }
            Plan { state: ended.then_some(PV::Null), ops, requests, status }
        };
        plan.build(&self.pool)
    }
}
