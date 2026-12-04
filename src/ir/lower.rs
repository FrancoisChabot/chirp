use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::diag::Span;
use crate::ir::types::{
    BasicBlock, BlockId, BlockParam, GuardOp, Inst, IrParamSpec, IrPredicate, IrResultClause,
    IrStructSlot, Op, Template, TemplateId, Terminator, ValId,
};
use crate::ir::IrStore;
use crate::model::{ChirpInt, ChirpString, CodePoint, Computation, ResultConstraint, Value};
use crate::syntax::ast::{
    self, BinaryOp, CallArgs, Expr, ExprKind, PathSegment, Stmt, StmtKind, UnaryOp,
};
use crate::syntax::OriginId;

/// Errors produced when lowering an AST construct into IR.
#[derive(Debug, Clone)]
pub struct LowerError {
    pub message: String,
    pub span: Option<Span>,
}

impl LowerError {
    pub fn new(message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            message: message.into(),
            span,
        }
    }
}

impl std::fmt::Display for LowerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

type LoweredCallArgs = (Vec<ValId>, Vec<(String, ValId)>);

#[derive(Debug, Clone)]
struct VarInfo {
    val: ValId,
    is_mut: bool,
    is_final: bool,
    declared_constraint: Option<ValId>,
}

#[derive(Debug, Clone)]
struct CarriedVar {
    scope_depth: usize,
    name: String,
    val: ValId,
    declared_constraint: Option<ValId>,
}

#[derive(Debug, Clone)]
enum ControlTarget {
    Loop {
        label: Option<String>,
        continue_bb: BlockId,
        break_bb: BlockId,
        carried_vars: Vec<(usize, String)>,
        stability_depth: usize,
    },
    DoBlock {
        label: Option<String>,
        exit_bb: BlockId,
        result_constraint: Option<ValId>,
        carried_vars: Vec<(usize, String)>,
        has_value_break: bool,
        bare_break_blocks: Vec<BlockId>,
        stability_depth: usize,
    },
}

#[derive(Clone)]
struct DependentResultLowering {
    computation: Rc<Computation>,
    args: Vec<(String, ValId)>,
}

/// Canonical AST -> [`Template`] CFG/SSA lowerer.
pub struct Lowerer<'a> {
    store: &'a mut IrStore,
    blocks: Vec<BasicBlock>,
    cur_bb: BlockId,
    next_val: u32,
    /// Lexical scope stack: each scope maps variable name -> current SSA binding info.
    scopes: Vec<HashMap<String, VarInfo>>,
    /// Active loop / `do` control-flow targets.
    targets: Vec<ControlTarget>,
    /// Optional fixed result constraint SSA value for the current lambda body.
    result_constraint_val: Option<ValId>,
    /// Optional dependent result constraint computation + entry parameter bindings.
    dependent_result: Option<DependentResultLowering>,
    /// True if the current lambda has any declared result constraint (fixed or dependent),
    /// forbidding bare `return;`.
    has_result_constraint: bool,
    /// True when lowering a top-level module statement: top-level `let` emits `DefineGlobal`,
    /// and assignments to non-local globals emit `StoreGlobal`.
    top_level_globals: bool,
    /// True once the current block has been terminated (jump/branch/return/unreachable).
    terminated: bool,
    /// Current nesting depth of `Op::StabilityPush` frames within the active block/path.
    stability_depth: usize,
    /// Inherited `final` binding names from enclosing lexical scopes.
    inherited_finals: BTreeSet<String>,
}

impl<'a> Lowerer<'a> {
    /// Lowers a standalone expression (e.g., `mutual` Phase 1 descriptor expression) into a
    /// zero-parameter [`Template`] and materializes an [`crate::ir::InstanceId`].
    pub fn lower_expr_standalone(
        store: &mut IrStore,
        name: impl Into<String>,
        expr: &Expr,
    ) -> Result<crate::ir::InstanceId, LowerError> {
        let tid = {
            let mut l = Lowerer::new(store);
            l.scopes.push(HashMap::new());
            let val = l.lower_value_expr(expr)?;
            if !l.terminated {
                l.terminate(Terminator::Return(Some(val)));
            }
            let template = Template {
                id: TemplateId(0),
                name: name.into(),
                origin: None,
                capture_names: Vec::new(),
                param_names: Vec::new(),
                param_order: Vec::new(),
                lexical_finals: Rc::new(std::collections::BTreeSet::new()),
                declared_param_constraints: BTreeMap::new(),
                declared_result_constraint: None,
                blocks: l.blocks,
                next_val: l.next_val,
            };
            l.store.add_template(template)
        };
        Ok(store.materialize(crate::ir::types::SpecializationKey {
            template: tid,
            capture_constraints: Vec::new(),
            arg_constraints: Vec::new(),
            registry_mode: crate::ir::types::RegistryMode::Open {
                revision: (0, 0, 0, false),
            },
        }))
    }

    /// Lowers a single top-level module statement into a zero-parameter [`Template`] and
    /// materializes an [`crate::ir::InstanceId`] for immediate execution against `Evaluator::env.globals`.
    pub fn lower_top_level_stmt(
        store: &mut IrStore,
        name: impl Into<String>,
        stmt: &Stmt,
    ) -> Result<crate::ir::InstanceId, LowerError> {
        let tid = {
            let mut l = Lowerer::new(store);
            l.top_level_globals = true;
            l.scopes.push(HashMap::new());
            let _last_val = l.lower_stmt(stmt)?;
            if !l.terminated {
                l.terminate(Terminator::Return(None));
            }
            let template = Template {
                id: TemplateId(0),
                name: name.into(),
                origin: None,
                capture_names: Vec::new(),
                param_names: Vec::new(),
                param_order: Vec::new(),
                lexical_finals: Rc::new(std::collections::BTreeSet::new()),
                declared_param_constraints: BTreeMap::new(),
                declared_result_constraint: None,
                blocks: l.blocks,
                next_val: l.next_val,
            };
            l.store.add_template(template)
        };
        Ok(store.materialize(crate::ir::types::SpecializationKey {
            template: tid,
            capture_constraints: Vec::new(),
            arg_constraints: Vec::new(),
            registry_mode: crate::ir::types::RegistryMode::Open {
                revision: (0, 0, 0, false),
            },
        }))
    }

    /// Lowers a parsed [`ast::Module`] into a zero-parameter [`Template`].
    pub fn lower_module(
        store: &'a mut IrStore,
        name: impl Into<String>,
        module: &ast::Module,
    ) -> Result<TemplateId, LowerError> {
        let mut l = Self::new(store);
        l.scopes.push(HashMap::new());
        let mut last_val: Option<ValId> = None;
        for stmt in &module.entries {
            if l.terminated {
                break;
            }
            last_val = l.lower_stmt(stmt)?;
        }
        if !l.terminated {
            l.terminate(Terminator::Return(last_val));
        }
        let template = Template {
            id: TemplateId(0),
            name: name.into(),
            origin: None,
            capture_names: Vec::new(),
            param_names: Vec::new(),
            param_order: Vec::new(),
            lexical_finals: Rc::new(std::collections::BTreeSet::new()),
            declared_param_constraints: BTreeMap::new(),
            declared_result_constraint: None,
            blocks: l.blocks,
            next_val: l.next_val,
        };
        Ok(l.store.add_template(template))
    }

    /// Lowers an already-staged [`Computation::UserLambda`] into a [`Template`] (or returns
    /// its cached [`TemplateId`] if its [`OriginId`] was already lowered).
    pub fn lower_user_lambda(
        store: &'a mut IrStore,
        name: impl Into<String>,
        comp: &Computation,
    ) -> Result<TemplateId, LowerError> {
        let Computation::UserLambda {
            origin,
            param_space,
            param_order,
            param_names,
            captures,
            lexical_finals,
            result_constraint,
            body,
            ..
        } = comp
        else {
            return Err(LowerError::new(
                "lower_user_lambda requires Computation::UserLambda",
                None,
            ));
        };

        let fixed_result = match result_constraint {
            Some(ResultConstraint::Fixed(v)) => Some(v.clone()),
            _ => None,
        };

        if let Some(existing) = store.staged_template_for_origin(
            *origin,
            &param_space.fields,
            result_constraint.as_ref(),
        ) {
            return Ok(existing);
        }

        let capture_names: Vec<String> = captures.iter().map(|(k, _)| k.clone()).collect();

        let mut l = Self::new(store);
        l.inherited_finals = lexical_finals.as_ref().clone();
        l.scopes.push(HashMap::new());

        // Entry block parameters: [captures..., params...]
        for cap_name in &capture_names {
            let v = l.alloc_val();
            l.blocks[0].params.push(BlockParam {
                val: v,
                name: Some(cap_name.clone()),
                declared_constraint: None,
            });
            l.bind_var(
                cap_name.clone(),
                VarInfo {
                    val: v,
                    is_mut: false,
                    is_final: false,
                    declared_constraint: None,
                },
            );
        }
        let mut entry_param_vals = Vec::with_capacity(param_names.len());
        for p_name in param_names {
            let v = l.alloc_val();
            l.blocks[0].params.push(BlockParam {
                val: v,
                name: Some(p_name.clone()),
                declared_constraint: None,
            });
            l.bind_var(
                p_name.clone(),
                VarInfo {
                    val: v,
                    is_mut: false,
                    is_final: false,
                    declared_constraint: None,
                },
            );
            entry_param_vals.push((p_name.clone(), v));
        }

        // Materialize fixed result constraint in entry block, or record dependent result computation.
        match result_constraint {
            Some(ResultConstraint::Fixed(rc_val)) => {
                let rc_id = l.emit(Op::Const(rc_val.clone()), Some(body.span));
                l.result_constraint_val = Some(rc_id);
            }
            Some(ResultConstraint::Dependent(dep)) => {
                l.dependent_result = Some(DependentResultLowering {
                    computation: dep.computation.clone(),
                    args: entry_param_vals,
                });
            }
            None => {}
        }
        l.has_result_constraint = result_constraint.is_some();

        let body_val = l.lower_stmt(body)?;
        if !l.terminated {
            if l.has_result_constraint {
                match body_val {
                    Some(v) => {
                        l.emit_void(Op::Guard(GuardOp::Value { val: v }), Some(body.span));
                        l.emit_return_constraint_check(v, Some(body.span), "lambda return");
                        l.terminate(Terminator::Return(Some(v)));
                    }
                    None => {
                        l.emit_void(
                            Op::TrapError {
                                message: "result-constrained lambda completed without a value"
                                    .to_string(),
                            },
                            Some(body.span),
                        );
                        l.terminate(Terminator::Unreachable);
                    }
                }
            } else {
                l.terminate(Terminator::Return(body_val));
            }
        }

        let template = Template {
            id: TemplateId(0),
            name: name.into(),
            origin: Some(*origin),
            capture_names,
            param_names: param_names.clone(),
            param_order: param_order.clone(),
            lexical_finals: lexical_finals.clone(),
            declared_param_constraints: param_space.fields.clone(),
            declared_result_constraint: fixed_result,
            blocks: l.blocks,
            next_val: l.next_val,
        };
        let tid = l.store.add_template_uncached(template);
        l.store.register_staged_template(
            *origin,
            param_space.fields.clone(),
            result_constraint.clone(),
            tid,
        );
        Ok(tid)
    }

    /// Lowers a `UserLambda` canonically for runtime execution (no concrete capture values or
    /// dynamic result constraint values baked into the shared `OriginId` template) and returns
    /// its default unspecialized [`crate::ir::InstanceId`].
    #[allow(clippy::too_many_arguments)]
    pub fn lower_user_lambda_runtime(
        store: &mut IrStore,
        origin: OriginId,
        capture_names: &[String],
        param_names: &[String],
        param_order: &[String],
        has_result_constraint: bool,
        body: &Stmt,
    ) -> Result<crate::ir::InstanceId, LowerError> {
        let tid = if let Some(existing) = store.template_for_origin(origin) {
            existing
        } else {
            let mut l = Lowerer::new(store);
            l.scopes.push(HashMap::new());
            l.has_result_constraint = has_result_constraint;

            for cap_name in capture_names {
                let v = l.alloc_val();
                l.blocks[0].params.push(BlockParam {
                    val: v,
                    name: Some(cap_name.clone()),
                    declared_constraint: None,
                });
                l.bind_var(
                    cap_name.clone(),
                    VarInfo {
                        val: v,
                        is_mut: false,
                        is_final: false,
                        declared_constraint: None,
                    },
                );
            }
            for p_name in param_names {
                let v = l.alloc_val();
                l.blocks[0].params.push(BlockParam {
                    val: v,
                    name: Some(p_name.clone()),
                    declared_constraint: None,
                });
                l.bind_var(
                    p_name.clone(),
                    VarInfo {
                        val: v,
                        is_mut: false,
                        is_final: false,
                        declared_constraint: None,
                    },
                );
            }

            let body_val = l.lower_stmt(body)?;
            if !l.terminated {
                l.terminate(Terminator::Return(body_val));
            }

            let template = Template {
                id: TemplateId(0),
                name: format!("lambda@{origin}"),
                origin: Some(origin),
                capture_names: capture_names.to_vec(),
                param_names: param_names.to_vec(),
                param_order: param_order.to_vec(),
                lexical_finals: Rc::new(std::collections::BTreeSet::new()),
                declared_param_constraints: BTreeMap::new(),
                declared_result_constraint: None,
                blocks: l.blocks,
                next_val: l.next_val,
            };
            l.store.add_template(template)
        };

        if let Some(existing_inst) = store.default_open_instance(tid) {
            return Ok(existing_inst);
        }
        let num_caps = store.template(tid).capture_names.len();
        let num_params = store.template(tid).param_names.len();
        Ok(store.materialize(crate::ir::types::SpecializationKey {
            template: tid,
            capture_constraints: vec![Value::UniversalSet; num_caps],
            arg_constraints: vec![Value::UniversalSet; num_params],
            registry_mode: crate::ir::types::RegistryMode::Open {
                revision: (0, 0, 0, false),
            },
        }))
    }

    /// Lowers a `PredicateLambda` canonically for runtime execution and returns its default
    /// unspecialized [`crate::ir::InstanceId`].
    pub fn lower_predicate_lambda(
        store: &mut IrStore,
        origin: OriginId,
        capture_names: &[String],
        param_names: &[String],
        expr: &Expr,
    ) -> Result<crate::ir::InstanceId, LowerError> {
        let tid = if let Some(existing) = store.template_for_origin(origin) {
            existing
        } else {
            let mut l = Lowerer::new(store);
            l.scopes.push(HashMap::new());

            for cap_name in capture_names {
                let v = l.alloc_val();
                l.blocks[0].params.push(BlockParam {
                    val: v,
                    name: Some(cap_name.clone()),
                    declared_constraint: None,
                });
                l.bind_var(
                    cap_name.clone(),
                    VarInfo {
                        val: v,
                        is_mut: false,
                        is_final: false,
                        declared_constraint: None,
                    },
                );
            }
            for p_name in param_names {
                let v = l.alloc_val();
                l.blocks[0].params.push(BlockParam {
                    val: v,
                    name: Some(p_name.clone()),
                    declared_constraint: None,
                });
                l.bind_var(
                    p_name.clone(),
                    VarInfo {
                        val: v,
                        is_mut: false,
                        is_final: false,
                        declared_constraint: None,
                    },
                );
            }

            let val = l.lower_value_expr(expr)?;
            if !l.terminated {
                l.terminate(Terminator::Return(Some(val)));
            }

            let template = Template {
                id: TemplateId(0),
                name: format!("predicate@{origin}"),
                origin: Some(origin),
                capture_names: capture_names.to_vec(),
                param_names: param_names.to_vec(),
                param_order: Vec::new(),
                lexical_finals: Rc::new(std::collections::BTreeSet::new()),
                declared_param_constraints: BTreeMap::new(),
                declared_result_constraint: None,
                blocks: l.blocks,
                next_val: l.next_val,
            };
            l.store.add_template(template)
        };

        if let Some(existing_inst) = store.default_open_instance(tid) {
            return Ok(existing_inst);
        }
        let num_caps = store.template(tid).capture_names.len();
        let num_params = store.template(tid).param_names.len();
        Ok(store.materialize(crate::ir::types::SpecializationKey {
            template: tid,
            capture_constraints: vec![Value::UniversalSet; num_caps],
            arg_constraints: vec![Value::UniversalSet; num_params],
            registry_mode: crate::ir::types::RegistryMode::Open {
                revision: (0, 0, 0, false),
            },
        }))
    }

    /// Lowers a standalone expression into an uncached [`TemplateId`] for IR-based queries.
    pub fn lower_expr_uncached(
        store: &mut IrStore,
        capture_names: &[String],
        param_names: &[String],
        expr: &Expr,
    ) -> Result<TemplateId, LowerError> {
        let mut l = Lowerer::new(store);
        l.scopes.push(HashMap::new());
        for cap_name in capture_names {
            let v = l.alloc_val();
            l.blocks[0].params.push(BlockParam {
                val: v,
                name: Some(cap_name.clone()),
                declared_constraint: None,
            });
            l.bind_var(
                cap_name.clone(),
                VarInfo {
                    val: v,
                    is_mut: false,
                    is_final: false,
                    declared_constraint: None,
                },
            );
        }
        for p_name in param_names {
            let v = l.alloc_val();
            l.blocks[0].params.push(BlockParam {
                val: v,
                name: Some(p_name.clone()),
                declared_constraint: None,
            });
            l.bind_var(
                p_name.clone(),
                VarInfo {
                    val: v,
                    is_mut: false,
                    is_final: false,
                    declared_constraint: None,
                },
            );
        }
        let val = l.lower_value_expr(expr)?;
        if !l.terminated {
            l.terminate(Terminator::Return(Some(val)));
        }
        let template = Template {
            id: TemplateId(0),
            name: "<expr>".to_string(),
            origin: None,
            capture_names: capture_names.to_vec(),
            param_names: param_names.to_vec(),
            param_order: Vec::new(),
            lexical_finals: Rc::new(std::collections::BTreeSet::new()),
            declared_param_constraints: BTreeMap::new(),
            declared_result_constraint: None,
            blocks: l.blocks,
            next_val: l.next_val,
        };
        Ok(l.store.add_template_uncached(template))
    }

    fn new(store: &'a mut IrStore) -> Self {
        let entry = BasicBlock {
            id: BlockId(0),
            params: Vec::new(),
            insts: Vec::new(),
            term: Terminator::Unreachable,
            is_loop_header: false,
        };
        Self {
            store,
            blocks: vec![entry],
            cur_bb: BlockId(0),
            next_val: 0,
            scopes: Vec::new(),
            targets: Vec::new(),
            result_constraint_val: None,
            dependent_result: None,
            has_result_constraint: false,
            top_level_globals: false,
            terminated: false,
            stability_depth: 0,
            inherited_finals: BTreeSet::new(),
        }
    }

    fn alloc_val(&mut self) -> ValId {
        let v = ValId(self.next_val);
        self.next_val += 1;
        v
    }

    fn emit_return_constraint_check(&mut self, val: ValId, span: Option<Span>, context: &str) {
        if let Some(rc_id) = self.result_constraint_val {
            self.emit_void(
                Op::Guard(GuardOp::Belongs {
                    val,
                    set: rc_id,
                    stable_required: true,
                    context: context.to_string(),
                }),
                span,
            );
        } else if let Some(dep) = self.dependent_result.clone() {
            let dep_fn = self.emit(Op::Const(Value::Computation(dep.computation)), span);
            let rc_id = self.emit(
                Op::DynamicCall {
                    callee: dep_fn,
                    unnamed: Vec::new(),
                    named: dep.args,
                    belongs_range_receiver: None,
                    pure_eval: true,
                },
                span,
            );
            self.emit_void(Op::Guard(GuardOp::Value { val: rc_id }), span);
            self.emit_void(Op::Guard(GuardOp::RequireSet { val: rc_id }), span);
            self.emit_void(
                Op::Guard(GuardOp::Belongs {
                    val,
                    set: rc_id,
                    stable_required: true,
                    context: context.to_string(),
                }),
                span,
            );
        }
    }

    fn new_block(&mut self, is_loop_header: bool) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(BasicBlock {
            id,
            params: Vec::new(),
            insts: Vec::new(),
            term: Terminator::Unreachable,
            is_loop_header,
        });
        id
    }

    fn switch_to(&mut self, bb: BlockId) {
        self.cur_bb = bb;
        self.terminated = false;
    }

    fn emit(&mut self, op: Op, span: Option<Span>) -> ValId {
        let res = self.alloc_val();
        if !self.terminated {
            self.blocks[self.cur_bb.0 as usize].insts.push(Inst {
                result: Some(res),
                span,
                op,
            });
        }
        res
    }

    fn emit_void(&mut self, op: Op, span: Option<Span>) {
        if !self.terminated {
            self.blocks[self.cur_bb.0 as usize].insts.push(Inst {
                result: None,
                span,
                op,
            });
        }
    }

    fn terminate(&mut self, term: Terminator) {
        if !self.terminated {
            self.blocks[self.cur_bb.0 as usize].term = term;
            self.terminated = true;
        }
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn bind_var(&mut self, name: String, info: VarInfo) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name, info);
        }
    }

    fn lookup_var(&self, name: &str) -> Option<&VarInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(info) = scope.get(name) {
                return Some(info);
            }
        }
        None
    }

    fn set_var_val(&mut self, name: &str, new_val: ValId) -> bool {
        for scope in self.scopes.iter_mut().rev() {
            if let Some(info) = scope.get_mut(name) {
                info.val = new_val;
                return true;
            }
        }
        false
    }

    fn set_var_val_at(&mut self, scope_depth: usize, name: &str, new_val: ValId) -> bool {
        if let Some(scope) = self.scopes.get_mut(scope_depth) {
            if let Some(info) = scope.get_mut(name) {
                info.val = new_val;
                return true;
            }
        }
        false
    }

    /// Snapshot of all currently visible `mut` variables (by `(scope_depth, name)`) and their current `ValId`s.
    fn snapshot_mut_vars(&self) -> Vec<CarriedVar> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (scope_depth, scope) in self.scopes.iter().enumerate().rev() {
            for (name, info) in scope {
                if seen.insert(name.clone()) && info.is_mut {
                    out.push(CarriedVar {
                        scope_depth,
                        name: name.clone(),
                        val: info.val,
                        declared_constraint: info.declared_constraint,
                    });
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn restore_mut_vars(&mut self, snap: &[CarriedVar]) {
        for cv in snap {
            self.set_var_val_at(cv.scope_depth, &cv.name, cv.val);
        }
    }

    fn current_vals_for(&self, vars: &[(usize, String)]) -> Vec<ValId> {
        vars.iter()
            .map(|(depth, name)| {
                self.scopes
                    .get(*depth)
                    .and_then(|s| s.get(name))
                    .expect("carried mut var must remain in scope")
                    .val
            })
            .collect()
    }

    fn current_local_finals(&self) -> Vec<String> {
        let mut finals = self.inherited_finals.clone();
        for scope in &self.scopes {
            for (name, info) in scope {
                if info.is_final {
                    finals.insert(name.clone());
                }
            }
        }
        finals.into_iter().collect()
    }

    fn check_label(&mut self, label: Option<&str>, span: Span) {
        if let Some(lbl) = label {
            if lbl.starts_with('_') {
                self.emit_void(
                    Op::CheckLabel {
                        label: lbl.to_string(),
                    },
                    Some(span),
                );
            }
        }
    }

    fn emit_stability_merges(&mut self, count: usize, span: Span) {
        for _ in 0..count {
            self.emit_void(Op::StabilityMergeTop, Some(span));
        }
    }

    fn lower_captures(&mut self, names: &[String], span: Span) -> Vec<(String, ValId)> {
        let mut out = Vec::with_capacity(names.len());
        for fv in names {
            let v = if let Some(info) = self.lookup_var(fv) {
                info.val
            } else {
                self.emit(Op::LoadGlobal(fv.clone()), Some(span))
            };
            out.push((fv.clone(), v));
        }
        out
    }

    fn lower_predicate(&mut self, clause: &ast::PredicateClause) -> IrPredicate {
        let captures = self.lower_captures(&clause.free_vars, clause.span);
        IrPredicate {
            clause: Rc::new(clause.clone()),
            captures,
            local_finals: self.current_local_finals(),
        }
    }

    fn lower_result_clause(
        &mut self,
        rc: &ast::ResultClause,
    ) -> Result<IrResultClause, LowerError> {
        if !rc.dependent {
            let v = self.lower_value_expr(&rc.expr)?;
            self.emit_void(
                Op::Guard(GuardOp::RequireSet { val: v }),
                Some(rc.expr.span),
            );
            Ok(IrResultClause::Fixed(v))
        } else {
            let captures = self.lower_captures(&rc.captures, rc.span);
            Ok(IrResultClause::Dependent {
                clause: Rc::new(rc.clone()),
                captures,
                local_finals: self.current_local_finals(),
            })
        }
    }

    fn check_local_decl(&mut self, name: &str, span: Span) -> bool {
        if self.inherited_finals.contains(name)
            || self.lookup_var(name).is_some_and(|info| info.is_final)
        {
            self.emit_void(
                Op::TrapError {
                    message: format!("cannot shadow `final` binding `{name}`"),
                },
                Some(span),
            );
            self.terminate(Terminator::Unreachable);
            return false;
        }
        self.emit_void(
            Op::CheckDecl {
                name: name.to_string(),
            },
            Some(span),
        );
        true
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<Option<ValId>, LowerError> {
        if self.terminated {
            return Ok(None);
        }
        match &stmt.kind {
            StmtKind::Let {
                modifiers,
                name,
                constraint,
                init,
            } => {
                let is_top_global = self.top_level_globals && self.scopes.len() == 1;
                if !self.check_local_decl(name, stmt.span) {
                    return Ok(None);
                }
                let c_val = match constraint {
                    Some(c_expr) => {
                        let cv = self.lower_value_expr(c_expr)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        self.emit_void(
                            Op::Guard(GuardOp::RequireSet { val: cv }),
                            Some(c_expr.span),
                        );
                        Some(cv)
                    }
                    None => None,
                };
                let init_val = self.lower_value_expr(init)?;
                if self.terminated {
                    return Ok(None);
                }
                if let Some(cv) = c_val {
                    self.emit_void(
                        Op::Guard(GuardOp::Belongs {
                            val: init_val,
                            set: cv,
                            stable_required: true,
                            context: format!("let {name}"),
                        }),
                        Some(stmt.span),
                    );
                }
                if is_top_global {
                    self.emit_void(
                        Op::DefineGlobal {
                            name: name.clone(),
                            value: init_val,
                            constraint: c_val,
                            is_mut: modifiers.is_mut,
                            is_final: modifiers.is_final,
                            is_pub: modifiers.is_pub,
                        },
                        Some(stmt.span),
                    );
                } else {
                    self.bind_var(
                        name.clone(),
                        VarInfo {
                            val: init_val,
                            is_mut: modifiers.is_mut,
                            is_final: modifiers.is_final,
                            declared_constraint: c_val,
                        },
                    );
                }
                Ok(None)
            }

            StmtKind::LetDestructure {
                modifiers,
                items,
                init,
            } => {
                let mut seen_locals = BTreeSet::new();
                for item in items {
                    if !seen_locals.insert(item.local.clone()) {
                        self.emit_void(
                            Op::TrapError {
                                message: format!(
                                    "duplicate binding `{}` in destructuring `let`",
                                    item.local
                                ),
                            },
                            Some(item.span),
                        );
                        self.terminate(Terminator::Unreachable);
                        return Ok(None);
                    }
                }
                let is_top_global = self.top_level_globals && self.scopes.len() == 1;
                for item in items {
                    if !self.check_local_decl(&item.local, item.span) {
                        return Ok(None);
                    }
                }
                let mut constraints = Vec::with_capacity(items.len());
                for item in items {
                    let cv = match &item.constraint {
                        Some(c_expr) => {
                            let v = self.lower_value_expr(c_expr)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            self.emit_void(
                                Op::Guard(GuardOp::RequireSet { val: v }),
                                Some(c_expr.span),
                            );
                            Some(v)
                        }
                        None => None,
                    };
                    constraints.push(cv);
                }
                let init_val = self.lower_value_expr(init)?;
                if self.terminated {
                    return Ok(None);
                }
                let mut extracted = Vec::with_capacity(items.len());
                for (item, cv) in items.iter().zip(constraints) {
                    self.emit_void(
                        Op::Guard(GuardOp::HasField {
                            obj: init_val,
                            field: item.src.clone(),
                            allow_trait: false,
                            allow_enum: true,
                        }),
                        Some(item.span),
                    );
                    let fv = self.emit(
                        Op::GetField {
                            obj: init_val,
                            field: item.src.clone(),
                        },
                        Some(item.span),
                    );
                    if let Some(c) = cv {
                        self.emit_void(
                            Op::Guard(GuardOp::Belongs {
                                val: fv,
                                set: c,
                                stable_required: true,
                                context: format!("let {}", item.local),
                            }),
                            Some(item.span),
                        );
                    }
                    extracted.push((item.local.clone(), fv, item.is_mut, cv, item.span));
                }
                for (local, fv, is_mut, cv, item_span) in extracted {
                    if is_top_global {
                        self.emit_void(
                            Op::DefineGlobal {
                                name: local,
                                value: fv,
                                constraint: cv,
                                is_mut,
                                is_final: modifiers.is_final,
                                is_pub: modifiers.is_pub,
                            },
                            Some(item_span),
                        );
                    } else {
                        self.bind_var(
                            local,
                            VarInfo {
                                val: fv,
                                is_mut,
                                is_final: modifiers.is_final,
                                declared_constraint: cv,
                            },
                        );
                    }
                }
                Ok(None)
            }

            StmtKind::Assign {
                target,
                path,
                op,
                value,
            } => {
                if let Some(info) = self.lookup_var(target).cloned() {
                    if !info.is_mut {
                        self.emit_void(
                            Op::TrapError {
                                message: format!("cannot assign to immutable binding `{target}`"),
                            },
                            Some(stmt.span),
                        );
                        self.terminate(Terminator::Unreachable);
                        return Ok(None);
                    }
                    let new_val = if path.is_empty() {
                        let rhs = self.lower_value_expr(value)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        match op {
                            None => rhs,
                            Some(bin_op) => {
                                self.emit_binary_op(*bin_op, info.val, rhs, stmt.span)?
                            }
                        }
                    } else {
                        self.lower_path_update(info.val, path, *op, value, stmt.span)?
                    };
                    if self.terminated {
                        return Ok(None);
                    }
                    if let Some(cv) = info.declared_constraint {
                        self.emit_void(
                            Op::Guard(GuardOp::Belongs {
                                val: new_val,
                                set: cv,
                                stable_required: true,
                                context: format!("assign {target}"),
                            }),
                            Some(stmt.span),
                        );
                    }
                    self.set_var_val(target, new_val);
                    return Ok(None);
                }

                if self.top_level_globals {
                    self.emit_void(
                        Op::CheckGlobalMut {
                            name: target.clone(),
                        },
                        Some(stmt.span),
                    );
                    let new_val = if path.is_empty() {
                        match op {
                            None => {
                                let rhs = self.lower_value_expr(value)?;
                                if self.terminated {
                                    return Ok(None);
                                }
                                rhs
                            }
                            Some(bin_op) => {
                                let cur_val =
                                    self.emit(Op::LoadGlobal(target.clone()), Some(stmt.span));
                                let rhs = self.lower_value_expr(value)?;
                                if self.terminated {
                                    return Ok(None);
                                }
                                self.emit_binary_op(*bin_op, cur_val, rhs, stmt.span)?
                            }
                        }
                    } else {
                        let cur_val = self.emit(Op::LoadGlobal(target.clone()), Some(stmt.span));
                        self.lower_path_update(cur_val, path, *op, value, stmt.span)?
                    };
                    if self.terminated {
                        return Ok(None);
                    }
                    self.emit_void(
                        Op::StoreGlobal {
                            name: target.clone(),
                            value: new_val,
                        },
                        Some(stmt.span),
                    );
                    return Ok(None);
                }

                self.emit_void(
                    Op::TrapError {
                        message: format!(
                            "assignment to undefined or non-local variable `{target}`"
                        ),
                    },
                    Some(stmt.span),
                );
                self.terminate(Terminator::Unreachable);
                Ok(None)
            }

            StmtKind::Expr(expr) => self.lower_expr(expr),

            StmtKind::Block { label, entries } => {
                if label.is_some() {
                    return self.lower_do_block(label.as_deref(), None, entries, None, stmt.span);
                }
                self.push_scope();
                for s in entries {
                    if self.terminated {
                        break;
                    }
                    let _ = self.lower_stmt(s)?;
                }
                self.pop_scope();
                Ok(None)
            }

            StmtKind::If {
                cond,
                then_branch,
                else_branch,
            } => {
                let cond_val = self.lower_value_expr(cond)?;
                if self.terminated {
                    return Ok(None);
                }
                self.emit_void(
                    Op::Guard(GuardOp::RequireBool { val: cond_val }),
                    Some(cond.span),
                );
                let snap = self.snapshot_mut_vars();
                let carried_vars: Vec<(usize, String)> = snap
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();

                let then_bb = self.new_block(false);
                let else_bb = self.new_block(false);
                let join_bb = self.new_block(false);

                self.terminate(Terminator::Branch {
                    cond: cond_val,
                    then_bb,
                    then_args: Vec::new(),
                    else_bb,
                    else_args: Vec::new(),
                });

                // Then branch
                self.switch_to(then_bb);
                self.push_scope();
                let _ = self.lower_stmt(then_branch)?;
                self.pop_scope();
                let then_falls_through = !self.terminated;
                if then_falls_through {
                    let vals = self.current_vals_for(&carried_vars);
                    self.terminate(Terminator::Jump {
                        target: join_bb,
                        args: vals,
                    });
                }

                // Else branch
                self.restore_mut_vars(&snap);
                self.switch_to(else_bb);
                if let Some(el) = else_branch {
                    self.push_scope();
                    let _ = self.lower_stmt(el)?;
                    self.pop_scope();
                }
                let else_falls_through = !self.terminated;
                if else_falls_through {
                    let vals = self.current_vals_for(&carried_vars);
                    self.terminate(Terminator::Jump {
                        target: join_bb,
                        args: vals,
                    });
                }

                // Join block
                if !then_falls_through && !else_falls_through {
                    self.terminated = true;
                    return Ok(None);
                }
                self.switch_to(join_bb);
                for cv in &snap {
                    let pv = self.alloc_val();
                    self.blocks[join_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                Ok(None)
            }

            StmtKind::While { label, cond, body } => {
                self.check_label(label.as_deref(), stmt.span);
                let mut assigned = collect_assigned_vars(body);
                collect_assigned_expr(cond, &mut assigned);
                let full_snap = self.snapshot_mut_vars();
                let carried: Vec<CarriedVar> = full_snap
                    .iter()
                    .filter(|cv| assigned.contains(&cv.name))
                    .cloned()
                    .collect();
                let carried_vars: Vec<(usize, String)> = carried
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();
                let init_args: Vec<ValId> = carried.iter().map(|cv| cv.val).collect();

                let header_bb = self.new_block(true);
                let body_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                // Populate header block params with declared_constraint for loop-header widening.
                let mut header_vals = Vec::with_capacity(carried.len());
                for cv in &carried {
                    let pv = self.alloc_val();
                    self.blocks[header_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    header_vals.push(pv);
                }

                self.terminate(Terminator::Jump {
                    target: header_bb,
                    args: init_args,
                });

                // Header block
                self.targets.push(ControlTarget::Loop {
                    label: label.clone(),
                    continue_bb: header_bb,
                    break_bb: exit_bb,
                    carried_vars: carried_vars.clone(),
                    stability_depth: self.stability_depth,
                });
                self.switch_to(header_bb);
                for (cv, hv) in carried.iter().zip(&header_vals) {
                    self.set_var_val_at(cv.scope_depth, &cv.name, *hv);
                }
                let cond_val = self.lower_value_expr(cond)?;
                if !self.terminated {
                    self.emit_void(
                        Op::Guard(GuardOp::RequireBool { val: cond_val }),
                        Some(cond.span),
                    );
                    let header_exit_args = self.current_vals_for(&carried_vars);
                    self.terminate(Terminator::Branch {
                        cond: cond_val,
                        then_bb: body_bb,
                        then_args: Vec::new(),
                        else_bb: exit_bb,
                        else_args: header_exit_args,
                    });

                    // Body block
                    self.switch_to(body_bb);
                    self.push_scope();
                    let _ = self.lower_stmt(body)?;
                    self.pop_scope();
                    if !self.terminated {
                        let back_args = self.current_vals_for(&carried_vars);
                        self.terminate(Terminator::Jump {
                            target: header_bb,
                            args: back_args,
                        });
                    }
                }
                self.targets.pop();

                let exit_reachable = self.blocks.iter().any(|b| match &b.term {
                    Terminator::Jump { target, .. } => *target == exit_bb,
                    Terminator::Branch {
                        then_bb, else_bb, ..
                    } => *then_bb == exit_bb || *else_bb == exit_bb,
                    _ => false,
                });
                if !exit_reachable {
                    self.terminated = true;
                    return Ok(None);
                }

                // Exit block: restore non-carried mut vars to pre-loop values, then bind carried params.
                self.restore_mut_vars(&full_snap);
                self.switch_to(exit_bb);
                for cv in &carried {
                    let pv = self.alloc_val();
                    self.blocks[exit_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                Ok(None)
            }

            StmtKind::Match { subject, arms } => {
                let subj = self.lower_value_expr(subject)?;
                if self.terminated {
                    return Ok(None);
                }
                let snap = self.snapshot_mut_vars();
                let carried_vars: Vec<(usize, String)> = snap
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();
                let join_bb = self.new_block(false);
                let mut any_falls_through = false;
                let mut selector_diverged = false;

                for arm in arms {
                    let sel = self.lower_value_expr(&arm.selector)?;
                    if self.terminated {
                        selector_diverged = true;
                        break;
                    }
                    self.emit_void(
                        Op::Guard(GuardOp::RequireSet { val: sel }),
                        Some(arm.selector.span),
                    );
                    let cond = self.emit(
                        Op::Binary {
                            op: BinaryOp::In,
                            left: subj,
                            right: sel,
                        },
                        Some(arm.span),
                    );
                    let post_sel_snap = self.snapshot_mut_vars();
                    let arm_bb = self.new_block(false);
                    let next_bb = self.new_block(false);
                    self.terminate(Terminator::Branch {
                        cond,
                        then_bb: arm_bb,
                        then_args: Vec::new(),
                        else_bb: next_bb,
                        else_args: Vec::new(),
                    });

                    self.switch_to(arm_bb);
                    self.push_scope();
                    let _ = self.lower_stmt(&arm.body)?;
                    self.pop_scope();
                    if !self.terminated {
                        any_falls_through = true;
                        let args = self.current_vals_for(&carried_vars);
                        self.terminate(Terminator::Jump {
                            target: join_bb,
                            args,
                        });
                    }

                    self.restore_mut_vars(&post_sel_snap);
                    self.switch_to(next_bb);
                }

                if !selector_diverged {
                    // Exhaustiveness fallthrough trap (pruned when arms are statically exhaustive).
                    self.emit_void(
                        Op::TrapError {
                            message: "non-exhaustive match: no arm matched subject".to_string(),
                        },
                        Some(stmt.span),
                    );
                    self.terminate(Terminator::Unreachable);
                }

                if !any_falls_through {
                    self.terminated = true;
                    return Ok(None);
                }
                self.switch_to(join_bb);
                for cv in &snap {
                    let pv = self.alloc_val();
                    self.blocks[join_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                Ok(None)
            }

            StmtKind::For {
                label,
                var,
                check_set,
                source,
                body,
            } => {
                self.check_label(label.as_deref(), stmt.span);
                if !self.check_local_decl(var, stmt.span) {
                    return Ok(None);
                }
                let src_val = self.lower_value_expr(source)?;
                if self.terminated {
                    return Ok(None);
                }
                if *check_set {
                    self.emit_void(
                        Op::Guard(GuardOp::RequireSet { val: src_val }),
                        Some(source.span),
                    );
                }
                let cursor_init = self.emit(
                    Op::EnumStart {
                        source: src_val,
                        check_set: *check_set,
                    },
                    Some(source.span),
                );

                let assigned = collect_assigned_vars(body);
                let full_snap = self.snapshot_mut_vars();
                // Exclude any outer mut var shadowed by the immutable loop variable `var`.
                let carried: Vec<CarriedVar> = full_snap
                    .iter()
                    .filter(|cv| cv.name != *var && assigned.contains(&cv.name))
                    .cloned()
                    .collect();
                let carried_vars: Vec<(usize, String)> = carried
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();

                let header_bb = self.new_block(true);
                let body_bb = self.new_block(false);
                let latch_bb = self.new_block(false);
                let exit_bb = self.new_block(false);

                // Header block params: [cursor_cur, carried_mut_vars...]
                let cursor_cur = self.alloc_val();
                self.blocks[header_bb.0 as usize].params.push(BlockParam {
                    val: cursor_cur,
                    name: Some(format!("for_cursor_{var}")),
                    declared_constraint: None,
                });
                let mut header_mut_vals = Vec::with_capacity(carried.len());
                for cv in &carried {
                    let pv = self.alloc_val();
                    self.blocks[header_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    header_mut_vals.push(pv);
                }

                let mut init_args = Vec::with_capacity(1 + carried.len());
                init_args.push(cursor_init);
                for cv in &carried {
                    init_args.push(cv.val);
                }
                self.terminate(Terminator::Jump {
                    target: header_bb,
                    args: init_args,
                });

                // Header block: check cursor liveness.
                self.switch_to(header_bb);
                for (cv, hv) in carried.iter().zip(&header_mut_vals) {
                    self.set_var_val_at(cv.scope_depth, &cv.name, *hv);
                }
                let is_live = self.emit(
                    Op::EnumLive { cursor: cursor_cur },
                    Some(source.span),
                );
                let header_exit_args = self.current_vals_for(&carried_vars);
                self.terminate(Terminator::Branch {
                    cond: is_live,
                    then_bb: body_bb,
                    then_args: Vec::new(),
                    else_bb: exit_bb,
                    else_args: header_exit_args,
                });

                // Body block: read item, check set belonging/duplicates if `check_set`, run body.
                self.targets.push(ControlTarget::Loop {
                    label: label.clone(),
                    continue_bb: latch_bb,
                    break_bb: exit_bb,
                    carried_vars: carried_vars.clone(),
                    stability_depth: self.stability_depth,
                });
                self.switch_to(body_bb);
                let item_val = self.emit(
                    Op::EnumRead { cursor: cursor_cur },
                    Some(source.span),
                );
                if *check_set {
                    self.emit_void(
                        Op::Guard(GuardOp::EnumSetItem {
                            source: src_val,
                            item: item_val,
                            loop_id: cursor_init,
                        }),
                        Some(source.span),
                    );
                }
                self.push_scope();
                self.bind_var(
                    var.clone(),
                    VarInfo {
                        val: item_val,
                        is_mut: false,
                        is_final: false,
                        declared_constraint: None,
                    },
                );
                let _ = self.lower_stmt(body)?;
                self.pop_scope();
                if !self.terminated {
                    let latch_args = self.current_vals_for(&carried_vars);
                    self.terminate(Terminator::Jump {
                        target: latch_bb,
                        args: latch_args,
                    });
                }
                self.targets.pop();

                // Latch block: advance cursor and jump back to header.
                self.switch_to(latch_bb);
                let mut back_args = Vec::with_capacity(1 + carried.len());
                let mut latch_mut_vals = Vec::with_capacity(carried.len());
                for cv in &carried {
                    let pv = self.alloc_val();
                    self.blocks[latch_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    latch_mut_vals.push(pv);
                }
                let cursor_next = self.emit(
                    Op::EnumNext { cursor: cursor_cur },
                    Some(source.span),
                );
                back_args.push(cursor_next);
                back_args.extend(latch_mut_vals);
                self.terminate(Terminator::Jump {
                    target: header_bb,
                    args: back_args,
                });

                // Exit block: restore non-carried mut vars to pre-loop values, then bind carried params.
                self.restore_mut_vars(&full_snap);
                self.switch_to(exit_bb);
                for cv in &carried {
                    let pv = self.alloc_val();
                    self.blocks[exit_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                Ok(None)
            }

            StmtKind::Impl(imp) => {
                let trait_val = self.lower_value_expr(&imp.trait_expr)?;
                if self.terminated {
                    return Ok(None);
                }
                let target_val = self.lower_value_expr(&imp.target_expr)?;
                if self.terminated {
                    return Ok(None);
                }
                let mut entries = Vec::with_capacity(imp.entries.len());
                for entry in &imp.entries {
                    let v = self.lower_value_expr(&entry.value)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    entries.push((entry.name.clone(), v));
                }
                self.emit_void(
                    Op::ImplTrait {
                        trait_val,
                        target_val,
                        entries,
                    },
                    Some(stmt.span),
                );
                self.emit_void(Op::RegistryBarrier, Some(stmt.span));
                Ok(None)
            }
        }
    }

    fn lower_path_update(
        &mut self,
        base: ValId,
        path: &[PathSegment],
        op: Option<BinaryOp>,
        value: &Expr,
        span: Span,
    ) -> Result<ValId, LowerError> {
        enum ResolvedStep {
            Field(ValId, String),
            Index(ValId, ValId, Span),
        }

        let mut intermediates = Vec::with_capacity(path.len());
        let mut cur = base;
        for seg in path {
            match seg {
                PathSegment::Field(field) => {
                    self.emit_void(
                        Op::Guard(GuardOp::HasField {
                            obj: cur,
                            field: field.clone(),
                            allow_trait: false,
                            allow_enum: false,
                        }),
                        Some(span),
                    );
                    let next = self.emit(
                        Op::GetField {
                            obj: cur,
                            field: field.clone(),
                        },
                        Some(span),
                    );
                    intermediates.push(ResolvedStep::Field(cur, field.clone()));
                    cur = next;
                }
                PathSegment::Index(idx_expr) => {
                    let idx_val = self.lower_value_expr(idx_expr)?;
                    if self.terminated {
                        return Ok(idx_val);
                    }
                    self.emit_void(
                        Op::Guard(GuardOp::SeqIndex {
                            base: cur,
                            index: idx_val,
                        }),
                        Some(idx_expr.span),
                    );
                    let next = self.emit(
                        Op::Index {
                            base: cur,
                            index: idx_val,
                        },
                        Some(idx_expr.span),
                    );
                    intermediates.push(ResolvedStep::Index(cur, idx_val, idx_expr.span));
                    cur = next;
                }
            }
        }

        let rhs = self.lower_value_expr(value)?;
        if self.terminated {
            return Ok(rhs);
        }
        let mut rebuilt = match op {
            None => rhs,
            Some(bin_op) => self.emit_binary_op(bin_op, cur, rhs, span)?,
        };

        for step in intermediates.into_iter().rev() {
            rebuilt = match step {
                ResolvedStep::Field(parent, field) => self.emit(
                    Op::SetField {
                        base: parent,
                        field,
                        value: rebuilt,
                    },
                    Some(span),
                ),
                ResolvedStep::Index(parent, idx_val, idx_span) => self.emit(
                    Op::SetIndex {
                        base: parent,
                        index: idx_val,
                        value: rebuilt,
                    },
                    Some(idx_span),
                ),
            };
        }
        Ok(rebuilt)
    }

    fn lower_do_block(
        &mut self,
        label: Option<&str>,
        constraint: Option<&Expr>,
        entries: &[Stmt],
        tail: Option<&Expr>,
        span: Span,
    ) -> Result<Option<ValId>, LowerError> {
        self.check_label(label, span);
        let rc_val = match constraint {
            Some(c_expr) => {
                let cv = self.lower_value_expr(c_expr)?;
                if self.terminated {
                    return Ok(None);
                }
                self.emit_void(
                    Op::Guard(GuardOp::RequireSet { val: cv }),
                    Some(c_expr.span),
                );
                Some(cv)
            }
            None => None,
        };

        let snap = self.snapshot_mut_vars();
        let carried_vars: Vec<(usize, String)> = snap
            .iter()
            .map(|cv| (cv.scope_depth, cv.name.clone()))
            .collect();
        let exit_bb = self.new_block(false);

        self.targets.push(ControlTarget::DoBlock {
            label: label.map(str::to_string),
            exit_bb,
            result_constraint: rc_val,
            carried_vars: carried_vars.clone(),
            has_value_break: false,
            bare_break_blocks: Vec::new(),
            stability_depth: self.stability_depth,
        });

        self.push_scope();
        for s in entries {
            if self.terminated {
                break;
            }
            let _ = self.lower_stmt(s)?;
        }
        let mut last = None;
        if !self.terminated {
            if let Some(t) = tail {
                last = self.lower_expr(t)?;
                if self.terminated {
                    last = None;
                }
            }
        }
        self.pop_scope();

        let target = self.targets.pop().unwrap();
        let (has_value_break, bare_break_blocks) = match target {
            ControlTarget::DoBlock {
                has_value_break,
                bare_break_blocks,
                ..
            } => (has_value_break, bare_break_blocks),
            _ => (false, Vec::new()),
        };

        let produces_val = last.is_some() || has_value_break || rc_val.is_some();

        if produces_val {
            for bb_id in bare_break_blocks {
                let nv = self.alloc_val();
                self.blocks[bb_id.0 as usize].insts.push(Inst {
                    result: Some(nv),
                    span: Some(span),
                    op: Op::NoValue,
                });
                if let Terminator::Jump { args, .. } = &mut self.blocks[bb_id.0 as usize].term {
                    args.push(nv);
                }
            }
        }

        if !self.terminated {
            let mut args = self.current_vals_for(&carried_vars);
            if produces_val {
                match last {
                    Some(v) => {
                        if let Some(cv) = rc_val {
                            self.emit_void(Op::Guard(GuardOp::Value { val: v }), Some(span));
                            self.emit_void(
                                Op::Guard(GuardOp::Belongs {
                                    val: v,
                                    set: cv,
                                    stable_required: true,
                                    context: "do block result".to_string(),
                                }),
                                Some(span),
                            );
                        }
                        args.push(v);
                        self.terminate(Terminator::Jump {
                            target: exit_bb,
                            args,
                        });
                    }
                    None => {
                        if rc_val.is_some() {
                            self.emit_void(
                                Op::TrapError {
                                    message: "constrained `do` block completed without a value"
                                        .to_string(),
                                },
                                Some(span),
                            );
                            self.terminate(Terminator::Unreachable);
                        } else {
                            // Unconstrained do block with a value break: fallthrough yields NoValue.
                            let nv = self.emit(Op::NoValue, Some(span));
                            args.push(nv);
                            self.terminate(Terminator::Jump {
                                target: exit_bb,
                                args,
                            });
                        }
                    }
                }
            } else {
                self.terminate(Terminator::Jump {
                    target: exit_bb,
                    args,
                });
            }
        }

        // Check if exit_bb has any predecessors
        let exit_reachable = self.blocks.iter().any(|b| match &b.term {
            Terminator::Jump { target, .. } => *target == exit_bb,
            Terminator::Branch {
                then_bb, else_bb, ..
            } => *then_bb == exit_bb || *else_bb == exit_bb,
            _ => false,
        });
        if !exit_reachable {
            self.terminated = true;
            return Ok(None);
        }

        self.switch_to(exit_bb);
        for cv in &snap {
            let pv = self.alloc_val();
            self.blocks[exit_bb.0 as usize].params.push(BlockParam {
                val: pv,
                name: Some(cv.name.clone()),
                declared_constraint: cv.declared_constraint,
            });
            self.set_var_val_at(cv.scope_depth, &cv.name, pv);
        }
        if produces_val {
            let res_v = self.alloc_val();
            self.blocks[exit_bb.0 as usize].params.push(BlockParam {
                val: res_v,
                name: Some("do_result".to_string()),
                declared_constraint: rc_val,
            });
            Ok(Some(res_v))
        } else {
            Ok(None)
        }
    }

    fn lower_value_expr(&mut self, expr: &Expr) -> Result<ValId, LowerError> {
        if self.terminated {
            return Ok(self.alloc_val());
        }
        match self.lower_expr(expr)? {
            Some(v) => {
                if !self.terminated
                    && matches!(
                        expr.kind,
                        ExprKind::Call { .. }
                            | ExprKind::Pipe { .. }
                            | ExprKind::IfExpr { .. }
                            | ExprKind::MatchExpr { .. }
                            | ExprKind::DoBlock { .. }
                    )
                {
                    self.emit_void(Op::Guard(GuardOp::Value { val: v }), Some(expr.span));
                }
                Ok(v)
            }
            None => {
                if self.terminated {
                    // Diverging expression (e.g. return/break/panic): allocate unreachable placeholder.
                    Ok(self.alloc_val())
                } else {
                    self.emit_void(
                        Op::TrapError {
                            message:
                                "expression in value context completed normally without yielding a value"
                                    .to_string(),
                        },
                        Some(expr.span),
                    );
                    self.terminate(Terminator::Unreachable);
                    Ok(self.alloc_val())
                }
            }
        }
    }

    fn lower_expr(&mut self, expr: &Expr) -> Result<Option<ValId>, LowerError> {
        if self.terminated {
            return Ok(None);
        }
        match &expr.kind {
            ExprKind::Ident(name) => {
                if let Some(info) = self.lookup_var(name) {
                    Ok(Some(info.val))
                } else {
                    let v = self.emit(Op::LoadGlobal(name.clone()), Some(expr.span));
                    Ok(Some(v))
                }
            }

            ExprKind::IntLit(raw) => {
                let n = ChirpInt::from_decimal_str(raw)
                    .map_err(|msg| LowerError::new(msg, Some(expr.span)))?;
                Ok(Some(self.emit(Op::Const(Value::Int(n)), Some(expr.span))))
            }

            ExprKind::CharLit(c) => {
                let cp = CodePoint::from_char(*c);
                Ok(Some(self.emit(Op::Const(Value::Char(cp)), Some(expr.span))))
            }

            ExprKind::StringLit(s) => {
                let cs = ChirpString::from_str(s);
                Ok(Some(self.emit(Op::Const(Value::String(cs)), Some(expr.span))))
            }

            ExprKind::LabelSet(name) => {
                Ok(Some(self.emit(Op::MakeLabelSet(name.clone()), Some(expr.span))))
            }

            ExprKind::Unary { op, expr: inner } => {
                let v = self.lower_value_expr(inner)?;
                match op {
                    UnaryOp::Not => {
                        self.emit_void(
                            Op::Guard(GuardOp::RequireBool { val: v }),
                            Some(inner.span),
                        );
                    }
                    UnaryOp::Complement | UnaryOp::DerefSet => {
                        self.emit_void(
                            Op::Guard(GuardOp::RequireSet { val: v }),
                            Some(inner.span),
                        );
                    }
                    UnaryOp::Deref => {
                        self.emit_void(
                            Op::Guard(GuardOp::CanDeref { val: v }),
                            Some(expr.span),
                        );
                    }
                    UnaryOp::CmpLt | UnaryOp::CmpLe | UnaryOp::CmpGt | UnaryOp::CmpGe => {
                        self.emit_void(
                            Op::Guard(GuardOp::Orderable { left: v, right: v }),
                            Some(expr.span),
                        );
                    }
                    UnaryOp::Neg | UnaryOp::CmpEq | UnaryOp::CmpNe => {}
                }
                Ok(Some(self.emit(
                    Op::Unary {
                        op: *op,
                        operand: v,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::Binary { op, left, right } => {
                if *op == BinaryOp::And {
                    return self.lower_short_circuit_and(left, right, expr.span).map(Some);
                }
                if *op == BinaryOp::Or {
                    return self.lower_short_circuit_or(left, right, expr.span).map(Some);
                }
                let lv = self.lower_value_expr(left)?;
                let rv = self.lower_value_expr(right)?;
                self.emit_binary_op(*op, lv, rv, expr.span).map(Some)
            }

            ExprKind::Member { object, field } => {
                let obj = self.lower_value_expr(object)?;
                if self.terminated {
                    return Ok(None);
                }
                self.emit_void(
                    Op::Guard(GuardOp::HasField {
                        obj,
                        field: field.clone(),
                        allow_trait: true,
                        allow_enum: true,
                    }),
                    Some(expr.span),
                );
                Ok(Some(self.emit(
                    Op::GetField {
                        obj,
                        field: field.clone(),
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::Index { object, index } => {
                let base = self.lower_value_expr(object)?;
                let idx = self.lower_value_expr(index)?;
                self.emit_void(
                    Op::Guard(GuardOp::CanIndex { base, index: idx }),
                    Some(expr.span),
                );
                Ok(Some(self.emit(
                    Op::Index { base, index: idx },
                    Some(expr.span),
                )))
            }

            ExprKind::RecordLit(fields) => {
                let mut lowered = Vec::with_capacity(fields.len());
                for f in fields {
                    let v = self.lower_value_expr(&f.value)?;
                    lowered.push((f.name.clone(), v));
                }
                Ok(Some(self.emit(Op::MakeRecord(lowered), Some(expr.span))))
            }

            ExprKind::RecordUpdate { base, overrides } => {
                let bv = self.lower_value_expr(base)?;
                let mut ov = Vec::with_capacity(overrides.len());
                for f in overrides {
                    let v = self.lower_value_expr(&f.value)?;
                    ov.push((f.name.clone(), v));
                }
                Ok(Some(self.emit(
                    Op::UpdateRecord {
                        base: bv,
                        overrides: ov,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::TupleLit(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.lower_value_expr(it)?);
                }
                Ok(Some(self.emit(Op::MakeSeq(vals), Some(expr.span))))
            }

            ExprKind::EnumeratedSet(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    vals.push(self.lower_value_expr(it)?);
                }
                Ok(Some(
                    self.emit(Op::MakeEnumeratedSet(vals), Some(expr.span)),
                ))
            }

            ExprKind::Call { callee, args } => {
                // Recognize unshadowed `_promise(cond)` and `_panic(msg)` directly.
                if let ExprKind::Ident(name) = &callee.kind {
                    if self.lookup_var(name).is_none() {
                        if name == "_promise" {
                            let cond_expr = match args {
                                CallArgs::Positional { unnamed, named }
                                    if unnamed.len() == 1 && named.is_empty() =>
                                {
                                    Some(&unnamed[0])
                                }
                                CallArgs::Named(fields)
                                    if fields.len() == 1 && fields[0].name == "cond" =>
                                {
                                    Some(&fields[0].value)
                                }
                                _ => None,
                            };
                            if let Some(ce) = cond_expr {
                                if let ExprKind::Binary {
                                    op: BinaryOp::In,
                                    left,
                                    right,
                                } = &ce.kind
                                {
                                    let lv = self.lower_value_expr(left)?;
                                    let rv = self.lower_value_expr(right)?;
                                    self.emit_void(
                                        Op::Guard(GuardOp::RequireSet { val: rv }),
                                        Some(right.span),
                                    );
                                    self.emit_void(
                                        Op::Guard(GuardOp::PromiseBelongs { val: lv, set: rv }),
                                        Some(expr.span),
                                    );
                                    return Ok(None);
                                }
                                let cv = self.lower_value_expr(ce)?;
                                self.emit_void(
                                    Op::Guard(GuardOp::RequireBool { val: cv }),
                                    Some(ce.span),
                                );
                                self.emit_void(
                                    Op::Guard(GuardOp::Promise { cond: cv }),
                                    Some(expr.span),
                                );
                                return Ok(None);
                            }
                        }
                        if name == "_panic" {
                            enum PanicArg<'a> {
                                Default,
                                Expr(&'a ast::Expr),
                            }
                            let panic_arg = match args {
                                CallArgs::Positional { unnamed, named }
                                    if unnamed.is_empty() && named.is_empty() =>
                                {
                                    Some(PanicArg::Default)
                                }
                                CallArgs::Named(fields) if fields.is_empty() => {
                                    Some(PanicArg::Default)
                                }
                                CallArgs::Positional { unnamed, named }
                                    if unnamed.len() == 1 && named.is_empty() =>
                                {
                                    Some(PanicArg::Expr(&unnamed[0]))
                                }
                                CallArgs::Named(fields)
                                    if fields.len() == 1 && fields[0].name == "message" =>
                                {
                                    Some(PanicArg::Expr(&fields[0].value))
                                }
                                _ => None,
                            };
                            if let Some(arg) = panic_arg {
                                let (mv, needs_string_guard) = match arg {
                                    PanicArg::Default => (
                                        self.emit(
                                            Op::Const(Value::String(
                                                crate::model::ChirpString::from_str(
                                                    "explicit panic",
                                                ),
                                            )),
                                            Some(expr.span),
                                        ),
                                        false,
                                    ),
                                    PanicArg::Expr(me) => (self.lower_value_expr(me)?, true),
                                };
                                if !self.terminated {
                                    if needs_string_guard {
                                        let str_set = self.emit(
                                            Op::Const(Value::Nature(crate::model::Nature::String)),
                                            Some(expr.span),
                                        );
                                        self.emit_void(
                                            Op::Guard(GuardOp::Belongs {
                                                val: mv,
                                                set: str_set,
                                                stable_required: true,
                                                context: "_panic message".to_string(),
                                            }),
                                            Some(expr.span),
                                        );
                                    }
                                    self.emit_void(Op::Panic { message: mv }, Some(expr.span));
                                    self.terminate(Terminator::Unreachable);
                                }
                                return Ok(None);
                            }
                        }
                    }
                }

                let (belongs_range_receiver, callee_val) =
                    if let ExprKind::Member { object, field } = &callee.kind {
                        if field == "belongs_range" {
                            let obj_val = self.lower_value_expr(object)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            self.emit_void(
                                Op::Guard(GuardOp::HasField {
                                    obj: obj_val,
                                    field: field.clone(),
                                    allow_trait: true,
                                    allow_enum: true,
                                }),
                                Some(callee.span),
                            );
                            let cv = self.emit(
                                Op::GetField {
                                    obj: obj_val,
                                    field: field.clone(),
                                },
                                Some(callee.span),
                            );
                            (Some(obj_val), cv)
                        } else {
                            (None, self.lower_value_expr(callee)?)
                        }
                    } else {
                        (None, self.lower_value_expr(callee)?)
                    };
                if self.terminated {
                    return Ok(None);
                }
                match args {
                    CallArgs::Spread { base, overrides } => {
                        let base_val = self.lower_value_expr(base)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        let mut ov = Vec::with_capacity(overrides.len());
                        for f in overrides {
                            let v = self.lower_value_expr(&f.value)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            ov.push((f.name.clone(), v));
                        }
                        let res = self.emit(
                            Op::SpreadCall {
                                callee: callee_val,
                                base: base_val,
                                overrides: ov,
                                belongs_range_receiver,
                            },
                            Some(expr.span),
                        );
                        Ok(Some(res))
                    }
                    _ => {
                        let (unnamed, named) = self.lower_call_args(args)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        let res = self.emit(
                            Op::DynamicCall {
                                callee: callee_val,
                                unnamed,
                                named,
                                belongs_range_receiver,
                                pure_eval: false,
                            },
                            Some(expr.span),
                        );
                        Ok(Some(res))
                    }
                }
            }

            ExprKind::Pipe {
                lhs,
                callee,
                unnamed,
                named,
                ..
            } => {
                // Desugar `lhs |> callee(a, k=v)` with `lhs` evaluated first.
                let lhs_val = self.lower_value_expr(lhs)?;
                if self.terminated {
                    return Ok(None);
                }
                let (belongs_range_receiver, callee_val) =
                    if let ExprKind::Member { object, field } = &callee.kind {
                        if field == "belongs_range" {
                            let obj_val = self.lower_value_expr(object)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            self.emit_void(
                                Op::Guard(GuardOp::HasField {
                                    obj: obj_val,
                                    field: field.clone(),
                                    allow_trait: true,
                                    allow_enum: true,
                                }),
                                Some(callee.span),
                            );
                            let cv = self.emit(
                                Op::GetField {
                                    obj: obj_val,
                                    field: field.clone(),
                                },
                                Some(callee.span),
                            );
                            (Some(obj_val), cv)
                        } else {
                            (None, self.lower_value_expr(callee)?)
                        }
                    } else {
                        (None, self.lower_value_expr(callee)?)
                    };
                if self.terminated {
                    return Ok(None);
                }
                let mut all_unnamed = Vec::with_capacity(1 + unnamed.len());
                all_unnamed.push(lhs_val);
                for u in unnamed {
                    let v = self.lower_value_expr(u)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    all_unnamed.push(v);
                }
                let mut all_named = Vec::with_capacity(named.len());
                for f in named {
                    let v = self.lower_value_expr(&f.value)?;
                    if self.terminated {
                        return Ok(None);
                    }
                    all_named.push((f.name.clone(), v));
                }
                let res = self.emit(
                    Op::DynamicCall {
                        callee: callee_val,
                        unnamed: all_unnamed,
                        named: all_named,
                        belongs_range_receiver,
                        pure_eval: false,
                    },
                    Some(expr.span),
                );
                Ok(Some(res))
            }

            ExprKind::Lambda {
                origin,
                params,
                param_predicate,
                result_constraint,
                body,
                free_vars,
            } => {
                let mut param_constraints = Vec::with_capacity(params.len());
                let mut param_defaults = Vec::new();
                let mut param_order = Vec::new();
                let mut param_names = Vec::with_capacity(params.len());
                for p in params {
                    if !self.check_local_decl(&p.name, expr.span) {
                        return Ok(None);
                    }
                }
                for p in params {
                    param_names.push(p.name.clone());
                    if p.is_pos {
                        param_order.push(p.name.clone());
                    }
                    let c_val = match &p.constraint {
                        Some(ce) => {
                            let cv = self.lower_value_expr(ce)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            self.emit_void(
                                Op::Guard(GuardOp::RequireSet { val: cv }),
                                Some(ce.span),
                            );
                            Some(cv)
                        }
                        None => None,
                    };
                    param_constraints.push((p.name.clone(), c_val));
                }
                for (p, (_, c_val)) in params.iter().zip(&param_constraints) {
                    if let Some(de) = &p.default {
                        let dv = self.lower_value_expr(de)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        if let Some(cv) = *c_val {
                            self.emit_void(
                                Op::Guard(GuardOp::Belongs {
                                    val: dv,
                                    set: cv,
                                    stable_required: true,
                                    context: format!("default for parameter {}", p.name),
                                }),
                                Some(de.span),
                            );
                        }
                        param_defaults.push((p.name.clone(), dv));
                    }
                }

                let lowered_pred = param_predicate
                    .as_ref()
                    .map(|p| self.lower_predicate(p));

                let rc_val = match result_constraint {
                    Some(rc) => Some(self.lower_result_clause(rc)?),
                    None => None,
                };

                let cap_vals = self.lower_captures(free_vars, expr.span);
                let cap_names: Vec<String> = cap_vals.iter().map(|(k, _)| k.clone()).collect();

                let local_finals = self.current_local_finals();
                // Lower the lambda body into its own Template (if not already lowered for this origin).
                if self.store.template_for_origin(*origin).is_none() {
                    let mut child = Lowerer::new(self.store);
                    child.inherited_finals = local_finals.iter().cloned().collect();
                    child.scopes.push(HashMap::new());
                    child.has_result_constraint = result_constraint.is_some();
                    for cn in &cap_names {
                        let v = child.alloc_val();
                        child.blocks[0].params.push(BlockParam {
                            val: v,
                            name: Some(cn.clone()),
                            declared_constraint: None,
                        });
                        child.bind_var(
                            cn.clone(),
                            VarInfo {
                                val: v,
                                is_mut: false,
                                is_final: false,
                                declared_constraint: None,
                            },
                        );
                    }
                    for pn in &param_names {
                        let v = child.alloc_val();
                        child.blocks[0].params.push(BlockParam {
                            val: v,
                            name: Some(pn.clone()),
                            declared_constraint: None,
                        });
                        child.bind_var(
                            pn.clone(),
                            VarInfo {
                                val: v,
                                is_mut: false,
                                is_final: false,
                                declared_constraint: None,
                            },
                        );
                    }
                    let body_val = child.lower_stmt(body)?;
                    if !child.terminated {
                        child.terminate(Terminator::Return(body_val));
                    }
                    let tpl = Template {
                        id: TemplateId(0),
                        name: format!(
                            "lambda_{}",
                            match origin {
                                OriginId::Ast { node, .. } => *node,
                                _ => 0,
                            }
                        ),
                        origin: Some(*origin),
                        capture_names: cap_names,
                        param_names,
                        param_order: param_order.clone(),
                        lexical_finals: Rc::new(local_finals.iter().cloned().collect()),
                        declared_param_constraints: BTreeMap::new(),
                        declared_result_constraint: None,
                        blocks: child.blocks,
                        next_val: child.next_val,
                    };
                    let num_caps = tpl.capture_names.len();
                    let num_params = tpl.param_names.len();
                    let new_tid = child.store.add_template(tpl);
                    if child.store.instances_of(new_tid).is_empty() {
                        let key = crate::ir::types::SpecializationKey {
                            template: new_tid,
                            capture_constraints: vec![Value::UniversalSet; num_caps],
                            arg_constraints: vec![Value::UniversalSet; num_params],
                            registry_mode: crate::ir::types::RegistryMode::Open {
                                revision: (0, 0, 0, false),
                            },
                        };
                        child.store.materialize(key);
                    }
                }

                let res = self.emit(
                    Op::MakeClosure {
                        origin: *origin,
                        captures: cap_vals,
                        local_finals,
                        param_constraints,
                        param_defaults,
                        param_order,
                        param_predicate: lowered_pred,
                        result_constraint: rc_val,
                        body: Rc::new((**body).clone()),
                    },
                    Some(expr.span),
                );
                Ok(Some(res))
            }

            ExprKind::EnumDef { origin, symbols } => Ok(Some(self.emit(
                Op::MakeEnum {
                    origin: *origin,
                    symbols: symbols.clone(),
                },
                Some(expr.span),
            ))),

            ExprKind::TupleShapeExpr(items) => {
                let mut vals = Vec::with_capacity(items.len());
                for it in items {
                    let v = self.lower_value_expr(it)?;
                    self.emit_void(Op::Guard(GuardOp::RequireSet { val: v }), Some(it.span));
                    vals.push(v);
                }
                Ok(Some(self.emit(Op::MakeTupleShape(vals), Some(expr.span))))
            }

            ExprKind::ShapeExpr { fields, predicate } => {
                let mut lowered_fields = Vec::with_capacity(fields.len());
                for f in fields {
                    let cv = self.lower_value_expr(&f.constraint)?;
                    self.emit_void(
                        Op::Guard(GuardOp::RequireSet { val: cv }),
                        Some(f.constraint.span),
                    );
                    lowered_fields.push((f.name.clone(), cv));
                }
                let lowered_pred = predicate.as_ref().map(|p| self.lower_predicate(p));
                Ok(Some(self.emit(
                    Op::MakeShape {
                        fields: lowered_fields,
                        predicate: lowered_pred,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::PredicateSet {
                var,
                domain,
                predicate,
            } => {
                if !self.check_local_decl(var, expr.span) {
                    return Ok(None);
                }
                let dom_val = match domain {
                    Some(d) => {
                        let dv = self.lower_value_expr(d)?;
                        self.emit_void(Op::Guard(GuardOp::RequireSet { val: dv }), Some(d.span));
                        Some(dv)
                    }
                    None => None,
                };
                let lowered_pred = self.lower_predicate(predicate);
                Ok(Some(self.emit(
                    Op::MakePredicateSet {
                        var: var.clone(),
                        domain: dom_val,
                        predicate: lowered_pred,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::StructDef {
                origin,
                slots,
                predicate,
            } => {
                // Pass 1: evaluate all slot constraints in order.
                let mut constraints = Vec::with_capacity(slots.len());
                for s in slots {
                    let cv = self.lower_value_expr(&s.constraint)?;
                    self.emit_void(
                        Op::Guard(GuardOp::RequireSet { val: cv }),
                        Some(s.constraint.span),
                    );
                    constraints.push(cv);
                }
                // Pass 2: evaluate all slot defaults in order and guard belonging.
                let mut lowered_slots = Vec::with_capacity(slots.len());
                for (s, cv) in slots.iter().zip(constraints) {
                    let dv = match &s.default {
                        Some(de) => {
                            let d = self.lower_value_expr(de)?;
                            self.emit_void(
                                Op::Guard(GuardOp::Belongs {
                                    val: d,
                                    set: cv,
                                    stable_required: true,
                                    context: format!("default for struct slot {}", s.name),
                                }),
                                Some(de.span),
                            );
                            Some(d)
                        }
                        None => None,
                    };
                    lowered_slots.push(IrStructSlot {
                        name: s.name.clone(),
                        is_pos: s.is_pos,
                        constraint: cv,
                        default: dv,
                    });
                }
                let lowered_pred = predicate.as_ref().map(|p| self.lower_predicate(p));
                Ok(Some(self.emit(
                    Op::MakeStruct {
                        origin: *origin,
                        slots: lowered_slots,
                        predicate: lowered_pred,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::TraitDef(td) => {
                if self
                    .lookup_var(&td.self_param)
                    .is_some_and(|info| info.is_final)
                {
                    self.emit_void(
                        Op::TrapError {
                            message: format!("cannot shadow `final` binding `{}`", td.self_param),
                        },
                        Some(expr.span),
                    );
                    self.terminate(Terminator::Unreachable);
                    return Ok(None);
                }
                let captures = self.lower_captures(&td.free_vars, expr.span);
                let local_finals = self.current_local_finals();
                Ok(Some(self.emit(
                    Op::MakeTrait {
                        def: Rc::new((**td).clone()),
                        captures,
                        local_finals,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::ParamSpace {
                params,
                param_predicate,
                ..
            } => {
                // Pass 1: evaluate all parameter constraints in order.
                let mut constraints = Vec::with_capacity(params.len());
                for p in params {
                    let cv = match &p.constraint {
                        Some(ce) => {
                            let c = self.lower_value_expr(ce)?;
                            self.emit_void(
                                Op::Guard(GuardOp::RequireSet { val: c }),
                                Some(ce.span),
                            );
                            Some(c)
                        }
                        None => None,
                    };
                    constraints.push(cv);
                }
                // Pass 2: evaluate all parameter defaults in order and guard belonging.
                let mut lowered_params = Vec::with_capacity(params.len());
                for (p, cv) in params.iter().zip(constraints) {
                    let dv = match &p.default {
                        Some(de) => {
                            let d = self.lower_value_expr(de)?;
                            if let Some(c) = cv {
                                self.emit_void(
                                    Op::Guard(GuardOp::Belongs {
                                        val: d,
                                        set: c,
                                        stable_required: true,
                                        context: format!("default for parameter {}", p.name),
                                    }),
                                    Some(de.span),
                                );
                            }
                            Some(d)
                        }
                        None => None,
                    };
                    lowered_params.push(IrParamSpec {
                        name: p.name.clone(),
                        is_pos: p.is_pos,
                        constraint: cv,
                        default: dv,
                    });
                }
                let lowered_pred = param_predicate
                    .as_ref()
                    .map(|p| self.lower_predicate(p));
                Ok(Some(self.emit(
                    Op::MakeParamSpace {
                        params: lowered_params,
                        predicate: lowered_pred,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::SignatureArrow { lhs, rhs } => {
                let ps_val = self.lower_value_expr(lhs)?;
                let ir_rc = self.lower_result_clause(rhs)?;
                Ok(Some(self.emit(
                    Op::MakeSignature {
                        param_space: ps_val,
                        result: Some(ir_rc),
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::ProcedureSignature { params } => {
                let ps_val = self.lower_value_expr(params)?;
                Ok(Some(self.emit(
                    Op::MakeSignature {
                        param_space: ps_val,
                        result: None,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::Mutual(md) => {
                let captures = self.lower_captures(&md.free_vars, expr.span);
                let local_finals = self.current_local_finals();
                Ok(Some(self.emit(
                    Op::MakeMutual {
                        def: Rc::new((**md).clone()),
                        captures,
                        local_finals,
                    },
                    Some(expr.span),
                )))
            }

            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let cond_val = self.lower_value_expr(cond)?;
                if self.terminated {
                    return Ok(None);
                }
                self.emit_void(
                    Op::Guard(GuardOp::RequireBool { val: cond_val }),
                    Some(cond.span),
                );
                let snap = self.snapshot_mut_vars();
                let carried_vars: Vec<(usize, String)> = snap
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();

                let then_bb = self.new_block(false);
                let else_bb = self.new_block(false);
                let join_bb = self.new_block(false);

                self.terminate(Terminator::Branch {
                    cond: cond_val,
                    then_bb,
                    then_args: Vec::new(),
                    else_bb,
                    else_args: Vec::new(),
                });

                // Then
                self.switch_to(then_bb);
                let tv_opt = self.lower_expr(then_expr)?;
                let then_ok = !self.terminated;
                if then_ok {
                    let tv = match tv_opt {
                        Some(v) => v,
                        None => self.emit(Op::NoValue, Some(then_expr.span)),
                    };
                    let mut args = self.current_vals_for(&carried_vars);
                    args.push(tv);
                    self.terminate(Terminator::Jump {
                        target: join_bb,
                        args,
                    });
                }

                // Else
                self.restore_mut_vars(&snap);
                self.switch_to(else_bb);
                let ev_opt = self.lower_expr(else_expr)?;
                let else_ok = !self.terminated;
                if else_ok {
                    let ev = match ev_opt {
                        Some(v) => v,
                        None => self.emit(Op::NoValue, Some(else_expr.span)),
                    };
                    let mut args = self.current_vals_for(&carried_vars);
                    args.push(ev);
                    self.terminate(Terminator::Jump {
                        target: join_bb,
                        args,
                    });
                }

                if !then_ok && !else_ok {
                    self.terminated = true;
                    return Ok(None);
                }

                self.switch_to(join_bb);
                for cv in &snap {
                    let pv = self.alloc_val();
                    self.blocks[join_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                let res = self.alloc_val();
                self.blocks[join_bb.0 as usize].params.push(BlockParam {
                    val: res,
                    name: Some("if_res".to_string()),
                    declared_constraint: None,
                });
                Ok(Some(res))
            }

            ExprKind::MatchExpr { subject, arms } => {
                let subj = self.lower_value_expr(subject)?;
                if self.terminated {
                    return Ok(None);
                }
                let snap = self.snapshot_mut_vars();
                let carried_vars: Vec<(usize, String)> = snap
                    .iter()
                    .map(|cv| (cv.scope_depth, cv.name.clone()))
                    .collect();
                let join_bb = self.new_block(false);
                let mut any_ok = false;
                let mut selector_diverged = false;

                for arm in arms {
                    let sel = self.lower_value_expr(&arm.selector)?;
                    if self.terminated {
                        selector_diverged = true;
                        break;
                    }
                    self.emit_void(
                        Op::Guard(GuardOp::RequireSet { val: sel }),
                        Some(arm.selector.span),
                    );
                    let cond = self.emit(
                        Op::Binary {
                            op: BinaryOp::In,
                            left: subj,
                            right: sel,
                        },
                        Some(arm.span),
                    );
                    let post_sel_snap = self.snapshot_mut_vars();
                    let arm_bb = self.new_block(false);
                    let next_bb = self.new_block(false);
                    self.terminate(Terminator::Branch {
                        cond,
                        then_bb: arm_bb,
                        then_args: Vec::new(),
                        else_bb: next_bb,
                        else_args: Vec::new(),
                    });

                    self.switch_to(arm_bb);
                    let av_opt = self.lower_expr(&arm.body)?;
                    if !self.terminated {
                        let av = match av_opt {
                            Some(v) => v,
                            None => self.emit(Op::NoValue, Some(arm.body.span)),
                        };
                        any_ok = true;
                        let mut args = self.current_vals_for(&carried_vars);
                        args.push(av);
                        self.terminate(Terminator::Jump {
                            target: join_bb,
                            args,
                        });
                    }

                    self.restore_mut_vars(&post_sel_snap);
                    self.switch_to(next_bb);
                }

                if !selector_diverged {
                    self.emit_void(
                        Op::TrapError {
                            message: "non-exhaustive match: no arm matched subject".to_string(),
                        },
                        Some(expr.span),
                    );
                    self.terminate(Terminator::Unreachable);
                }

                if !any_ok {
                    self.terminated = true;
                    return Ok(None);
                }

                self.switch_to(join_bb);
                for cv in &snap {
                    let pv = self.alloc_val();
                    self.blocks[join_bb.0 as usize].params.push(BlockParam {
                        val: pv,
                        name: Some(cv.name.clone()),
                        declared_constraint: cv.declared_constraint,
                    });
                    self.set_var_val_at(cv.scope_depth, &cv.name, pv);
                }
                let res = self.alloc_val();
                self.blocks[join_bb.0 as usize].params.push(BlockParam {
                    val: res,
                    name: Some("match_res".to_string()),
                    declared_constraint: None,
                });
                Ok(Some(res))
            }

            ExprKind::DoBlock {
                label,
                constraint,
                entries,
                tail,
            } => self.lower_do_block(
                label.as_deref(),
                constraint.as_deref(),
                entries,
                tail.as_deref(),
                expr.span,
            ),

            ExprKind::Return { value } => {
                match value {
                    Some(ve) => {
                        let v = self.lower_value_expr(ve)?;
                        if self.terminated {
                            return Ok(None);
                        }
                        self.emit_return_constraint_check(v, Some(expr.span), "return");
                        self.emit_stability_merges(self.stability_depth, expr.span);
                        self.terminate(Terminator::Return(Some(v)));
                    }
                    None => {
                        if self.result_constraint_val.is_some() || self.has_result_constraint {
                            self.emit_void(
                                Op::TrapError {
                                    message: "bare `return` in result-constrained lambda"
                                        .to_string(),
                                },
                                Some(expr.span),
                            );
                            self.terminate(Terminator::Unreachable);
                        } else {
                            self.emit_stability_merges(self.stability_depth, expr.span);
                            self.terminate(Terminator::Return(None));
                        }
                    }
                }
                Ok(None)
            }

            ExprKind::Break { label, value } => {
                let Some(target_idx) = self.targets.iter().rposition(|t| match (t, label) {
                    (ControlTarget::Loop { label: tl, .. }, Some(l)) => {
                        tl.as_deref() == Some(l.as_str())
                    }
                    (ControlTarget::Loop { .. }, None) => true,
                    (ControlTarget::DoBlock { label: tl, .. }, Some(l)) => {
                        tl.as_deref() == Some(l.as_str())
                    }
                    _ => false,
                }) else {
                    self.emit_void(
                        Op::TrapError {
                            message: "`break` target not found".to_string(),
                        },
                        Some(expr.span),
                    );
                    self.terminate(Terminator::Unreachable);
                    return Ok(None);
                };

                match self.targets[target_idx].clone() {
                    ControlTarget::Loop {
                        break_bb,
                        carried_vars,
                        stability_depth: target_stab_depth,
                        ..
                    } => {
                        if value.is_some() {
                            self.emit_void(
                                Op::TrapError {
                                    message: "cannot `break` with a value from a loop".to_string(),
                                },
                                Some(expr.span),
                            );
                            self.terminate(Terminator::Unreachable);
                            return Ok(None);
                        }
                        if self.stability_depth > target_stab_depth {
                            self.emit_stability_merges(
                                self.stability_depth - target_stab_depth,
                                expr.span,
                            );
                        }
                        let args = self.current_vals_for(&carried_vars);
                        self.terminate(Terminator::Jump {
                            target: break_bb,
                            args,
                        });
                    }
                    ControlTarget::DoBlock {
                        exit_bb,
                        result_constraint,
                        carried_vars,
                        stability_depth: target_stab_depth,
                        ..
                    } => {
                        if let Some(ve) = value {
                            let v = self.lower_value_expr(ve)?;
                            if self.terminated {
                                return Ok(None);
                            }
                            if let Some(cv) = result_constraint {
                                self.emit_void(
                                    Op::Guard(GuardOp::Belongs {
                                        val: v,
                                        set: cv,
                                        stable_required: true,
                                        context: "break do".to_string(),
                                    }),
                                    Some(expr.span),
                                );
                            }
                            if self.stability_depth > target_stab_depth {
                                self.emit_stability_merges(
                                    self.stability_depth - target_stab_depth,
                                    expr.span,
                                );
                            }
                            let mut args = self.current_vals_for(&carried_vars);
                            args.push(v);
                            if let ControlTarget::DoBlock {
                                has_value_break, ..
                            } = &mut self.targets[target_idx]
                            {
                                *has_value_break = true;
                            }
                            self.terminate(Terminator::Jump {
                                target: exit_bb,
                                args,
                            });
                        } else if result_constraint.is_some() {
                            self.emit_void(
                                Op::TrapError {
                                    message: "bare `break` in constrained `do` block".to_string(),
                                },
                                Some(expr.span),
                            );
                            self.terminate(Terminator::Unreachable);
                        } else {
                            if self.stability_depth > target_stab_depth {
                                self.emit_stability_merges(
                                    self.stability_depth - target_stab_depth,
                                    expr.span,
                                );
                            }
                            let args = self.current_vals_for(&carried_vars);
                            if let ControlTarget::DoBlock {
                                bare_break_blocks, ..
                            } = &mut self.targets[target_idx]
                            {
                                bare_break_blocks.push(self.cur_bb);
                            }
                            self.terminate(Terminator::Jump {
                                target: exit_bb,
                                args,
                            });
                        }
                    }
                }
                Ok(None)
            }

            ExprKind::Continue { label } => {
                enum ContinueLookup {
                    Loop(BlockId, Vec<(usize, String)>, usize),
                    DoBlock,
                }
                let lookup = self.targets.iter().rev().find_map(|t| match (t, label) {
                    (
                        ControlTarget::Loop {
                            label: tl,
                            continue_bb,
                            carried_vars,
                            stability_depth,
                            ..
                        },
                        Some(l),
                    ) if tl.as_deref() == Some(l.as_str()) => Some(ContinueLookup::Loop(
                        *continue_bb,
                        carried_vars.clone(),
                        *stability_depth,
                    )),
                    (
                        ControlTarget::DoBlock { label: tl, .. },
                        Some(l),
                    ) if tl.as_deref() == Some(l.as_str()) => Some(ContinueLookup::DoBlock),
                    (
                        ControlTarget::Loop {
                            continue_bb,
                            carried_vars,
                            stability_depth,
                            ..
                        },
                        None,
                    ) => Some(ContinueLookup::Loop(
                        *continue_bb,
                        carried_vars.clone(),
                        *stability_depth,
                    )),
                    _ => None,
                });
                let (continue_bb, carried_vars, target_stab_depth) = match lookup {
                    Some(ContinueLookup::Loop(bb, cv, sd)) => (bb, cv, sd),
                    Some(ContinueLookup::DoBlock) => {
                        self.emit_void(
                            Op::TrapError {
                                message: "`continue` cannot target a `do` block".to_string(),
                            },
                            Some(expr.span),
                        );
                        self.terminate(Terminator::Unreachable);
                        return Ok(None);
                    }
                    None => {
                        self.emit_void(
                            Op::TrapError {
                                message: "`continue` target not found".to_string(),
                            },
                            Some(expr.span),
                        );
                        self.terminate(Terminator::Unreachable);
                        return Ok(None);
                    }
                };
                if self.stability_depth > target_stab_depth {
                    self.emit_stability_merges(
                        self.stability_depth - target_stab_depth,
                        expr.span,
                    );
                }
                let args = self.current_vals_for(&carried_vars);
                self.terminate(Terminator::Jump {
                    target: continue_bb,
                    args,
                });
                Ok(None)
            }
        }
    }

    fn lower_short_circuit_and(
        &mut self,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> Result<ValId, LowerError> {
        let entry_stab_depth = self.stability_depth;
        self.emit_void(Op::StabilityPush, Some(left.span));
        self.stability_depth += 1;
        let lv = self.lower_value_expr(left)?;
        if self.terminated {
            self.stability_depth = entry_stab_depth;
            return Ok(self.alloc_val());
        }
        self.emit_void(
            Op::Guard(GuardOp::RequireBool { val: lv }),
            Some(left.span),
        );
        let snap = self.snapshot_mut_vars();
        let carried_vars: Vec<(usize, String)> = snap
            .iter()
            .map(|cv| (cv.scope_depth, cv.name.clone()))
            .collect();

        let rhs_bb = self.new_block(false);
        let short_bb = self.new_block(false);
        let join_bb = self.new_block(false);
        self.terminate(Terminator::Branch {
            cond: lv,
            then_bb: rhs_bb,
            then_args: Vec::new(),
            else_bb: short_bb,
            else_args: Vec::new(),
        });

        self.switch_to(short_bb);
        self.emit_void(Op::StabilityMergeTop, Some(span));
        self.stability_depth = entry_stab_depth;
        let false_val = self.emit(Op::Const(Value::Bool(false)), Some(span));
        let mut short_args = self.current_vals_for(&carried_vars);
        short_args.push(false_val);
        self.terminate(Terminator::Jump {
            target: join_bb,
            args: short_args,
        });

        self.restore_mut_vars(&snap);
        self.switch_to(rhs_bb);
        self.stability_depth = entry_stab_depth + 1;
        self.emit_void(Op::StabilityPush, Some(right.span));
        self.stability_depth += 1;
        let rv = self.lower_value_expr(right)?;
        if !self.terminated {
            self.emit_void(
                Op::Guard(GuardOp::RequireBool { val: rv }),
                Some(right.span),
            );
            self.emit_void(
                Op::StabilityMergeShortCircuit {
                    rhs: rv,
                    keep_left_when: true,
                },
                Some(span),
            );
            let mut rhs_args = self.current_vals_for(&carried_vars);
            rhs_args.push(rv);
            self.terminate(Terminator::Jump {
                target: join_bb,
                args: rhs_args,
            });
        }

        self.stability_depth = entry_stab_depth;
        self.switch_to(join_bb);
        for cv in &snap {
            let pv = self.alloc_val();
            self.blocks[join_bb.0 as usize].params.push(BlockParam {
                val: pv,
                name: Some(cv.name.clone()),
                declared_constraint: cv.declared_constraint,
            });
            self.set_var_val_at(cv.scope_depth, &cv.name, pv);
        }
        let res = self.alloc_val();
        self.blocks[join_bb.0 as usize].params.push(BlockParam {
            val: res,
            name: Some("and_res".to_string()),
            declared_constraint: None,
        });
        Ok(res)
    }

    fn lower_short_circuit_or(
        &mut self,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> Result<ValId, LowerError> {
        let entry_stab_depth = self.stability_depth;
        self.emit_void(Op::StabilityPush, Some(left.span));
        self.stability_depth += 1;
        let lv = self.lower_value_expr(left)?;
        if self.terminated {
            self.stability_depth = entry_stab_depth;
            return Ok(self.alloc_val());
        }
        self.emit_void(
            Op::Guard(GuardOp::RequireBool { val: lv }),
            Some(left.span),
        );
        let snap = self.snapshot_mut_vars();
        let carried_vars: Vec<(usize, String)> = snap
            .iter()
            .map(|cv| (cv.scope_depth, cv.name.clone()))
            .collect();

        let short_bb = self.new_block(false);
        let rhs_bb = self.new_block(false);
        let join_bb = self.new_block(false);
        self.terminate(Terminator::Branch {
            cond: lv,
            then_bb: short_bb,
            then_args: Vec::new(),
            else_bb: rhs_bb,
            else_args: Vec::new(),
        });

        self.switch_to(short_bb);
        self.emit_void(Op::StabilityMergeTop, Some(span));
        self.stability_depth = entry_stab_depth;
        let true_val = self.emit(Op::Const(Value::Bool(true)), Some(span));
        let mut short_args = self.current_vals_for(&carried_vars);
        short_args.push(true_val);
        self.terminate(Terminator::Jump {
            target: join_bb,
            args: short_args,
        });

        self.restore_mut_vars(&snap);
        self.switch_to(rhs_bb);
        self.stability_depth = entry_stab_depth + 1;
        self.emit_void(Op::StabilityPush, Some(right.span));
        self.stability_depth += 1;
        let rv = self.lower_value_expr(right)?;
        if !self.terminated {
            self.emit_void(
                Op::Guard(GuardOp::RequireBool { val: rv }),
                Some(right.span),
            );
            self.emit_void(
                Op::StabilityMergeShortCircuit {
                    rhs: rv,
                    keep_left_when: false,
                },
                Some(span),
            );
            let mut rhs_args = self.current_vals_for(&carried_vars);
            rhs_args.push(rv);
            self.terminate(Terminator::Jump {
                target: join_bb,
                args: rhs_args,
            });
        }

        self.stability_depth = entry_stab_depth;
        self.switch_to(join_bb);
        for cv in &snap {
            let pv = self.alloc_val();
            self.blocks[join_bb.0 as usize].params.push(BlockParam {
                val: pv,
                name: Some(cv.name.clone()),
                declared_constraint: cv.declared_constraint,
            });
            self.set_var_val_at(cv.scope_depth, &cv.name, pv);
        }
        let res = self.alloc_val();
        self.blocks[join_bb.0 as usize].params.push(BlockParam {
            val: res,
            name: Some("or_res".to_string()),
            declared_constraint: None,
        });
        Ok(res)
    }

    fn emit_binary_op(
        &mut self,
        op: BinaryOp,
        left: ValId,
        right: ValId,
        span: Span,
    ) -> Result<ValId, LowerError> {
        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                self.emit_void(
                    Op::Guard(GuardOp::ArithDomain { op, left, right }),
                    Some(span),
                );
            }
            BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge
            | BinaryOp::RangeHalf
            | BinaryOp::RangeClosed => {
                self.emit_void(
                    Op::Guard(GuardOp::Orderable { left, right }),
                    Some(span),
                );
            }
            BinaryOp::In | BinaryOp::NotIn => {
                self.emit_void(
                    Op::Guard(GuardOp::RequireSet { val: right }),
                    Some(span),
                );
            }
            BinaryOp::Union | BinaryOp::Diff | BinaryOp::Intersect => {
                self.emit_void(
                    Op::Guard(GuardOp::RequireSet { val: left }),
                    Some(span),
                );
                self.emit_void(
                    Op::Guard(GuardOp::RequireSet { val: right }),
                    Some(span),
                );
            }
            BinaryOp::Eq | BinaryOp::Ne => {}
            BinaryOp::And | BinaryOp::Or => unreachable!("short-circuit ops handled in lower_expr"),
        }
        Ok(self.emit(Op::Binary { op, left, right }, Some(span)))
    }

    fn lower_call_args(
        &mut self,
        args: &CallArgs,
    ) -> Result<LoweredCallArgs, LowerError> {
        match args {
            CallArgs::Empty => Ok((Vec::new(), Vec::new())),
            CallArgs::Named(fields) => {
                let mut named = Vec::with_capacity(fields.len());
                for f in fields {
                    named.push((f.name.clone(), self.lower_value_expr(&f.value)?));
                }
                Ok((Vec::new(), named))
            }
            CallArgs::Positional { unnamed, named } => {
                let mut u = Vec::with_capacity(unnamed.len());
                for e in unnamed {
                    u.push(self.lower_value_expr(e)?);
                }
                let mut n = Vec::with_capacity(named.len());
                for f in named {
                    n.push((f.name.clone(), self.lower_value_expr(&f.value)?));
                }
                Ok((u, n))
            }
            CallArgs::Spread { .. } => {
                unreachable!("spread call arguments are lowered directly in ExprKind::Call")
            }
        }
    }
}

/// Collects names of variables assigned inside `stmt` (for loop-carried SSA block params).
fn collect_assigned_vars(stmt: &Stmt) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    collect_assigned_stmt(stmt, &mut out);
    out
}

fn collect_assigned_stmt(stmt: &Stmt, out: &mut BTreeSet<String>) {
    match &stmt.kind {
        StmtKind::Assign {
            target,
            path,
            value,
            ..
        } => {
            out.insert(target.clone());
            for seg in path {
                if let PathSegment::Index(idx) = seg {
                    collect_assigned_expr(idx, out);
                }
            }
            collect_assigned_expr(value, out);
        }
        StmtKind::Let {
            constraint, init, ..
        } => {
            if let Some(c) = constraint {
                collect_assigned_expr(c, out);
            }
            collect_assigned_expr(init, out);
        }
        StmtKind::LetDestructure { items, init, .. } => {
            for item in items {
                if let Some(c) = &item.constraint {
                    collect_assigned_expr(c, out);
                }
            }
            collect_assigned_expr(init, out);
        }
        StmtKind::Expr(e) => collect_assigned_expr(e, out),
        StmtKind::Block { entries, .. } => {
            for s in entries {
                collect_assigned_stmt(s, out);
            }
        }
        StmtKind::While { cond, body, .. } => {
            collect_assigned_expr(cond, out);
            collect_assigned_stmt(body, out);
        }
        StmtKind::For { source, body, .. } => {
            collect_assigned_expr(source, out);
            collect_assigned_stmt(body, out);
        }
        StmtKind::If {
            cond,
            then_branch,
            else_branch,
        } => {
            collect_assigned_expr(cond, out);
            collect_assigned_stmt(then_branch, out);
            if let Some(el) = else_branch {
                collect_assigned_stmt(el, out);
            }
        }
        StmtKind::Match { subject, arms } => {
            collect_assigned_expr(subject, out);
            for a in arms {
                collect_assigned_expr(&a.selector, out);
                collect_assigned_stmt(&a.body, out);
            }
        }
        StmtKind::Impl(imp) => {
            collect_assigned_expr(&imp.trait_expr, out);
            collect_assigned_expr(&imp.target_expr, out);
            for e in &imp.entries {
                collect_assigned_expr(&e.value, out);
            }
        }
    }
}

fn collect_assigned_expr(expr: &Expr, out: &mut BTreeSet<String>) {
    match &expr.kind {
        ExprKind::DoBlock {
            constraint,
            entries,
            tail,
            ..
        } => {
            if let Some(c) = constraint {
                collect_assigned_expr(c, out);
            }
            for s in entries {
                collect_assigned_stmt(s, out);
            }
            if let Some(t) = tail {
                collect_assigned_expr(t, out);
            }
        }
        ExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_assigned_expr(cond, out);
            collect_assigned_expr(then_expr, out);
            collect_assigned_expr(else_expr, out);
        }
        ExprKind::MatchExpr { subject, arms } => {
            collect_assigned_expr(subject, out);
            for a in arms {
                collect_assigned_expr(&a.selector, out);
                collect_assigned_expr(&a.body, out);
            }
        }
        ExprKind::Binary { left, right, .. } => {
            collect_assigned_expr(left, out);
            collect_assigned_expr(right, out);
        }
        ExprKind::Unary { expr: inner, .. } => collect_assigned_expr(inner, out),
        ExprKind::Call { callee, args } => {
            collect_assigned_expr(callee, out);
            match args {
                CallArgs::Empty => {}
                CallArgs::Named(fs) => {
                    for f in fs {
                        collect_assigned_expr(&f.value, out);
                    }
                }
                CallArgs::Positional { unnamed, named } => {
                    for e in unnamed {
                        collect_assigned_expr(e, out);
                    }
                    for f in named {
                        collect_assigned_expr(&f.value, out);
                    }
                }
                CallArgs::Spread { base, overrides } => {
                    collect_assigned_expr(base, out);
                    for f in overrides {
                        collect_assigned_expr(&f.value, out);
                    }
                }
            }
        }
        ExprKind::Pipe {
            lhs,
            callee,
            unnamed,
            named,
            ..
        } => {
            collect_assigned_expr(lhs, out);
            collect_assigned_expr(callee, out);
            for e in unnamed {
                collect_assigned_expr(e, out);
            }
            for f in named {
                collect_assigned_expr(&f.value, out);
            }
        }
        ExprKind::Member { object, .. } => collect_assigned_expr(object, out),
        ExprKind::Index { object, index } => {
            collect_assigned_expr(object, out);
            collect_assigned_expr(index, out);
        }
        ExprKind::EnumeratedSet(items)
        | ExprKind::TupleLit(items)
        | ExprKind::TupleShapeExpr(items) => {
            for e in items {
                collect_assigned_expr(e, out);
            }
        }
        ExprKind::RecordLit(fields) => {
            for f in fields {
                collect_assigned_expr(&f.value, out);
            }
        }
        ExprKind::RecordUpdate { base, overrides } => {
            collect_assigned_expr(base, out);
            for f in overrides {
                collect_assigned_expr(&f.value, out);
            }
        }
        ExprKind::PredicateSet { domain, .. } => {
            if let Some(d) = domain {
                collect_assigned_expr(d, out);
            }
        }
        ExprKind::StructDef { slots, .. } => {
            for s in slots {
                collect_assigned_expr(&s.constraint, out);
                if let Some(d) = &s.default {
                    collect_assigned_expr(d, out);
                }
            }
        }
        ExprKind::ShapeExpr { fields, .. } => {
            for f in fields {
                collect_assigned_expr(&f.constraint, out);
            }
        }
        ExprKind::Lambda {
            params,
            result_constraint,
            ..
        } => {
            for p in params {
                if let Some(c) = &p.constraint {
                    collect_assigned_expr(c, out);
                }
                if let Some(d) = &p.default {
                    collect_assigned_expr(d, out);
                }
            }
            if let Some(rc) = result_constraint {
                if !rc.dependent {
                    collect_assigned_expr(&rc.expr, out);
                }
            }
        }
        ExprKind::ParamSpace { params, .. } => {
            for p in params {
                if let Some(c) = &p.constraint {
                    collect_assigned_expr(c, out);
                }
                if let Some(d) = &p.default {
                    collect_assigned_expr(d, out);
                }
            }
        }
        ExprKind::SignatureArrow { lhs, rhs } => {
            collect_assigned_expr(lhs, out);
            if !rhs.dependent {
                collect_assigned_expr(&rhs.expr, out);
            }
        }
        ExprKind::ProcedureSignature { params } => collect_assigned_expr(params, out),
        ExprKind::Return { value } | ExprKind::Break { value, .. } => {
            if let Some(v) = value {
                collect_assigned_expr(v, out);
            }
        }
        ExprKind::Ident(_)
        | ExprKind::LabelSet(_)
        | ExprKind::IntLit(_)
        | ExprKind::CharLit(_)
        | ExprKind::StringLit(_)
        | ExprKind::EnumDef { .. }
        | ExprKind::TraitDef(_)
        | ExprKind::Mutual(_)
        | ExprKind::Continue { .. } => {}
    }
}
