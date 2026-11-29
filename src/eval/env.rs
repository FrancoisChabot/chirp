use std::collections::HashMap;

use crate::diag::{Span, Trap};
use crate::model::Value;

/// A single lexical or global binding holding a value and its constraint.
#[derive(Debug, Clone)]
pub struct Binding {
    pub value: Value,
    pub constraint: Value,
    pub is_mut: bool,
    pub is_final: bool,
    pub is_pub: bool,
}

#[derive(Debug, Clone)]
pub struct BelongingFact {
    pub candidate: Value,
    pub set: Value,
    pub revision: (usize, usize, usize, bool),
    pub stable: bool,
}

#[derive(Debug, Default, Clone)]
struct Scope {
    bindings: HashMap<String, Binding>,
    facts: Vec<BelongingFact>,
}

/// Lexical scope stack with isolated invocation frames.
///
/// Each invocation frame has its own block scope stack so outer `mut` bindings
/// cannot be aliased or mutated across calls.
#[derive(Debug, Default, Clone)]
pub struct Env {
    /// Global public bindings promoted from bootstrap.
    pub globals: HashMap<String, Binding>,
    /// Stack of invocation frames; each frame is a stack of lexical block scopes.
    frames: Vec<Vec<Scope>>,
}

impl Env {
    pub fn new() -> Self {
        Self {
            globals: HashMap::new(),
            // Start with one top-level frame containing one module scope.
            frames: vec![vec![Scope::default()]],
        }
    }

    pub fn push_frame(&mut self) {
        self.frames.push(vec![Scope::default()]);
    }

    pub fn pop_frame(&mut self) {
        self.frames.pop();
    }

    pub fn push_block(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            frame.push(Scope::default());
        }
    }

    pub fn pop_block(&mut self) {
        if let Some(frame) = self.frames.last_mut() {
            frame.pop();
        }
    }

    pub fn remember(&mut self, fact: BelongingFact) {
        let scope = self.frames.last_mut().unwrap().last_mut().unwrap();
        scope.facts.retain(|f| f.revision == fact.revision);
        if !scope.facts.iter().any(|f| {
            (f.stable || !fact.stable)
                && crate::model::same(&f.candidate, &fact.candidate)
                && crate::model::same(&f.set, &fact.set)
        }) {
            scope.facts.push(fact);
        }
    }

    pub fn facts(&self) -> impl Iterator<Item = &BelongingFact> {
        self.frames
            .last()
            .into_iter()
            .flatten()
            .rev()
            .flat_map(|scope| &scope.facts)
    }

    pub fn get(&self, name: &str) -> Option<&Binding> {
        if let Some(frame) = self.frames.last() {
            for scope in frame.iter().rev() {
                if let Some(b) = scope.bindings.get(name) {
                    return Some(b);
                }
            }
        }
        self.globals.get(name)
    }

    /// Checks whether `name` is currently `final` in the active frame or globals.
    pub fn is_final_in_scope(&self, name: &str) -> bool {
        if let Some(frame) = self.frames.last() {
            for scope in frame.iter().rev() {
                if let Some(b) = scope.bindings.get(name) {
                    if b.is_final {
                        return true;
                    }
                }
            }
        }
        self.globals.get(name).is_some_and(|b| b.is_final)
    }

    pub fn declare(
        &mut self,
        name: String,
        binding: Binding,
        in_boot_mode: bool,
        span: Option<Span>,
    ) -> Result<(), Trap> {
        if name.starts_with('_') && !in_boot_mode {
            return Err(Trap::error(
                format!("cannot define reserved underscore-prefixed identifier `{name}` outside bootstrap"),
                span,
            ));
        }
        if self.is_final_in_scope(&name) {
            return Err(Trap::error(
                format!("cannot shadow `final` binding `{name}`"),
                span,
            ));
        }
        let frame = self
            .frames
            .last_mut()
            .expect("Env always has an active frame");
        let scope = frame.last_mut().expect("frame always has a block scope");
        scope.bindings.insert(name, binding);
        Ok(())
    }

    /// Declares a binding directly in the current scope without the underscore check (for internal boot setup).
    pub fn declare_internal(&mut self, name: String, binding: Binding) {
        let frame = self
            .frames
            .last_mut()
            .expect("Env always has an active frame");
        let scope = frame.last_mut().expect("frame always has a block scope");
        scope.bindings.insert(name, binding);
    }

    /// Looks up a mutable binding in the current frame for reassignment and returns its current constraint.
    pub fn find_mut_constraint(&self, name: &str, span: Option<Span>) -> Result<Value, Trap> {
        if let Some(frame) = self.frames.last() {
            for scope in frame.iter().rev() {
                if let Some(b) = scope.bindings.get(name) {
                    if !b.is_mut {
                        return Err(Trap::error(
                            format!("cannot reassign immutable binding `{name}`"),
                            span,
                        ));
                    }
                    return Ok(b.constraint.clone());
                }
            }
        }
        if self.globals.contains_key(name) {
            return Err(Trap::error(
                format!("cannot reassign global binding `{name}`"),
                span,
            ));
        }
        Err(Trap::error(format!("undefined binding `{name}`"), span))
    }

    pub fn update_mut_value(
        &mut self,
        name: &str,
        new_value: Value,
        span: Option<Span>,
    ) -> Result<(), Trap> {
        if let Some(frame) = self.frames.last_mut() {
            for scope in frame.iter_mut().rev() {
                if let Some(b) = scope.bindings.get_mut(name) {
                    if !b.is_mut {
                        return Err(Trap::error(
                            format!("cannot reassign immutable binding `{name}`"),
                            span,
                        ));
                    }
                    b.value = new_value;
                    return Ok(());
                }
            }
        }
        Err(Trap::error(format!("undefined binding `{name}`"), span))
    }

    /// Returns all public bindings from the bottom-most scope of the current frame.
    pub fn current_module_pub_bindings(&self) -> HashMap<String, Binding> {
        let mut out = HashMap::new();
        if let Some(frame) = self.frames.last() {
            if let Some(root) = frame.first() {
                for (k, v) in &root.bindings {
                    if v.is_pub {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        out
    }

    /// Promotes public bindings from the bottom-most scope of the current frame into `globals`.
    pub fn promote_pub_to_globals(&mut self) {
        let pubs = self.current_module_pub_bindings();
        for (k, v) in pubs {
            self.globals.insert(k, v);
        }
    }
}
