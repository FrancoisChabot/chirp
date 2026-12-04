use std::collections::BTreeMap;
use std::rc::Rc;

use crate::diag::Span;
use crate::eval::env::Binding;
use crate::eval::stability::StabilityMode;
use crate::eval::{sets, Completion, EvalResult, Evaluator, Signal};
use crate::model::{
    same, ComposedSet, Nature, Record, ResultConstraint, Shape, Signature, StructDef, Value,
};
use crate::syntax::ast::{self, ExprKind};

/// A struct descriptor's parts before validation: slot shape, slot defaults, and
/// positional parameter order.
type StructDescriptorParts = (Rc<Shape>, Rc<Record>, Vec<String>);

impl Evaluator {
    fn is_behavioral_callable_constraint(&self, c: &Value) -> bool {
        match c {
            Value::Signature(_) => true,
            Value::Trait(tr) => self
                .registry
                .callable_trait
                .as_ref()
                .is_some_and(|ct| crate::model::same::same_trait(tr, ct)),
            Value::ComposedSet(cs) => match cs.as_ref() {
                ComposedSet::Intersection(a, b) => {
                    self.is_behavioral_callable_constraint(a)
                        && self.is_behavioral_callable_constraint(b)
                }
                _ => false,
            },
            other => self
                .env
                .globals
                .get("_pure_fn")
                .is_some_and(|b| same(other, &b.value)),
        }
    }

    fn build_inline_result_behavioral_constraint(
        comp: &crate::model::Computation,
        result_constraint: ResultConstraint,
    ) -> Value {
        let ps = comp
            .try_param_space()
            .expect("target user lambda always has param_space");
        let pd = comp
            .try_param_defaults()
            .unwrap_or_else(|| Rc::new(Record::empty()));
        let po = comp.try_param_order().unwrap_or_default();
        let base_sig = Value::Signature(Rc::new(Signature {
            input: ps.clone(),
            param_order: po.clone(),
            result: Some(result_constraint.clone()),
        }));
        if matches!(result_constraint, ResultConstraint::Dependent(_))
            || pd.0.is_empty()
            || ps.predicate.is_some()
        {
            return base_sig;
        }
        let mut required_fields = BTreeMap::new();
        for (k, v) in &ps.fields {
            if !pd.0.contains_key(k) {
                required_fields.insert(k.clone(), v.clone());
            }
        }
        if required_fields.len() == ps.fields.len() {
            return base_sig;
        }

        // Longest prefix of `po` whose labels all belong to `required_fields`.
        let req_order: Vec<String> = po
            .iter()
            .take_while(|label| required_fields.contains_key(*label))
            .cloned()
            .collect();
        let req_sig = Value::Signature(Rc::new(Signature {
            input: Rc::new(Shape {
                fields: required_fields,
                predicate: None,
            }),
            param_order: req_order,
            result: Some(result_constraint),
        }));
        Value::ComposedSet(Rc::new(ComposedSet::Intersection(base_sig, req_sig)))
    }

    fn eval_struct_descriptor_unvalidated_ir(
        &mut self,
        slots: &[ast::StructSlot],
        predicate: Option<&ast::PredicateClause>,
    ) -> Result<StructDescriptorParts, Signal> {
        let mut field_map = BTreeMap::new();
        let mut param_order = Vec::new();
        for s in slots {
            if field_map.contains_key(&s.name) {
                return Err(self.trap_error(
                    format!("duplicate slot `{}` in struct", s.name),
                    Some(s.span),
                ));
            }
            let c = self.eval_expr_ir(&s.constraint)?;
            sets::require_set(self, &c, Some(s.constraint.span))?;
            field_map.insert(s.name.clone(), c);
            if s.is_pos {
                param_order.push(s.name.clone());
            }
        }
        let mut defaults_map = BTreeMap::new();
        for s in slots {
            if let Some(d_expr) = &s.default {
                let d_val = self.eval_expr_ir(d_expr)?;
                defaults_map.insert(s.name.clone(), d_val);
            }
        }
        let pred_comp = match predicate {
            Some(p) => {
                let mut captures = Vec::with_capacity(p.free_vars.len());
                for name in &p.free_vars {
                    let b = self.env.get(name).ok_or_else(|| {
                        self.trap_error(
                            format!("cannot capture undefined outer binding `{name}`"),
                            Some(p.span),
                        )
                    })?;
                    captures.push((name.clone(), b.value.clone()));
                }
                let param_space = Rc::new(Shape {
                    fields: field_map.clone(),
                    predicate: None,
                });
                Some(Rc::new(crate::model::Computation::PredicateLambda {
                    origin: p.origin,
                    param_space,
                    captures,
                    lexical_finals: self.env.lexical_finals(),
                    expr: Rc::new((*p.expr).clone()),
                }))
            }
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        Ok((shape, Rc::new(Record(defaults_map)), param_order))
    }

    #[inline(never)]
    pub(crate) fn eval_mutual_with_captures(
        &mut self,
        origin: crate::syntax::OriginId,
        entries: &[ast::MutualEntry],
        captures: Vec<(String, Value)>,
        span: Span,
    ) -> EvalResult {
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum EntryKind {
            StructNature,
            Lambda,
            Set,
        }

        enum KnotHandle {
            Struct(Rc<StructDef>),
            Lambda(Rc<crate::model::Computation>),
            Set(Rc<crate::model::RecursiveSet>),
        }

        enum Phase1Desc {
            Struct(Rc<Shape>, Rc<Record>, Vec<String>),
            Lambda(Option<Value>, Rc<crate::model::Computation>),
            Set(Option<Value>, Value),
        }

        // 0. Static entry classification.
        let mut kinds = Vec::with_capacity(entries.len());
        for entry in entries {
            self.env.check_declaration(
                &entry.name,
                self.modules.is_boot_site(Some(entry.span)),
                Some(entry.span),
            )?;
            let kind = match &entry.value.kind {
                ExprKind::StructDef { .. } => {
                    if entry.constraint.is_some() {
                        return Err(self.trap_error(
                            format!(
                                "`_struct_nature` entry `{}` in `mutual` group must not declare a constraint",
                                entry.name
                            ),
                            Some(entry.span),
                        ));
                    }
                    EntryKind::StructNature
                }

                ExprKind::Lambda { .. } => EntryKind::Lambda,
                _ => EntryKind::Set,
            };
            kinds.push(kind);
        }

        // 1. Capture outer bindings by value and mint unresolved knots backed by a shared
        //    `MutualGroup`. Internal knots in the `mutual` frame hold `GroupRef::Weak` so
        //    captured back-references do not form strong reference cycles; external handles
        //    yielded in Step 5 are upgraded to `GroupRef::Strong`.
        let captures = Rc::new(captures);
        let group = Rc::new(crate::model::MutualGroup::default());
        let mut knots = Vec::with_capacity(entries.len());
        let mut knot_values = Vec::with_capacity(entries.len());

        for (index, (entry, &kind)) in entries.iter().zip(kinds.iter()).enumerate() {
            let key = crate::model::RecursiveKey {
                group_origin: origin,
                field: entry.name.clone(),
                captures: captures.clone(),
            };
            let weak_ref = crate::model::GroupRef::Weak(Rc::downgrade(&group));
            match kind {
                EntryKind::StructNature => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Struct {
                            body: None,
                            validating: false,
                        });
                    let def = Rc::new(StructDef::new_recursive(key, weak_ref, index));
                    knot_values.push(Value::Nature(Nature::Struct(def.clone())));
                    knots.push(KnotHandle::Struct(def));
                }

                EntryKind::Lambda => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Computation {
                            target: None,
                            declared_constraint: None,
                        });
                    let comp = Rc::new(crate::model::Computation::new_recursive_knot(
                        key, weak_ref, index,
                    ));
                    knot_values.push(Value::Computation(comp.clone()));
                    knots.push(KnotHandle::Lambda(comp));
                }

                EntryKind::Set => {
                    group
                        .entries
                        .borrow_mut()
                        .push(crate::model::MutualEntrySlot::Set { target: None });
                    let rs = Rc::new(crate::model::RecursiveSet::new(key, weak_ref, index));
                    knot_values.push(Value::RecursiveSet(rs.clone()));
                    knots.push(KnotHandle::Set(rs));
                }
            }
        }

        // Push fresh inner frame containing captured outer bindings and minted knots (shadowing outer names).
        self.env.push_lexical_frame(self.env.lexical_finals());
        for (cname, cval) in captures.iter() {
            let constraint = self
                .env
                .globals
                .get(cname)
                .map(|b| b.constraint.clone())
                .unwrap_or_else(|| Value::Nature(cval.nature()));
            self.env.declare_internal(
                cname.clone(),
                Binding {
                    value: cval.clone(),
                    constraint,
                    is_mut: false,
                    is_final: false,
                    is_pub: false,
                },
            );
        }
        for (entry, kval) in entries.iter().zip(knot_values.iter()) {
            self.env.declare_internal(
                entry.name.clone(),
                Binding {
                    value: kval.clone(),
                    constraint: Value::Nature(kval.nature()),
                    is_mut: false,
                    is_final: false,
                    is_pub: false,
                },
            );
        }

        let result = (|| -> Result<Value, Signal> {
            // 2. Phase 1 — Evaluate formation descriptors (pure and registry-stable).
            let pending_purity_start = self.pending_result_purity.len();
            self.pure_eval_depth += 1;
            self.result_formation_depth += 1;
            self.stability.push(StabilityMode::Strict);
            let phase1_res: Result<Vec<Phase1Desc>, Signal> = (|| {
                let mut descs = Vec::with_capacity(entries.len());
                for (entry, &kind) in entries.iter().zip(kinds.iter()) {
                    match kind {
                        EntryKind::StructNature => {
                            let ExprKind::StructDef {
                                slots, predicate, ..
                            } = &entry.value.kind
                            else {
                                unreachable!()
                            };
                            let (shape, defaults, param_order) = self
                                .eval_struct_descriptor_unvalidated_ir(slots, predicate.as_ref())?;
                            descs.push(Phase1Desc::Struct(shape, defaults, param_order));
                        }

                        EntryKind::Set => {
                            let c_val = match &entry.constraint {
                                Some(ce) => {
                                    let v = self.eval_expr_ir(ce)?;
                                    sets::require_set(self, &v, Some(ce.span))?;
                                    Some(v)
                                }

                                None => None,
                            };
                            let rhs_val = self.eval_expr_ir(&entry.value)?;
                            sets::require_set(self, &rhs_val, Some(entry.value.span))?;
                            descs.push(Phase1Desc::Set(c_val, rhs_val));
                        }

                        EntryKind::Lambda => {
                            let c_val = match &entry.constraint {
                                Some(ce) => {
                                    let v = self.eval_expr_ir(ce)?;
                                    sets::require_set(self, &v, Some(ce.span))?;
                                    if !self.is_behavioral_callable_constraint(&v) {
                                        return Err(self.trap_error(
                                            format!(
                                                "constraint on `_lambda` entry `{}` in `mutual` group must be a behavioral callable constraint (`_Callable`, `_pure_fn`, a signature, or their intersection)",
                                                entry.name
                                            ),
                                            Some(ce.span),
                                        ));
                                    }
                                    Some(v)
                                }

                                None => None,
                            };
                            let rhs_val = self.eval_expr_ir(&entry.value)?;
                            let Value::Computation(target_comp) = rhs_val else {
                                return Err(self.trap_error(
                                    format!(
                                        "`_lambda` entry `{}` did not evaluate to a computation",
                                        entry.name
                                    ),
                                    Some(entry.value.span),
                                ));
                            };
                            descs.push(Phase1Desc::Lambda(c_val, target_comp));
                        }
                    }
                }
                Ok(descs)
            })();
            self.pure_eval_depth -= 1;
            self.result_formation_depth -= 1;
            let pending_purity = self.pending_result_purity.split_off(pending_purity_start);
            let stab_res = self.stability.finish_strict(Some(span));
            let descs = phase1_res?;
            stab_res?;

            // 3. Phase 2 — Resolve and validate structs and sets.
            for (knot, desc) in knots.iter().zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Struct(def), Phase1Desc::Struct(shape, defaults, param_order)) => {
                        def.resolve_recursive(shape.clone(), defaults.clone(), param_order.clone());
                    }
                    (KnotHandle::Set(rs), Phase1Desc::Set(_, target)) => {
                        rs.resolve(target.clone());
                    }
                    _ => {}
                }
            }

            for ((entry, knot), desc) in entries.iter().zip(knots.iter()).zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Struct(def), Phase1Desc::Struct(shape, defaults, _)) => {
                        def.set_validating(true);
                        let val_res: Result<(), Signal> = (|| {
                            for (slot_name, d_val) in &defaults.0 {
                                let c = shape.fields.get(slot_name).unwrap();
                                self.stability.push(StabilityMode::Strict);
                                let ok = sets::belongs(self, d_val, c, Some(entry.span));
                                let stab = self.stability.finish_strict(Some(entry.span));
                                if !ok? {
                                    return Err(self.trap_error(
                                        format!(
                                            "default value {d_val} for slot `{slot_name}` of `{}` does not belong to its constraint {c}",
                                            entry.name
                                        ),
                                        Some(entry.span),
                                    ));
                                }
                                stab?;
                            }
                            Ok(())
                        })();
                        def.set_validating(false);
                        val_res?;
                    }

                    (KnotHandle::Set(rs), Phase1Desc::Set(Some(c_val), _)) => {
                        self.stability.push(StabilityMode::Strict);
                        let ok = sets::belongs(
                            self,
                            &Value::RecursiveSet(rs.clone()),
                            c_val,
                            Some(entry.span),
                        );
                        let stab = self.stability.finish_strict(Some(entry.span));
                        if !ok? {
                            return Err(self.trap_error(
                                format!(
                                    "recursive set `{}` does not belong to declared constraint {c_val}",
                                    entry.name
                                ),
                                Some(entry.span),
                            ));
                        }
                        stab?;
                    }

                    _ => {}
                }
            }

            // 4. Phase 3 — Resolve and validate computations.
            let mut declared_constraints: Vec<Option<Value>> = Vec::with_capacity(entries.len());
            for (knot, desc) in knots.iter().zip(descs.iter()) {
                match (knot, desc) {
                    (KnotHandle::Lambda(knot_comp), Phase1Desc::Lambda(c_opt, target_comp)) => {
                        knot_comp.resolve_knot(target_comp.clone());
                        let eff_c = if let Some(c) = c_opt {
                            Some(c.clone())
                        } else {
                            target_comp.result_constraint().map(|rc| {
                                Self::build_inline_result_behavioral_constraint(target_comp, rc)
                            })
                        };
                        knot_comp.set_declared_constraint(eff_c.clone());
                        declared_constraints.push(eff_c);
                    }

                    _ => declared_constraints.push(None),
                }
            }

            for (result, site) in pending_purity {
                if self.result_formation_depth > 0 {
                    self.pending_result_purity.push((result, site));
                } else if !crate::eval::analysis::is_comp_pure(self, &result) {
                    return Err(
                        self.trap_error("dependent result expression must be pure", Some(site))
                    );
                }
            }

            for ((entry, desc), eff_c) in entries
                .iter()
                .zip(descs.iter())
                .zip(declared_constraints.iter())
            {
                if let (Phase1Desc::Lambda(_, target_comp), Some(c_val)) = (desc, eff_c) {
                    if let Some(ResultConstraint::Dependent(result)) =
                        target_comp.result_constraint()
                    {
                        crate::eval::analysis::validate_recursive_dependent_result(
                            self,
                            target_comp,
                            &result,
                            Some(entry.span),
                        )?;
                    }
                    self.stability.push(StabilityMode::Strict);
                    let ok = sets::belongs(
                        self,
                        &Value::Computation(target_comp.clone()),
                        c_val,
                        Some(entry.span),
                    );
                    let stab = self.stability.finish_strict(Some(entry.span));
                    if !ok? {
                        return Err(self.trap_error(
                            format!(
                                "recursive computation `{}` does not satisfy its declared constraint {c_val}",
                                entry.name
                            ),
                            Some(entry.span),
                        ));
                    }
                    stab?;
                }
            }

            // 5. Yield record mapping each entry identifier to its strongly-rooted knot value.
            let mut out = BTreeMap::new();
            for (entry, kval) in entries.iter().zip(knot_values) {
                out.insert(entry.name.clone(), crate::model::upgrade_value_knots(&kval));
            }
            Ok(Value::Record(Rc::new(Record(out))))
        })();

        self.env.pop_frame();
        result.map(Completion::Value)
    }
}
