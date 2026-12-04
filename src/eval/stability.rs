use std::rc::Rc;

use crate::diag::{Span, Trap};
use crate::model::Trait;

/// Stability enforcement mode for open-trait registry lookups (`02_exec_model.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StabilityMode {
    /// Persistent commitments (bindings, defaults, calls, constructions, fresh interfaces).
    /// Any observed open-trait absence traps with an **error**.
    Strict,
    /// Branch / expression belonging tests (`v ∈ S`). Open-trait absences are allowed.
    CurrentRegistry,
    /// Inline shape whole-record predicate invocation. Local bindings inside the predicate are
    /// transient, while nested calls, constructions, and fresh interface resolutions switch to `Strict`.
    TransientPredicate,
}

#[derive(Debug, Clone)]
pub struct StabilityFrame {
    pub mode: StabilityMode,
    pub open_absences: Vec<Rc<Trait>>,
}

/// Tracks open-trait absence dependencies during constraint evaluation.
#[derive(Debug, Default, Clone)]
pub struct StabilityTracker {
    stack: Vec<StabilityFrame>,
    pub absence_observations: u64,
}

impl StabilityTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn truncate(&mut self, depth: usize) {
        self.stack.truncate(depth);
    }

    pub fn mode(&self) -> StabilityMode {
        self.stack
            .last()
            .map(|f| f.mode)
            .unwrap_or(StabilityMode::CurrentRegistry)
    }

    pub fn push(&mut self, mode: StabilityMode) {
        self.stack.push(StabilityFrame {
            mode,
            open_absences: Vec::new(),
        });
    }

    pub fn pop(&mut self) -> StabilityFrame {
        self.stack.pop().unwrap_or(StabilityFrame {
            mode: StabilityMode::CurrentRegistry,
            open_absences: Vec::new(),
        })
    }

    pub fn record_open_absence(&mut self, t: &Rc<Trait>) {
        self.absence_observations += 1;
        if let Some(top) = self.stack.last_mut() {
            top.open_absences.push(t.clone());
        }
    }

    pub fn finish_strict(&mut self, span: Option<Span>) -> Result<(), Trap> {
        let frame = self.pop();
        if frame.mode == StabilityMode::Strict && !frame.open_absences.is_empty() {
            let t = &frame.open_absences[0];
            return Err(Trap::error(
                format!(
                    "constraint check depends on absent implementation of open trait@{}; seal the trait before making a persistent commitment",
                    t.factory.origin()
                ),
                span,
            ));
        }
        Ok(())
    }

    /// Merges child absences into the current top frame (used for `&&` / `∩` / isolating `||` / `∪`).
    pub fn merge_absences(&mut self, absences: Vec<Rc<Trait>>) {
        if let Some(top) = self.stack.last_mut() {
            top.open_absences.extend(absences);
        }
    }
}
