pub mod analysis;
pub mod call;
pub(crate) mod enumeration;
pub mod env;
pub(crate) mod modules;
pub(crate) mod mutual;
pub mod sets;
pub mod stability;
pub mod warnings;

use std::cell::RefCell;
use std::collections::HashSet;

use std::rc::Rc;

use crate::diag::{Span, StackFrame, Trap};
use crate::model::{
    Computation, EnumDef, FiniteNature, MintId, Nature, Record, Shape, StructDef, Trait,
    TraitRegistry, Value,
};
use crate::syntax::{ast, OriginId};
use crate::{EngineConfig, Expectations, IoHandler, SourceMap};

use env::{Binding, Env};
use stability::StabilityTracker;

/// Normal completion outcome of evaluating a Chirp expression or statement.
#[derive(Debug, Clone)]
pub enum Completion {
    Value(Value),
    NoValue,
}

/// Non-local control flow or runtime trap.
#[derive(Debug, Clone)]
pub struct ReturnSignal {
    pub span: Span,
    pub value: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct BreakSignal {
    pub span: Span,
    pub label: Option<String>,
    pub value: Option<Value>,
}

#[derive(Debug, Clone)]
pub struct ContinueSignal {
    pub span: Span,
    pub label: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Signal {
    Return(Box<ReturnSignal>),
    Break(Box<BreakSignal>),
    Continue(Box<ContinueSignal>),
    Exit(u8),
    Trap(Trap),
}

impl From<Trap> for Signal {
    fn from(t: Trap) -> Self {
        Signal::Trap(t)
    }
}

pub type EvalResult = Result<Completion, Signal>;

/// Core Dynamic Chirp evaluator state.
pub struct Evaluator {
    pub config: EngineConfig,
    pub sources: SourceMap,
    pub io: Rc<RefCell<dyn IoHandler>>,
    pub registry: TraitRegistry,
    pub env: Env,
    pub stability: StabilityTracker,
    pub call_stack: Vec<StackFrame>,
    pub next_mint_id: u64,
    pub next_origin_id: u64,
    pub next_module_id: u32,
    pub(crate) modules: modules::Modules,

    /// Cached struct-definition returned by `_mint_finite(n)` (`{ nature: _nature, values: _list }`).
    pub mint_finite_result_def: Option<Rc<StructDef>>,
    /// Active recursion guard for set belonging / belongs_range (paradox protection).
    pub belongs_depth: usize,
    /// Depth of active pure-only evaluation (e.g., `mutual` Phase 1 formation).
    pub pure_eval_depth: usize,
    pub(crate) result_formation_depth: usize,
    pub(crate) pending_result_purity: Vec<(Rc<Computation>, Span)>,
    /// Active `(recursive_set, candidates)` queries in `belongs_range` for cycle detection.
    pub active_belongs_range: Vec<(Value, Value)>,
    /// Active `(a, b)` queries in `try_subset` involving a `RecursiveSet` for cycle detection.
    pub active_subset: Vec<(Value, Value)>,
    /// Memoized inconclusive `(a, b, budget)` pairs in `try_subset` for the current top-level query.
    pub failed_subset: Vec<(Value, Value, usize)>,
    /// Active inductive/widening assumptions `(knot_key, assumed_result_range)` during `lambda_result_space`.
    pub active_recursive_ranges: Vec<(crate::model::RecursiveKey, Value)>,
    /// Dynamic test expectations recorded by `05_testing.chirp` directives when `testing_enabled` is set.
    pub expectations: Expectations,
    /// Non-fatal diagnostic warnings collected during execution, deduplicated by `(code, span)`.
    pub warnings: Vec<crate::diag::Warning>,
    seen_warnings: HashSet<(String, Option<Span>)>,
    /// Shared IR store owning lowered templates and materialized instances for this evaluator.
    pub ir_store: Rc<RefCell<crate::ir::IrStore>>,
}

impl Evaluator {
    pub fn new(config: EngineConfig, io: Rc<RefCell<dyn IoHandler>>) -> Self {
        let mut registry = TraitRegistry::new();
        crate::boot::intrinsics::init_intrinsic_traits(&mut registry);
        Self {
            config,
            sources: SourceMap::new(),
            io,
            registry,
            env: Env::new(),
            stability: StabilityTracker::new(),
            call_stack: Vec::new(),
            next_mint_id: 1,
            next_origin_id: 1,
            next_module_id: 0,
            modules: modules::Modules::default(),
            mint_finite_result_def: None,
            belongs_depth: 0,
            pure_eval_depth: 0,
            result_formation_depth: 0,
            pending_result_purity: Vec::new(),
            active_belongs_range: Vec::new(),
            active_subset: Vec::new(),
            failed_subset: Vec::new(),
            active_recursive_ranges: Vec::new(),
            expectations: Expectations::default(),
            warnings: Vec::new(),
            seen_warnings: HashSet::new(),
            ir_store: Rc::new(RefCell::new(crate::ir::IrStore::new())),
        }
    }

    /// Records a warning if `(code, span)` has not already been emitted in this run.
    pub fn emit_warning(
        &mut self,
        phase: &'static str,
        code: impl Into<String>,
        message: impl Into<String>,
        span: Option<Span>,
    ) {
        let code = code.into();
        if self.seen_warnings.insert((code.clone(), span)) {
            self.warnings
                .push(crate::diag::Warning::new(phase, code, message, span));
        }
    }

    pub fn alloc_module_id(&mut self) -> crate::syntax::ModuleId {
        let id = crate::syntax::ModuleId(self.next_module_id);
        self.next_module_id += 1;
        id
    }

    pub fn trap_error(&self, msg: impl Into<String>, span: Option<Span>) -> Signal {
        Signal::Trap(Trap::error(msg, span).with_backtrace(self.call_stack.clone()))
    }

    pub fn trap_panic(&self, msg: impl Into<String>, span: Option<Span>) -> Signal {
        Signal::Trap(Trap::panic(msg, span).with_backtrace(self.call_stack.clone()))
    }

    pub fn trap_expectation_failure(&self, msg: impl Into<String>, span: Option<Span>) -> Signal {
        Signal::Trap(Trap::expectation_failure(msg, span).with_backtrace(self.call_stack.clone()))
    }

    pub fn finish_trap(&self, sig: Signal) -> Trap {
        match sig {
            Signal::Trap(mut t) => {
                if t.backtrace.is_empty() {
                    t.backtrace = self.call_stack.clone();
                }
                t
            }

            Signal::Return(r) => Trap::error("`return` used outside lambda", Some(r.span)),
            Signal::Break(b) => match b.label {
                None => Trap::error("`break` used outside loop", Some(b.span)),
                Some(l) => Trap::error(format!("undefined label `#{l}` in `break`"), Some(b.span)),
            },
            Signal::Continue(c) => match c.label {
                None => Trap::error("`continue` used outside loop", Some(c.span)),
                Some(l) => Trap::error(
                    format!("undefined label `#{l}` in `continue`"),
                    Some(c.span),
                ),
            },
            Signal::Exit(code) => Trap::error(
                format!("unexpected process exit ({code}) in non-exitable context"),
                None,
            ),
        }
    }

    /// Seeds basic core names (`int`, `bool`, `char`, `string`, `true`, `false`, `_any`, `_nature`,
    /// `_trait`, `_lambda`, `_record`, `_shape`, `_signature`, `_Set`, `_Callable`, and core natives)
    /// for running core-language tests without `boot/`.
    pub fn seed_core_prelude(&mut self) {
        let set_trait = self
            .registry
            .set_trait
            .clone()
            .expect("intrinsic `_Set` trait must be initialized");
        let callable_trait = self
            .registry
            .callable_trait
            .clone()
            .expect("intrinsic `_Callable` trait must be initialized");
        let defs = [
            ("int", Value::Nature(Nature::Int)),
            ("bool", Value::Nature(Nature::Bool)),
            ("char", Value::Nature(Nature::Char)),
            ("string", Value::Nature(Nature::String)),
            ("true", Value::Bool(true)),
            ("false", Value::Bool(false)),
            ("_any", Value::UniversalSet),
            ("_nature", Value::Nature(Nature::Nature)),
            ("_trait", Value::Nature(Nature::Trait)),
            ("_lambda", Value::Nature(Nature::Computation)),
            ("_record", Value::Nature(Nature::Record)),
            ("_empty_record", Value::Record(Rc::new(Record::empty()))),
            ("_shape", Value::Nature(Nature::Shape)),
            ("_param_space", Value::Nature(Nature::ParamSpace)),
            ("_signature", Value::Nature(Nature::Signature)),
            ("_origin", Value::Nature(Nature::Origin)),
            ("_label", Value::Nature(Nature::LabelSet)),
            ("_Set", Value::Trait(set_trait.clone())),
            ("_Callable", Value::Trait(callable_trait)),
        ];
        for (name, val) in defs {
            self.env.globals.insert(
                name.to_string(),
                Binding {
                    constraint: Value::Nature(val.nature()),
                    value: val,
                    is_mut: false,
                    is_final: true,
                    is_pub: true,
                },
            );
        }

        // Seed `_print`, `_same`, `_nature_of`, `_coextensive`, etc. for `--no-boot` core language tests.
        let one_any = |field: &str| {
            let mut m = std::collections::BTreeMap::new();
            m.insert(field.to_string(), Value::UniversalSet);
            Rc::new(Shape {
                fields: m,
                predicate: None,
            })
        };
        let two_any = |a: &str, b: &str| {
            let mut m = std::collections::BTreeMap::new();
            m.insert(a.to_string(), Value::UniversalSet);
            m.insert(b.to_string(), Value::UniversalSet);
            Rc::new(Shape {
                fields: m,
                predicate: None,
            })
        };
        let make_sig_ps = {
            let mut m = std::collections::BTreeMap::new();
            m.insert("input".to_string(), Value::Nature(Nature::Shape));
            m.insert("result".to_string(), Value::Trait(set_trait.clone()));
            Rc::new(Shape {
                fields: m,
                predicate: None,
            })
        };
        let make_proc_sig_ps = {
            let mut m = std::collections::BTreeMap::new();
            m.insert("input".to_string(), Value::Nature(Nature::Shape));
            Rc::new(Shape {
                fields: m,
                predicate: None,
            })
        };
        let natives: Vec<(&str, crate::model::NativeId, Rc<Shape>, Vec<String>)> = vec![
            (
                "_print",
                crate::model::NativeId::IoPrint,
                one_any("v"),
                vec!["v".to_string()],
            ),
            (
                "_same",
                crate::model::NativeId::ValuesSame,
                two_any("left", "right"),
                vec!["left".to_string(), "right".to_string()],
            ),
            (
                "_is_enumerable",
                crate::model::NativeId::SetsEnumerable,
                one_any("v"),
                vec!["v".to_string()],
            ),
            (
                "_is_finite",
                crate::model::NativeId::SetsFinite,
                one_any("v"),
                vec!["v".to_string()],
            ),
            (
                "_interface_of",
                crate::model::NativeId::TraitsInterface,
                one_any("trait"),
                vec!["trait".to_string()],
            ),
            (
                "_seal_trait",
                crate::model::NativeId::TraitsSeal,
                one_any("trait"),
                vec!["trait".to_string()],
            ),
            (
                "_exclude",
                crate::model::NativeId::TraitsExclude,
                two_any("trait", "on"),
                vec![],
            ),
            (
                "_implements",
                crate::model::NativeId::TraitsImplements,
                two_any("trait", "on"),
                vec![],
            ),
            (
                "_implementation",
                crate::model::NativeId::TraitsImplementation,
                two_any("trait", "on"),
                vec![],
            ),
            (
                "_is_pure",
                crate::model::NativeId::ComputeIsPure,
                one_any("v"),
                vec!["v".to_string()],
            ),
            (
                "_is_terminating",
                crate::model::NativeId::ComputeIsTerminating,
                one_any("v"),
                vec!["v".to_string()],
            ),
        ];
        let _ = (make_sig_ps, make_proc_sig_ps);
        let label_seq_set = Value::SeqOfSet(Rc::new(crate::model::SeqOfSet(Value::Nature(
            Nature::LabelSet,
        ))));

        // Seed constructive factories and `_mint_origin` with their default sentinels.
        let factories = [
            (
                "_make_signature",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::ComputeMakeSignature,
                    47,
                    &[
                        ("input", Value::Nature(Nature::Shape)),
                        ("result", Value::Trait(set_trait.clone())),
                        ("order", label_seq_set.clone()),
                    ],
                    &[("order", Value::Seq(Rc::from(Vec::new())))],
                ),
            ),
            (
                "_make_dependent_signature",
                crate::boot::intrinsics::dependent_signature_factory(),
            ),
            (
                "_make_procedure_signature",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::ComputeMakeProcedureSignature,
                    48,
                    &[
                        ("input", Value::Nature(Nature::Shape)),
                        ("order", label_seq_set.clone()),
                    ],
                    &[("order", Value::Seq(Rc::from(Vec::new())))],
                ),
            ),
            (
                "_mint_origin",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::OriginsMint,
                    81,
                    &[],
                    &[],
                ),
            ),
            (
                "_make_shape",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::ShapesMake,
                    82,
                    &[
                        ("fields", Value::Nature(Nature::Record)),
                        ("invariant", Value::UniversalSet),
                    ],
                    &[(
                        "invariant",
                        crate::boot::intrinsics::absent_invariant_sentinel(),
                    )],
                ),
            ),
            (
                "_make_struct",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::NaturesMakeStruct,
                    83,
                    &[
                        ("shape", Value::Nature(Nature::Shape)),
                        ("defaults", Value::Nature(Nature::Record)),
                        ("order", label_seq_set),
                        ("origin", crate::boot::intrinsics::origin_param_constraint()),
                    ],
                    &[
                        ("defaults", Value::Record(Rc::new(Record::empty()))),
                        ("order", Value::Seq(Rc::from(Vec::new()))),
                        ("origin", crate::boot::intrinsics::fresh_origin_sentinel()),
                    ],
                ),
            ),
            (
                "_make_enum",
                crate::boot::intrinsics::native_fn(
                    crate::model::NativeId::NaturesMakeEnum,
                    84,
                    &[
                        ("symbols", Value::Trait(set_trait)),
                        ("origin", crate::boot::intrinsics::origin_param_constraint()),
                    ],
                    &[("origin", crate::boot::intrinsics::fresh_origin_sentinel())],
                ),
            ),
            (
                "_make_trait",
                crate::boot::intrinsics::native_fn_pos(
                    crate::model::NativeId::TraitsMake,
                    18,
                    &[
                        ("factory", Value::UniversalSet),
                        ("origin", crate::boot::intrinsics::origin_param_constraint()),
                    ],
                    &["factory"],
                    &[("origin", crate::boot::intrinsics::fresh_origin_sentinel())],
                ),
            ),
        ];
        for (name, val) in factories {
            self.env.globals.insert(
                name.to_string(),
                Binding {
                    constraint: Value::Nature(Nature::Computation),
                    value: val,
                    is_mut: false,
                    is_final: true,
                    is_pub: true,
                },
            );
        }

        // `_implement` takes 3 args: trait, on, impl
        let mut impl_fields = std::collections::BTreeMap::new();
        impl_fields.insert("trait".to_string(), Value::UniversalSet);
        impl_fields.insert("on".to_string(), Value::UniversalSet);
        impl_fields.insert("impl".to_string(), Value::UniversalSet);
        let implement_val = Value::Computation(Rc::new(Computation::Native {
            id: crate::model::NativeId::TraitsImplement,
            origin: OriginId::Builtin(120),
            param_space: Rc::new(Shape {
                fields: impl_fields,
                predicate: None,
            }),
            param_defaults: Rc::new(Record::empty()),
            param_order: Vec::new(),
            captures: Vec::new(),
        }));
        self.env.globals.insert(
            "_implement".to_string(),
            Binding {
                constraint: Value::Nature(Nature::Computation),
                value: implement_val,
                is_mut: false,
                is_final: true,
                is_pub: true,
            },
        );
        for (idx, (name, id, ps, param_order)) in natives.into_iter().enumerate() {
            let val = Value::Computation(Rc::new(Computation::Native {
                id,
                origin: OriginId::Builtin(100 + idx as u32),
                param_space: ps,
                param_defaults: Rc::new(Record::empty()),
                param_order,
                captures: Vec::new(),
            }));
            self.env.globals.insert(
                name.to_string(),
                Binding {
                    constraint: Value::Nature(Nature::Computation),
                    value: val,
                    is_mut: false,
                    is_final: true,
                    is_pub: true,
                },
            );
        }
    }

    pub fn mint_finite(
        &mut self,
        count: usize,
        span: Option<Span>,
    ) -> (Rc<FiniteNature>, Vec<Value>) {
        let id = MintId(self.next_mint_id);
        self.next_mint_id += 1;
        self.modules
            .finite_owners
            .insert(id, self.modules.owner_at(span));
        let nat = Rc::new(FiniteNature { id, count });
        let values = (0..count)
            .map(|index| {
                Value::FiniteValue(Rc::new(crate::model::FiniteValue {
                    nature: nat.clone(),
                    index,
                }))
            })
            .collect();
        (nat, values)
    }

    pub fn get_mint_finite_result_def(&mut self) -> Rc<StructDef> {
        if let Some(def) = &self.mint_finite_result_def {
            return def.clone();
        }
        let mut fields = std::collections::BTreeMap::new();
        fields.insert("nature".to_string(), Value::Nature(Nature::Nature));
        fields.insert("values".to_string(), Value::Nature(Nature::Seq));
        let shape = Rc::new(Shape {
            fields,
            predicate: None,
        });
        let def = Rc::new(StructDef::standard(
            OriginId::MINT_FINITE_RESULT,
            shape,
            Rc::new(Record::empty()),
        ));
        self.mint_finite_result_def = Some(def.clone());
        def
    }

    pub fn eval_module(&mut self, module: &ast::Module) -> EvalResult {
        analysis::validate_module_control_flow(module, self.modules.is_boot_module(module.id))
            .map_err(Signal::Trap)?;
        let mut last = Completion::NoValue;
        for (idx, stmt) in module.entries.iter().enumerate() {
            warnings::check_stmt_warnings(self, stmt);
            let iid = {
                let mut store = self.ir_store.borrow_mut();
                crate::ir::Lowerer::lower_top_level_stmt(
                    &mut store,
                    format!("mod{}_stmt{idx}", module.id.0),
                    stmt,
                )
            }
            .map_err(|err| self.trap_error(err.message, err.span.or(Some(stmt.span))))?;
            let mut vm = crate::ir::IrVm::for_evaluator(self);
            last = vm.exec_instance(iid, &[], &[])?;
        }
        Ok(last)
    }

    pub(crate) fn eval_expr_ir(&mut self, expr: &ast::Expr) -> Result<Value, Signal> {
        let iid = {
            let mut store = self.ir_store.borrow_mut();
            crate::ir::Lowerer::lower_expr_standalone(&mut store, "expr_ir", expr)
        }
        .map_err(|err| self.trap_error(err.message, err.span.or(Some(expr.span))))?;
        let mut vm = crate::ir::IrVm::for_evaluator(self);
        match vm.exec_instance(iid, &[], &[])? {
            Completion::Value(v) => Ok(v),
            Completion::NoValue => Err(self.trap_error(
                "expression in value context completed normally without yielding a value",
                Some(expr.span),
            )),
        }
    }

    pub fn mint_origin(&mut self, span: Option<Span>) -> OriginId {
        let id = OriginId::Minted(self.next_origin_id);
        self.next_origin_id += 1;
        self.modules
            .minted_owners
            .insert(id, self.modules.owner_at(span));
        id
    }

    pub fn resolve_origin_arg(
        &mut self,
        origin_val: &Value,
        fn_name: &str,
        span: Option<Span>,
    ) -> Result<OriginId, Signal> {
        if crate::model::same(
            origin_val,
            &crate::boot::intrinsics::fresh_origin_sentinel(),
        ) {
            Ok(self.mint_origin(span))
        } else if let Value::Origin(oid) = origin_val {
            Ok(*oid)
        } else {
            Err(self.trap_error(
                format!(
                    "`{fn_name}` `origin` must be an `_origin`, got {}",
                    origin_val.nature()
                ),
                span,
            ))
        }
    }

    pub fn make_shape(
        &mut self,
        fields_val: Value,
        invariant_val: Option<Value>,
        span: Option<Span>,
    ) -> Result<Rc<Shape>, Signal> {
        let Value::Record(rec) = fields_val else {
            return Err(self.trap_error(
                format!(
                    "`_make_shape` `fields` must be a `_record`, got {}",
                    fields_val.nature()
                ),
                span,
            ));
        };
        for (k, v) in &rec.0 {
            if let Err(sig) = sets::require_set(self, v, span) {
                let _ = k;
                return Err(sig);
            }
        }
        let base_shape = Shape {
            fields: rec.0.clone(),
            predicate: None,
        };
        let predicate = match invariant_val {
            None => None,
            Some(inv) => {
                if !analysis::is_predicate(self, &inv) {
                    return Err(
                        self.trap_error("`_make_shape` `invariant` must be a predicate", span)
                    );
                }
                let Value::Computation(comp) = inv else {
                    return Err(self.trap_error(
                        format!(
                            "`_make_shape` `invariant` must be a computation predicate, got {}",
                            inv.nature()
                        ),
                        span,
                    ));
                };
                let Some(comp_ps) = comp.try_param_space() else {
                    return Err(self.trap_error(
                        "cannot inspect unresolved recursive computation in `_make_shape`",
                        span,
                    ));
                };
                if !crate::model::same::same_shape(&comp_ps, &base_shape) {
                    return Err(self.trap_error(
                        "`_make_shape` `invariant` parameter space must be the same shape as `fields`",
                        span,
                    ));
                }
                Some(comp)
            }
        };
        Ok(Rc::new(Shape {
            fields: rec.0.clone(),
            predicate,
        }))
    }

    pub fn make_struct(
        &mut self,
        shape_val: Value,
        defaults_val: Value,
        order_val: Option<Value>,
        origin: Option<OriginId>,
        span: Option<Span>,
    ) -> Result<Rc<StructDef>, Signal> {
        let Value::Shape(shape) = shape_val else {
            return Err(self.trap_error(
                format!(
                    "`_make_struct` `shape` must be a `_shape`, got {}",
                    shape_val.nature()
                ),
                span,
            ));
        };
        let Value::Record(defaults) = defaults_val else {
            return Err(self.trap_error(
                format!(
                    "`_make_struct` `defaults` must be a `_record`, got {}",
                    defaults_val.nature()
                ),
                span,
            ));
        };
        for (k, d_val) in &defaults.0 {
            let Some(c) = shape.fields.get(k) else {
                return Err(self.trap_error(
                    format!("`_make_struct` default key `{k}` is not a declared field of `shape`"),
                    span,
                ));
            };
            self.stability.push(stability::StabilityMode::Strict);
            let ok = sets::belongs(self, d_val, c, span);
            let stab = self.stability.finish_strict(span);
            if !ok? {
                return Err(self.trap_error(
                    format!(
                        "default value {d_val} for slot `{k}` does not belong to its constraint {c}"
                    ),
                    span,
                ));
            }
            stab?;
        }
        let origin = match origin {
            Some(oid) => oid,
            None => {
                if self.pure_eval_depth > 0 {
                    return Err(self.trap_error(
                        "cannot mint a fresh origin during pure `mutual` Phase 1 formation",
                        span,
                    ));
                }
                self.mint_origin(span)
            }
        };
        let param_order = match order_val {
            Some(ov) => call::parse_and_validate_param_order(
                self,
                &ov,
                &shape,
                "`_make_struct` `order`",
                span,
            )?,
            None => Vec::new(),
        };
        Ok(Rc::new(StructDef::standard_with_order(
            origin,
            shape,
            defaults,
            param_order,
        )))
    }

    pub fn make_enum(
        &mut self,
        symbols_val: Value,
        origin: Option<OriginId>,
        span: Option<Span>,
    ) -> Result<Rc<EnumDef>, Signal> {
        sets::require_set(self, &symbols_val, span)?;
        self.stability.push(stability::StabilityMode::Strict);
        let enum_res: Result<std::collections::BTreeSet<String>, Signal> = (|| {
            if !enumeration::is_finite(self, &symbols_val, span)? {
                return Err(self.trap_error(
                    "`_make_enum` `symbols` must be established finite and enumerable",
                    span,
                ));
            }
            let mut cursor = enumeration::start(self, &symbols_val, span)?;
            let mut syms = std::collections::BTreeSet::new();
            while enumeration::live(self, &cursor, span)? {
                let elem = enumeration::read(self, &cursor, span)?;
                enumeration::check_set_item(self, &symbols_val, &elem, None, span)?;
                match elem {
                    Value::LabelSet(ls) => {
                        if !syms.insert(ls.0.clone()) {
                            return Err(self.trap_error(
                                "obligation violation: symbol enumeration yielded the same label twice",
                                span,
                            ));
                        }
                    }

                    other => {
                        return Err(self.trap_error(
                            format!(
                                "`_make_enum` `symbols` elements must belong to `_label`, got {}",
                                other.nature()
                            ),
                            span,
                        ));
                    }
                }
                cursor = enumeration::advance(self, &cursor, span)?;
            }
            Ok(syms)
        })();
        let stab = self.stability.finish_strict(span);
        let symbols = enum_res?;
        stab?;
        let origin = match origin {
            Some(oid) => oid,
            None => {
                if self.pure_eval_depth > 0 {
                    return Err(self.trap_error(
                        "cannot mint a fresh origin during pure `mutual` Phase 1 formation",
                        span,
                    ));
                }
                self.mint_origin(span)
            }
        };
        Ok(Rc::new(EnumDef { origin, symbols }))
    }

    /// Evaluates a predicate-lambda expression or statement body inside a fresh frame.
    pub fn make_trait(
        &mut self,
        factory: Value,
        origin: Option<OriginId>,
        span: Option<Span>,
    ) -> Result<Rc<Trait>, Signal> {
        let comp = match factory {
            Value::Computation(c) => c,
            other => {
                return Err(self.trap_error(
                    format!(
                        "`_make_trait` expects a computation, got {}",
                        other.nature()
                    ),
                    span,
                ));
            }
        };
        let Some(ps) = comp.try_param_space() else {
            return Err(self.trap_error(
                "cannot inspect unresolved recursive computation in `_make_trait`",
                span,
            ));
        };
        if ps.fields.len() != 1 || ps.predicate.is_some() {
            return Err(self.trap_error(
                "`_make_trait` factory must accept a single `_nature` parameter with no whole-record predicate",
                span,
            ));
        }
        let param_constraint = ps.fields.values().next().unwrap();
        if !sets::is_universal_or_nature(self, param_constraint) {
            return Err(self.trap_error(
                "`_make_trait` factory parameter constraint must accept every `_nature`",
                span,
            ));
        }
        if !analysis::is_pure(self, &Value::Computation(comp.clone()))
            || !analysis::is_value_producer(self, &Value::Computation(comp.clone()))
        {
            return Err(
                self.trap_error("`_make_trait` factory must be a pure value producer", span)
            );
        }
        let origin = match origin {
            Some(oid) => oid,
            None => {
                if self.pure_eval_depth > 0 {
                    return Err(self.trap_error(
                        "cannot mint a fresh origin during pure `mutual` Phase 1 formation",
                        span,
                    ));
                }
                self.mint_origin(span)
            }
        };
        Ok(Rc::new(Trait {
            origin,
            factory: comp,
        }))
    }

    pub fn resolve_interface(
        &mut self,
        tr: &Rc<Trait>,
        nat: &Nature,
        span: Option<Span>,
    ) -> Result<Rc<StructDef>, Signal> {
        if let Some(def) = self.registry.get_interface(tr, nat) {
            return Ok(def);
        }
        if self.registry.is_resolving(tr, nat) {
            return Err(self.trap_error(
                format!(
                    "cyclic interface resolution for trait@{} and nature {nat}",
                    tr.origin
                ),
                span,
            ));
        }

        let factory_val = Value::Computation(tr.factory.clone());
        let factory_ps = tr.factory.try_param_space().ok_or_else(|| {
            self.trap_error(
                "cannot resolve trait interface with unresolved recursive factory",
                span,
            )
        })?;
        let param_name = factory_ps
            .fields
            .keys()
            .next()
            .cloned()
            .ok_or_else(|| self.trap_error("trait factory has no parameter", span))?;
        let mut rec = std::collections::BTreeMap::new();
        rec.insert(param_name, Value::Nature(nat.clone()));
        let arg_rec = Value::Record(Rc::new(Record(rec)));

        self.registry.push_resolving(tr.clone(), nat.clone());

        // Fresh interface resolution must be registry-stable!
        self.stability.push(stability::StabilityMode::Strict);
        let res = call::invoke_computation_raw(self, &tr.factory, arg_rec, span);
        let stab_res = self.stability.finish_strict(span);
        self.registry.pop_resolving();

        let val = match res? {
            Completion::Value(v) => v,
            Completion::NoValue => {
                return Err(self.trap_error(
                    "trait interface factory completed without yielding a struct-definition",
                    span,
                ));
            }
        };
        stab_res?;

        let _ = factory_val;
        match val {
            Value::Nature(Nature::Struct(def)) => {
                self.registry.cache_interface(tr, nat, def.clone());
                Ok(def)
            }
            other => Err(self.trap_error(
                format!(
                    "trait interface factory must yield a struct-definition, got {}",
                    other.nature()
                ),
                span,
            )),
        }
    }

    pub fn get_trait_implementation(
        &mut self,
        tr: &Rc<Trait>,
        nat: &Nature,
        _span: Option<Span>,
    ) -> Result<Option<Rc<crate::model::StructValue>>, Signal> {
        Ok(self.registry.get_implementation(tr, nat))
    }

    pub fn exclude_trait(
        &mut self,
        tr: &Rc<Trait>,
        nat: &Nature,
        span: Option<Span>,
    ) -> Result<(), Signal> {
        if self.pure_eval_depth > 0 {
            return Err(self.trap_error(
                "trait exclusion is not permitted during pure `mutual` Phase 1 formation",
                span,
            ));
        }
        self.check_registry_authority(tr, nat, span)?;
        if self.registry.implements(tr, nat) {
            return Err(self.trap_error(
                format!(
                    "cannot exclude already-implemented trait@{} on nature {nat}",
                    tr.factory.origin()
                ),
                span,
            ));
        }
        if self.registry.is_excluded(tr, nat) || self.registry.is_trait_sealed(tr) {
            return Ok(());
        }
        self.registry.exclude_pair(tr, nat);
        Ok(())
    }

    pub fn implement_trait(
        &mut self,
        tr: &Rc<Trait>,
        nat: &Nature,
        impl_val: Value,
        span: Option<Span>,
    ) -> Result<(), Signal> {
        if self.pure_eval_depth > 0 {
            return Err(self.trap_error(
                "trait implementation registration is not permitted during pure `mutual` Phase 1 formation",
                span,
            ));
        }
        self.check_registry_authority(tr, nat, span)?;
        if self.registry.is_excluded(tr, nat) {
            return Err(self.trap_error(
                format!(
                    "cannot implement excluded trait@{} on nature {nat}",
                    tr.factory.origin()
                ),
                span,
            ));
        }
        let iface = self.resolve_interface(tr, nat, span)?;
        let sv = match impl_val {
            Value::StructValue(s) => s,
            other => {
                return Err(self.trap_error(
                    format!(
                        "`_implement` expects a struct-value of the resolved interface, got {}",
                        other.nature()
                    ),
                    span,
                ));
            }
        };
        if !crate::model::same::same_struct_def(&sv.def, &iface) {
            return Err(self.trap_error(
                format!(
                    "`_implement` implementation has nature {}, expected resolved interface {}",
                    Nature::Struct(sv.def.clone()),
                    Nature::Struct(iface)
                ),
                span,
            ));
        }

        if let Some(existing) = self.get_trait_implementation(tr, nat, span)? {
            if crate::model::same(&Value::StructValue(existing), &Value::StructValue(sv)) {
                return Ok(());
            }
            return Err(self.trap_error(
                format!(
                    "conflicting implementation for trait@{} on nature {nat}",
                    tr.factory.origin()
                ),
                span,
            ));
        }

        if self.registry.is_trait_sealed(tr) {
            return Err(self.trap_error(
                format!(
                    "cannot implement sealed trait@{} on nature {nat}",
                    tr.factory.origin()
                ),
                span,
            ));
        }
        self.registry.insert_implementation(tr, nat, sv);
        Ok(())
    }

    /// Freezes the trait registry and exports a [`FrozenWorld`] snapshot for Static Chirp.
    pub fn freeze(&mut self) -> crate::model::FrozenWorld {
        self.registry.freeze();
        let globals = self
            .env
            .globals
            .iter()
            .map(|(k, b)| (k.clone(), b.value.clone()))
            .collect();
        crate::model::FrozenWorld {
            registry: self.registry.clone(),
            globals,
        }
    }
}

/// Helper for `enum` / `struct` validation in callers.
pub fn enum_has_symbol(def: &EnumDef, sym: &str) -> bool {
    def.symbols.contains(sym)
}
