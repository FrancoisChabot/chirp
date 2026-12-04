use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::Span;
use crate::model::{NativeId, Value};
use crate::syntax::ast::{self, BinaryOp, UnaryOp};
use crate::syntax::OriginId;

/// Index of an SSA value within a [`Template`] or [`Instance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ValId(pub u32);

/// Index of a basic block within a [`Template`] or [`Instance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockId(pub u32);

/// Identifier for a canonically lowered, immutable [`Template`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TemplateId(pub u32);

/// Identifier for a refinable [`Instance`] materialized from a [`Template`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InstanceId(pub u32);

/// Registry semantics under which an [`Instance`] is refined and checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegistryMode {
    /// Live Dynamic Chirp staging: positive trait facts and sealed/excluded absences are
    /// permanent, while negative open-trait facts are invalidated across effectful barriers
    /// or registry revision advances.
    Open {
        revision: (usize, usize, usize, bool),
    },
    /// Snapshot-frozen Static Chirp compilation: closed-world trait facts hold permanently
    /// within the snapshot while leaving the live staging environment open.
    FrozenSnapshot {
        revision: (usize, usize, usize, bool),
    },
}

impl RegistryMode {
    pub fn is_frozen(self) -> bool {
        matches!(self, RegistryMode::FrozenSnapshot { .. })
    }
}

/// Entry-state key identifying a materialization of a [`TemplateId`].
#[derive(Debug, Clone)]
pub struct SpecializationKey {
    pub template: TemplateId,
    /// Assumed constraints for each capture slot (in `Template::capture_names` order).
    /// Concrete known captures are represented as singleton enumerated sets `{v}`.
    pub capture_constraints: Vec<Value>,
    /// Assumed constraints for each parameter slot (in `Template::param_names` order).
    pub arg_constraints: Vec<Value>,
    pub registry_mode: RegistryMode,
}

impl SpecializationKey {
    /// Structural sameness comparison using Chirp's `_same` on constraint values.
    pub fn same_as(&self, other: &Self) -> bool {
        if self.template != other.template || self.registry_mode != other.registry_mode {
            return false;
        }
        if self.capture_constraints.len() != other.capture_constraints.len()
            || self.arg_constraints.len() != other.arg_constraints.len()
        {
            return false;
        }
        self.capture_constraints
            .iter()
            .zip(&other.capture_constraints)
            .all(|(a, b)| crate::model::same(a, b))
            && self
                .arg_constraints
                .iter()
                .zip(&other.arg_constraints)
                .all(|(a, b)| crate::model::same(a, b))
    }
}

/// A block parameter (Cranelift/MLIR-style SSA phi).
#[derive(Debug, Clone)]
pub struct BlockParam {
    pub val: ValId,
    pub name: Option<String>,
    /// For loop-carried `let mut x: C` bindings, the SSA value holding the declared
    /// constraint `C`, serving as the proof-floor widening target at loop headers.
    pub declared_constraint: Option<ValId>,
}

/// A basic block in the CFG.
#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub id: BlockId,
    pub params: Vec<BlockParam>,
    pub insts: Vec<Inst>,
    pub term: Terminator,
    /// Marks a loop header block so refinement applies loop-header widening.
    pub is_loop_header: bool,
}

/// A single SSA instruction.
#[derive(Debug, Clone)]
pub struct Inst {
    pub result: Option<ValId>,
    pub span: Option<Span>,
    pub op: Op,
}

/// Explicit guard instructions representing every runtime check that can raise an **error**
/// (or **panic** for `_promise`).
#[derive(Debug, Clone)]
pub enum GuardOp {
    /// Checks `val ∈ set` (with strict registry stability when `stable_required`).
    Belongs {
        val: ValId,
        set: ValId,
        stable_required: bool,
        context: String,
    },
    /// Checks `val ∈ _Set`.
    RequireSet { val: ValId },
    /// Checks `val ∈ bool`.
    RequireBool { val: ValId },
    /// Ensures normal completion supplies a value in a value context.
    Value { val: ValId },
    /// Checks `obj` has field/member/symbol `field` (or is a trait when `allow_trait`).
    HasField {
        obj: ValId,
        field: String,
        allow_trait: bool,
    },
    /// Protocol precondition for `*val` (`_Dereferenceable.can_deref`).
    CanDeref { val: ValId },
    /// Protocol precondition for `base[index]` (`_Indexable.can_index`).
    CanIndex { base: ValId, index: ValId },
    /// Checks receiver's nature implements `trait_val`.
    TraitImpl { trait_val: ValId, receiver: ValId },
    /// Checks arithmetic domain preconditions (same/valid nature, non-zero divisor for `/` and `%`).
    ArithDomain {
        op: BinaryOp,
        left: ValId,
        right: ValId,
    },
    /// Checks ordering precondition (same nature implementing `_Orderable`).
    Orderable { left: ValId, right: ValId },
    /// Whole-record invariant check on struct construction or call admission.
    Invariant { val: ValId, predicate: ValId },
    /// Checks `base` is `_seq` and `index` is an in-bounds `int` (for indexed path assignment).
    SeqIndex { base: ValId, index: ValId },
    /// Checks `item ∈ source` and no duplicate value in `for (x ∈ source)`.
    EnumSetItem {
        source: ValId,
        item: ValId,
        loop_id: ValId,
    },
    /// `_promise(val ∈ set)`: checks belonging, panics if false, and records a scoped
    /// `BelongingFact` in `Evaluator::env`.
    PromiseBelongs { val: ValId, set: ValId },
    /// `_promise(cond)`: **panic** if `false` (and **error** if provably `false` in Static Chirp).
    /// `GuardOp::RequireBool` is emitted separately before `Promise`.
    Promise { cond: ValId },
}

impl GuardOp {
    /// Returns true if this guard can raise a Chirp **error** (as opposed to a runtime **panic**).
    /// A retained `Promise` guard whose condition is already proved `∈ bool` and not provably `false`
    /// is permitted in Static Chirp (`refinable_ir.md`).
    pub fn can_raise_error(&self) -> bool {
        !matches!(self, GuardOp::Promise { .. } | GuardOp::PromiseBelongs { .. })
    }

    pub fn kind_name(&self) -> &'static str {
        match self {
            GuardOp::Belongs { .. } => "GuardBelongs",
            GuardOp::RequireSet { .. } => "GuardRequireSet",
            GuardOp::RequireBool { .. } => "GuardRequireBool",
            GuardOp::Value { .. } => "GuardValue",
            GuardOp::HasField { .. } => "GuardHasField",
            GuardOp::CanDeref { .. } => "GuardCanDeref",
            GuardOp::CanIndex { .. } => "GuardCanIndex",
            GuardOp::TraitImpl { .. } => "GuardTraitImpl",
            GuardOp::ArithDomain { .. } => "GuardArithDomain",
            GuardOp::Orderable { .. } => "GuardOrderable",
            GuardOp::Invariant { .. } => "GuardInvariant",
            GuardOp::SeqIndex { .. } => "GuardSeqIndex",
            GuardOp::EnumSetItem { .. } => "GuardEnumSetItem",
            GuardOp::PromiseBelongs { .. } => "GuardPromiseBelongs",
            GuardOp::Promise { .. } => "GuardPromise",
        }
    }
}

/// A lowered predicate clause together with its captured SSA values.
#[derive(Debug, Clone)]
pub struct IrPredicate {
    pub clause: Rc<ast::PredicateClause>,
    pub captures: Vec<(String, ValId)>,
    pub local_finals: Vec<String>,
}

/// A lowered result constraint (fixed SSA set or dependent result clause with captures).
#[derive(Debug, Clone)]
pub enum IrResultClause {
    Fixed(ValId),
    Dependent {
        clause: Rc<ast::ResultClause>,
        captures: Vec<(String, ValId)>,
        local_finals: Vec<String>,
    },
}

/// A lowered struct slot descriptor for [`Op::MakeStruct`].
#[derive(Debug, Clone)]
pub struct IrStructSlot {
    pub name: String,
    pub is_pos: bool,
    pub constraint: ValId,
    pub default: Option<ValId>,
}

/// A lowered parameter specification for [`Op::MakeParamSpace`].
#[derive(Debug, Clone)]
pub struct IrParamSpec {
    pub name: String,
    pub is_pos: bool,
    pub constraint: Option<ValId>,
    pub default: Option<ValId>,
}

/// Core SSA instruction operations.
#[derive(Debug, Clone)]
pub enum Op {
    /// Constant Chirp value.
    Const(Value),
    /// Sentinel representing `Completion::NoValue` in SSA (used for void `if`/`match` arms).
    NoValue,
    /// Load a global or enclosing module-level binding by name.
    LoadGlobal(String),
    /// Define a top-level module binding in `Evaluator::env.globals`.
    DefineGlobal {
        name: String,
        value: ValId,
        constraint: Option<ValId>,
        is_mut: bool,
        is_final: bool,
        is_pub: bool,
    },
    /// Assign to a mutable top-level module binding in `Evaluator::env.globals`.
    StoreGlobal { name: String, value: ValId },
    /// Copy an SSA value (eliminated by copy propagation during refinement).
    Copy(ValId),
    /// Binary operation (arithmetic, comparison, set ops, belonging).
    /// Short-circuit `&&` and `||` are lowered to CFG branches.
    Binary {
        op: BinaryOp,
        left: ValId,
        right: ValId,
    },
    /// Unary operation (`!`, `-`, `~`, `@`, `*`, prefix comparison sets).
    Unary { op: UnaryOp, operand: ValId },
    /// Record/struct/enum member access (`obj.field`).
    GetField { obj: ValId, field: String },
    /// Indexing (`base[index]`).
    Index { base: ValId, index: ValId },
    /// Construct a record literal `{ k = v, ... }`.
    MakeRecord(Vec<(String, ValId)>),
    /// Functional record update `{ ...base, k = v, ... }`.
    UpdateRecord {
        base: ValId,
        overrides: Vec<(String, ValId)>,
    },
    /// Path-assignment field update (preserves `StructValue` invariants; updates `Record`).
    SetField {
        base: ValId,
        field: String,
        value: ValId,
    },
    /// Path-assignment sequence index update (returns reconstructed `_seq`).
    SetIndex {
        base: ValId,
        index: ValId,
        value: ValId,
    },
    /// Construct a sequence/tuple literal `[v1, v2, ...]`.
    MakeSeq(Vec<ValId>),
    /// Construct an enumerated set `{v1, v2, ...}`.
    MakeEnumeratedSet(Vec<ValId>),
    /// Construct a label set `.name`.
    MakeLabelSet(String),
    /// Construct an enum nature `enum { ... }`.
    MakeEnum {
        origin: OriginId,
        symbols: Vec<String>,
    },
    /// Construct a fixed-arity sequence shape `has [C1, C2, ...]`.
    MakeTupleShape(Vec<ValId>),
    /// Construct a structural shape `has { f: C, ... | pred }`.
    MakeShape {
        fields: Vec<(String, ValId)>,
        predicate: Option<IrPredicate>,
    },
    /// Construct a predicate set `{ x: D | pred }`.
    MakePredicateSet {
        var: String,
        domain: Option<ValId>,
        predicate: IrPredicate,
    },
    /// Construct a struct nature `struct { ... | pred }`.
    MakeStruct {
        origin: OriginId,
        slots: Vec<IrStructSlot>,
        predicate: Option<IrPredicate>,
    },
    /// Construct a trait `trait(Self) { ... }`.
    MakeTrait {
        def: Rc<ast::TraitDef>,
        captures: Vec<(String, ValId)>,
        local_finals: Vec<String>,
    },
    /// Construct a parameter space `(pos x: C = d, ... | pred)`.
    MakeParamSpace {
        params: Vec<IrParamSpec>,
        predicate: Option<IrPredicate>,
    },
    /// Construct a signature `P -> R` or procedure signature `fn(P)`.
    MakeSignature {
        param_space: ValId,
        result: Option<IrResultClause>,
    },
    /// Construct a mutual recursion group `mutual { ... }`.
    MakeMutual {
        def: Rc<ast::MutualDef>,
        captures: Vec<(String, ValId)>,
        local_finals: Vec<String>,
    },
    /// Construct a first-class closure backed by a lowered [`TemplateId`].
    MakeClosure {
        template: TemplateId,
        origin: OriginId,
        captures: Vec<(String, ValId)>,
        local_finals: Vec<String>,
        param_constraints: Vec<(String, Option<ValId>)>,
        param_defaults: Vec<(String, ValId)>,
        param_order: Vec<String>,
        param_predicate: Option<IrPredicate>,
        result_constraint: Option<IrResultClause>,
        body: Rc<ast::Stmt>,
    },
    /// General dynamic call `callee(unnamed..., named...)`.
    DynamicCall {
        callee: ValId,
        unnamed: Vec<ValId>,
        named: Vec<(String, ValId)>,
        belongs_range_receiver: Option<ValId>,
    },
    /// Spread call `callee(...base, k=v, ...)`.
    SpreadCall {
        callee: ValId,
        base: ValId,
        overrides: Vec<(String, ValId)>,
        belongs_range_receiver: Option<ValId>,
    },
    /// Start an `_Enumerable` cursor (`for` loop initialization).
    EnumStart { source: ValId, check_set: bool },
    /// Query whether an enumeration cursor is still live.
    EnumLive { cursor: ValId },
    /// Read the current element from a live enumeration cursor.
    EnumRead { cursor: ValId },
    /// Advance an enumeration cursor to the next element.
    EnumNext { cursor: ValId },
    /// Register a trait implementation `impl Trait for Target { ... }`.
    ImplTrait {
        trait_val: ValId,
        target_val: ValId,
        entries: Vec<(String, ValId)>,
    },
    /// Check declaration rules (`_`-prefix outside bootstrap, shadowing `final` bindings).
    CheckDecl { name: String },
    /// Check reserved `_`-prefixed label rules outside bootstrap.
    CheckLabel { label: String },
    /// Push a child stability frame (for short-circuit `&&` / `||` absence isolation).
    StabilityPush,
    /// Pop the top stability frame and merge its open absences into the parent frame.
    StabilityMergeTop,
    /// Pop right and left stability frames for short-circuit `&&`/`||`, merging left's
    /// absences iff `rhs == keep_left_when` and always merging right's absences.
    StabilityMergeShortCircuit { rhs: ValId, keep_left_when: bool },
    /// Value-dispatched trait call `Trait.field(unnamed..., named...)`.
    TraitDispatch {
        trait_val: ValId,
        field: String,
        unnamed: Vec<ValId>,
        named: Vec<(String, ValId)>,
    },
    /// Specialized direct call to a materialized [`InstanceId`].
    /// Produced by refinement from `DynamicCall` or `TraitDispatch`.
    DirectCall {
        instance: InstanceId,
        captures: Vec<ValId>,
        args: Vec<ValId>,
    },
    /// Direct call to a known built-in [`NativeId`].
    NativeCall {
        id: NativeId,
        args: Vec<(String, ValId)>,
    },
    /// Explicit runtime guard.
    Guard(GuardOp),
    /// Folded provably-failing error trap.
    TrapError { message: String },
    /// `_panic(message)` — abnormal termination, empty value-range `{}`.
    Panic { message: ValId },
    /// Marks an effectful point that may advance the open trait registry.
    /// Collapses to a no-op under `RegistryMode::FrozenSnapshot`.
    RegistryBarrier,
}

/// Control-flow terminator of a [`BasicBlock`].
#[derive(Debug, Clone)]
pub enum Terminator {
    Jump {
        target: BlockId,
        args: Vec<ValId>,
    },
    Branch {
        cond: ValId,
        then_bb: BlockId,
        then_args: Vec<ValId>,
        else_bb: BlockId,
        else_args: Vec<ValId>,
    },
    Return(Option<ValId>),
    Unreachable,
}

/// Immutable, canonically lowered IR template for a lexical lambda or module body.
#[derive(Debug, Clone)]
pub struct Template {
    pub id: TemplateId,
    pub name: String,
    pub origin: Option<OriginId>,
    /// Names of capture slots (mapped to the first `capture_names.len()` params of block 0).
    pub capture_names: Vec<String>,
    /// Names of parameter slots (mapped to the next `param_names.len()` params of block 0).
    pub param_names: Vec<String>,
    /// Positional parameter order (`pos` parameters).
    pub param_order: Vec<String>,
    /// Declared parameter constraints if statically known at lowering/registration time.
    pub declared_param_constraints: BTreeMap<String, Value>,
    /// Declared fixed result constraint, if any.
    pub declared_result_constraint: Option<Value>,
    pub blocks: Vec<BasicBlock>,
    pub next_val: u32,
}

impl Template {
    pub fn entry_capture_val(&self, idx: usize) -> ValId {
        self.blocks[0].params[idx].val
    }

    pub fn entry_param_val(&self, idx: usize) -> ValId {
        self.blocks[0].params[self.capture_names.len() + idx].val
    }
}

/// Compact summary of a refined [`Instance`], consumed by callers via `DirectCall`.
#[derive(Debug, Clone)]
pub struct InstanceSummary {
    /// Refined result constraint (union of all reachable `Return(Some(v))` constraints;
    /// `{}` if all paths diverge/panic).
    pub result_constraint: Value,
    /// True if every reachable normal `Return` supplies a value.
    pub produces_value: bool,
    /// True if no impure operations or registry mutations occur on reachable paths.
    pub is_pure: bool,
    /// True if the instance is established to terminate (no loops or proven-terminating).
    pub is_terminating: bool,
    /// Count of reachable error-raising `Guard*` instructions remaining.
    pub remaining_error_guards: usize,
    /// Count of reachable `TrapError` instructions remaining.
    pub remaining_trap_errors: usize,
    /// Count of reachable retained `GuardPromise` instructions.
    pub remaining_promises: usize,
    /// Whether refinement relied on open-world trait state that could be invalidated
    /// if the registry advances.
    pub relies_on_open_registry: bool,
    /// Registry revision at the time of refinement (for `Open` mode invalidation checks).
    pub refined_at_revision: Option<(usize, usize, usize, bool)>,
    /// Direct callees referenced by `DirectCall` in this instance.
    pub direct_callees: Vec<InstanceId>,
}

impl Default for InstanceSummary {
    fn default() -> Self {
        Self {
            result_constraint: Value::UniversalSet,
            produces_value: true,
            is_pure: false,
            is_terminating: false,
            remaining_error_guards: 0,
            remaining_trap_errors: 0,
            remaining_promises: 0,
            relies_on_open_registry: false,
            refined_at_revision: None,
            direct_callees: Vec::new(),
        }
    }
}

/// Refinement statistics recorded per pass for observability and benchmarking.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct RefineStats {
    pub guards_eliminated: usize,
    pub guards_folded_to_trap: usize,
    pub branches_pruned: usize,
    pub blocks_removed: usize,
    pub calls_devirtualized: usize,
    pub calls_inlined: usize,
    pub copies_propagated: usize,
    pub iterations: usize,
}

/// A mutable, refinable materialization of a [`Template`].
#[derive(Debug, Clone)]
pub struct Instance {
    pub id: InstanceId,
    pub key: SpecializationKey,
    pub name: String,
    pub capture_names: Vec<String>,
    pub param_names: Vec<String>,
    pub param_order: Vec<String>,
    pub blocks: Vec<BasicBlock>,
    pub next_val: u32,
    /// Per-`ValId` inferred constraint (indexed by `ValId.0`).
    pub val_constraints: Vec<Value>,
    pub summary: InstanceSummary,
    pub refine_stats: RefineStats,
    pub refined: bool,
}

impl Instance {
    pub fn from_template(id: InstanceId, template: &Template, key: SpecializationKey) -> Self {
        let val_constraints = vec![Value::UniversalSet; template.next_val as usize];
        Self {
            id,
            key,
            name: template.name.clone(),
            capture_names: template.capture_names.clone(),
            param_names: template.param_names.clone(),
            param_order: template.param_order.clone(),
            blocks: template.blocks.clone(),
            next_val: template.next_val,
            val_constraints,
            summary: InstanceSummary::default(),
            refine_stats: RefineStats::default(),
            refined: false,
        }
    }

    pub fn alloc_val(&mut self) -> ValId {
        let id = ValId(self.next_val);
        self.next_val += 1;
        if self.val_constraints.len() <= id.0 as usize {
            self.val_constraints
                .resize(id.0 as usize + 1, Value::UniversalSet);
        }
        id
    }

    pub fn constraint_of(&self, v: ValId) -> &Value {
        self.val_constraints
            .get(v.0 as usize)
            .unwrap_or(&Value::UniversalSet)
    }

    pub fn set_constraint(&mut self, v: ValId, c: Value) {
        let idx = v.0 as usize;
        if self.val_constraints.len() <= idx {
            self.val_constraints.resize(idx + 1, Value::UniversalSet);
        }
        self.val_constraints[idx] = c;
    }

    pub fn block(&self, id: BlockId) -> &BasicBlock {
        &self.blocks[id.0 as usize]
    }

    pub fn block_mut(&mut self, id: BlockId) -> &mut BasicBlock {
        &mut self.blocks[id.0 as usize]
    }

    pub fn inst_count(&self) -> usize {
        self.blocks.iter().map(|b| b.insts.len()).sum()
    }
}
