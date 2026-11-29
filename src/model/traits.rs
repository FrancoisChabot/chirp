use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::model::nature::{Nature, StructDef};
use crate::model::same::{same_nature, SameKey};
use crate::model::value::{StructValue, Trait, Value};

/// Monotonic trait registry for staging and execution (`02_exec_model.md`).
#[derive(Debug, Default, Clone)]
pub struct TraitRegistry {
    sealed_traits: HashSet<SameKey>,
    frozen: bool,
    interfaces: HashMap<(SameKey, SameKey), Rc<StructDef>>,
    in_progress: Vec<(Rc<Trait>, Nature)>,
    implementations: HashMap<(SameKey, SameKey), Rc<StructValue>>,
    excluded: HashSet<(SameKey, SameKey)>,

    // Protocol hooks registered during bootstrap.
    pub set_trait: Option<Rc<Trait>>,
    pub callable_trait: Option<Rc<Trait>>,
    pub orderable_trait: Option<Rc<Trait>>,
    pub enumerable_trait: Option<Rc<Trait>>,
    pub cursor_trait: Option<Rc<Trait>>,
    pub add_trait: Option<Rc<Trait>>,
    pub sub_trait: Option<Rc<Trait>>,
    pub mul_trait: Option<Rc<Trait>>,
    pub div_trait: Option<Rc<Trait>>,
    pub rem_trait: Option<Rc<Trait>>,
    pub neg_trait: Option<Rc<Trait>>,
    pub dereferenceable_trait: Option<Rc<Trait>>,
    pub indexable_trait: Option<Rc<Trait>>,
}

impl TraitRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The registry grows monotonically during staging.
    pub fn revision(&self) -> (usize, usize, usize, bool) {
        (
            self.implementations.len(),
            self.excluded.len(),
            self.sealed_traits.len(),
            self.frozen,
        )
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen
    }

    pub fn is_trait_sealed(&self, t: &Rc<Trait>) -> bool {
        self.frozen
            || self
                .sealed_traits
                .contains(&SameKey(Value::Trait(t.clone())))
    }

    pub fn seal_trait(&mut self, t: &Rc<Trait>) {
        self.sealed_traits.insert(SameKey(Value::Trait(t.clone())));
    }

    pub fn freeze(&mut self) {
        self.frozen = true;
    }

    pub fn pair_key(t: &Rc<Trait>, n: &Nature) -> (SameKey, SameKey) {
        (
            SameKey(Value::Trait(t.clone())),
            SameKey(Value::Nature(n.clone())),
        )
    }

    pub fn get_interface(&self, t: &Rc<Trait>, n: &Nature) -> Option<Rc<StructDef>> {
        self.interfaces.get(&Self::pair_key(t, n)).cloned()
    }

    pub fn cache_interface(&mut self, t: &Rc<Trait>, n: &Nature, def: Rc<StructDef>) {
        self.interfaces.insert(Self::pair_key(t, n), def);
    }

    pub fn is_resolving(&self, t: &Rc<Trait>, n: &Nature) -> bool {
        self.in_progress
            .iter()
            .any(|(pt, pn)| crate::model::same::same_trait(pt, t) && same_nature(pn, n))
    }

    pub fn push_resolving(&mut self, t: Rc<Trait>, n: Nature) {
        self.in_progress.push((t, n));
    }

    pub fn pop_resolving(&mut self) {
        self.in_progress.pop();
    }

    pub fn get_implementation(&self, t: &Rc<Trait>, n: &Nature) -> Option<Rc<StructValue>> {
        self.implementations.get(&Self::pair_key(t, n)).cloned()
    }

    pub fn implements(&self, t: &Rc<Trait>, n: &Nature) -> bool {
        self.implementations.contains_key(&Self::pair_key(t, n))
    }

    pub fn insert_implementation(&mut self, t: &Rc<Trait>, n: &Nature, impl_val: Rc<StructValue>) {
        self.implementations.insert(Self::pair_key(t, n), impl_val);
    }

    pub fn is_excluded(&self, t: &Rc<Trait>, n: &Nature) -> bool {
        self.excluded.contains(&Self::pair_key(t, n))
    }

    pub fn exclude_pair(&mut self, t: &Rc<Trait>, n: &Nature) {
        self.excluded.insert(Self::pair_key(t, n));
    }

    /// Returns true if the absence of an implementation for `(t, n)` is permanent
    /// (either `t` is sealed/frozen or `(t, n)` is explicitly excluded).
    pub fn is_pair_absence_permanent(&self, t: &Rc<Trait>, n: &Nature) -> bool {
        self.is_trait_sealed(t) || self.is_excluded(t, n)
    }

    /// Returns all natures currently implementing `t` (meaningful when `t` is sealed).
    pub fn implementing_natures(&self, t: &Rc<Trait>) -> Vec<Nature> {
        let tk = SameKey(Value::Trait(t.clone()));
        self.implementations
            .keys()
            .filter_map(|(k_trait, k_nat)| {
                if *k_trait == tk {
                    if let Value::Nature(n) = &k_nat.0 {
                        return Some(n.clone());
                    }
                }
                None
            })
            .collect()
    }
}

/// Frozen snapshot of a staged environment, serving as the clean input boundary for Static Chirp.
#[derive(Debug, Clone)]
pub struct FrozenWorld {
    pub registry: TraitRegistry,
    pub globals: HashMap<String, Value>,
}
