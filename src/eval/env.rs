use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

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
    loop_facts: BTreeMap<u32, BelongingFact>,
    inherited_finals: Rc<BTreeSet<String>>,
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
    /// Monotonic revision bumped whenever top-level or global bindings change.
    env_revision: u64,
}

impl Env {
    pub fn new() -> Self {
        Self {
            globals: HashMap::new(),

            // Start with one top-level frame containing one module scope.
            frames: vec![vec![Scope::default()]],
            env_revision: 0,
        }
    }

    /// Monotonic revision of environment bindings (used to invalidate frozen snapshot caches).
    pub fn env_revision(&self) -> u64 {
        self.env_revision
    }

    pub fn bump_revision(&mut self) {
        self.env_revision = self.env_revision.wrapping_add(1);
    }

    pub fn push_frame(&mut self) {
        self.frames.push(vec![Scope::default()]);
        self.bump_revision();
    }

    pub fn push_lexical_frame(&mut self, finals: Rc<BTreeSet<String>>) {
        self.frames.push(vec![Scope {
            inherited_finals: finals,
            ..Scope::default()
        }]);
        self.bump_revision();
    }

    pub fn lexical_finals(&self) -> Rc<BTreeSet<String>> {
        let mut finals = BTreeSet::new();
        if let Some(frame) = self.frames.last() {
            for scope in frame {
                finals.extend(scope.inherited_finals.iter().cloned());
                finals.extend(
                    scope
                        .bindings
                        .iter()
                        .filter(|(_, b)| b.is_final)
                        .map(|(name, _)| name.clone()),
                );
            }
        }
        Rc::new(finals)
    }

    pub fn pop_frame(&mut self) {
        self.frames.pop();
        self.bump_revision();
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

    pub fn remember_loop_fact(&mut self, loop_id: u32, fact: BelongingFact) {
        let scope = self.frames.last_mut().unwrap().last_mut().unwrap();
        scope.loop_facts.retain(|_, f| f.revision == fact.revision);
        scope.loop_facts.insert(loop_id, fact);
    }

    pub fn facts(&self) -> impl Iterator<Item = &BelongingFact> {
        self.frames
            .last()
            .into_iter()
            .flatten()
            .rev()
            .flat_map(|scope| scope.facts.iter().chain(scope.loop_facts.values()))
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

    /// Looks up a module-root or global binding, ignoring any inner block scopes.
    pub fn get_module_or_global(&self, name: &str) -> Option<&Binding> {
        if let Some(root) = self.frames.last().and_then(|frame| frame.first()) {
            if let Some(b) = root.bindings.get(name) {
                return Some(b);
            }
        }
        self.globals.get(name)
    }

    /// Checks whether `name` is currently `final` in the active frame or globals.
    fn is_final_in_scope(&self, name: &str) -> bool {
        self.frames.last().is_some_and(|frame| {
            frame.iter().any(|scope| {
                scope.inherited_finals.contains(name)
                    || scope.bindings.get(name).is_some_and(|b| b.is_final)
            })
        }) || self.globals.get(name).is_some_and(|b| b.is_final)
    }

    pub fn check_declaration(
        &self,
        name: &str,
        in_boot_mode: bool,
        span: Option<Span>,
    ) -> Result<(), Trap> {
        if name.starts_with('_') && !in_boot_mode {
            return Err(Trap::error(
                format!("cannot define reserved underscore-prefixed identifier `{name}` outside bootstrap"),
                span,
            ));
        }
        if self.is_final_in_scope(name) {
            return Err(Trap::error(
                format!("cannot shadow `final` binding `{name}`"),
                span,
            ));
        }
        Ok(())
    }

    pub fn declare(
        &mut self,
        name: String,
        binding: Binding,
        in_boot_mode: bool,
        span: Option<Span>,
    ) -> Result<(), Trap> {
        self.check_declaration(&name, in_boot_mode, span)?;
        self.declare_internal(name, binding);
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
        self.env_revision = self.env_revision.wrapping_add(1);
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
                    self.env_revision = self.env_revision.wrapping_add(1);
                    return Ok(());
                }
            }
        }
        Err(Trap::error(format!("undefined binding `{name}`"), span))
    }

    /// Returns public bindings from the root scope of the active module.
    pub fn current_module_pub_bindings(&self) -> HashMap<String, Binding> {
        Self::public_bindings(self.frames.last().and_then(|frame| frame.first()))
    }

    pub(crate) fn bootstrap_pub_bindings(&self) -> HashMap<String, Binding> {
        Self::public_bindings(self.frames.first().and_then(|frame| frame.first()))
    }

    fn public_bindings(root: Option<&Scope>) -> HashMap<String, Binding> {
        root.into_iter()
            .flat_map(|scope| scope.bindings.iter())
            .filter(|(_, binding)| binding.is_pub)
            .map(|(name, binding)| (name.clone(), binding.clone()))
            .collect()
    }

    /// Promotes public bindings from the bottom-most scope of the current frame into `globals`.
    pub fn promote_pub_to_globals(&mut self) {
        let pubs = self.current_module_pub_bindings();
        for (k, v) in pubs {
            self.globals.insert(k, v);
        }
        self.env_revision = self.env_revision.wrapping_add(1);
    }
}
