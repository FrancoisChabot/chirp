use super::*;

impl Evaluator {
    pub(super) fn eval_impl_stmt(&mut self, imp: &ast::ImplStmt, span: Span) -> EvalResult {
        let tr_val = self.eval_value(&imp.trait_expr)?;
        let Value::Trait(tr) = tr_val else {
            return Err(self.trap_error(
                format!("`impl` trait must be a trait, got {}", tr_val.nature()),
                Some(imp.trait_expr.span),
            ));
        };
        let nat_val = self.eval_value(&imp.target_expr)?;
        let Value::Nature(nat) = nat_val else {
            return Err(self.trap_error(
                format!("`impl` target must be a nature, got {}", nat_val.nature()),
                Some(imp.target_expr.span),
            ));
        };
        self.check_registry_authority(&tr, &nat, Some(span))?;
        let iface = self.resolve_interface(&tr, &nat, Some(span))?;
        let mut fields = BTreeMap::new();
        for entry in &imp.entries {
            let val = self.eval_value(&entry.value)?;
            if fields.insert(entry.name.clone(), val).is_some() {
                return Err(self.trap_error(
                    format!("duplicate field `{}` in `impl` block", entry.name),
                    Some(entry.span),
                ));
            }
        }
        let sv = call::construct_struct_from_fields(self, &iface, &fields, Some(span))?;
        self.implement_trait(&tr, &nat, Value::StructValue(sv), Some(span))?;
        Ok(Completion::NoValue)
    }

    pub(super) fn eval_trait_def_expr(&mut self, td: &ast::TraitDef, span: Span) -> EvalResult {
        self.env.check_declaration(
            &td.self_param,
            self.modules.is_boot_site(Some(span)),
            Some(span),
        )?;
        let captures = self.capture_vars(&td.free_vars, span)?;
        let mut field_map = BTreeMap::new();
        field_map.insert(td.self_param.clone(), Value::Nature(Nature::Nature));
        let param_space = Rc::new(Shape {
            fields: field_map,
            predicate: None,
        });
        let body = Rc::new(Stmt {
            span,
            kind: StmtKind::Expr(Expr {
                span,
                kind: ExprKind::StructDef {
                    origin: td.struct_origin,
                    slots: td.slots.clone(),
                    predicate: td.predicate.clone(),
                },
            }),
        });
        let comp = Rc::new(crate::model::Computation::UserLambda {
            origin: td.factory_origin,
            param_space,
            param_defaults: Rc::new(Record(BTreeMap::new())),
            param_order: vec![td.self_param.clone()],
            param_names: vec![td.self_param.clone()],
            captures,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: None,
            body,
        });
        let tr = self.make_trait(Value::Computation(comp), Some(td.trait_origin), Some(span))?;
        Ok(Completion::Value(Value::Trait(tr)))
    }

    pub(super) fn capture_vars(
        &self,
        free_vars: &[String],
        span: Span,
    ) -> Result<Vec<(String, Value)>, Signal> {
        let mut out = Vec::with_capacity(free_vars.len());
        for name in free_vars {
            let b = self.env.get(name).ok_or_else(|| {
                self.trap_error(
                    format!("cannot capture undefined outer binding `{name}`"),
                    Some(span),
                )
            })?;
            out.push((name.clone(), b.value.clone()));
        }
        Ok(out)
    }

    fn build_predicate_lambda(
        &self,
        fields: &BTreeMap<String, Value>,
        clause: &PredicateClause,
    ) -> Result<Rc<crate::model::Computation>, Signal> {
        let captures = self.capture_vars(&clause.free_vars, clause.span)?;
        let param_space = Rc::new(Shape {
            fields: fields.clone(),
            predicate: None,
        });
        Ok(Rc::new(crate::model::Computation::PredicateLambda {
            origin: clause.origin,
            param_space,
            captures,
            lexical_finals: self.env.lexical_finals(),
            expr: Rc::new((*clause.expr).clone()),
        }))
    }

    #[inline(never)]
    pub(super) fn eval_tuple_lit(&mut self, items: &[Expr]) -> Result<Completion, Signal> {
        let mut vals = Vec::with_capacity(items.len());
        for item in items {
            vals.push(self.eval_value(item)?);
        }
        Ok(Completion::Value(Value::Seq(vals.into())))
    }

    #[inline(never)]
    pub(super) fn eval_tuple_shape_expr(&mut self, items: &[Expr]) -> Result<Completion, Signal> {
        let mut constraints = Vec::with_capacity(items.len());
        for item in items {
            let c = self.eval_value(item)?;
            sets::require_set(self, &c, Some(item.span))?;
            constraints.push(c);
        }
        Ok(Completion::Value(Value::TupleShape(Rc::new(TupleShape(
            constraints,
        )))))
    }

    pub(super) fn eval_shape_expr(
        &mut self,
        fields: &[ast::ShapeField],
        predicate: Option<&PredicateClause>,
    ) -> EvalResult {
        let mut map = BTreeMap::new();
        for f in fields {
            if map.contains_key(&f.name) {
                return Err(self.trap_error(
                    format!("duplicate field `{}` in shape", f.name),
                    Some(f.span),
                ));
            }
            let c = self.eval_value(&f.constraint)?;
            sets::require_set(self, &c, Some(f.constraint.span))?;
            map.insert(f.name.clone(), c);
        }
        let pred_comp = match predicate {
            Some(p) => Some(self.build_predicate_lambda(&map, p)?),
            None => None,
        };
        Ok(Completion::Value(Value::Shape(Rc::new(Shape {
            fields: map,
            predicate: pred_comp,
        }))))
    }

    #[inline(never)]
    pub(super) fn eval_enumerated_set_expr(&mut self, items: &[Expr]) -> EvalResult {
        let mut vals = Vec::with_capacity(items.len());
        for item in items {
            vals.push(self.eval_value(item)?);
        }
        Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
            EnumeratedSet::from_values(vals),
        ))))
    }

    #[inline(never)]
    pub(super) fn eval_record_lit_expr(&mut self, fields: &[ast::FieldAssign]) -> EvalResult {
        let mut map = BTreeMap::new();
        for f in fields {
            if map.contains_key(&f.name) {
                return Err(self.trap_error(
                    format!("duplicate field `{}` in record literal", f.name),
                    Some(f.span),
                ));
            }
            let v = self.eval_value(&f.value)?;
            map.insert(f.name.clone(), v);
        }
        Ok(Completion::Value(Value::Record(Rc::new(Record(map)))))
    }

    #[inline(never)]
    pub(super) fn eval_predicate_set_expr(
        &mut self,
        var: &str,
        domain: Option<&Expr>,
        predicate: &PredicateClause,
    ) -> EvalResult {
        let dom_val = match domain {
            Some(d) => {
                let v = self.eval_value(d)?;
                sets::require_set(self, &v, Some(d.span))?;
                v
            }

            None => Value::UniversalSet,
        };
        let mut fields = BTreeMap::new();
        fields.insert(var.to_string(), dom_val);
        let pred_comp = self.build_predicate_lambda(&fields, predicate)?;
        let shape = Rc::new(Shape {
            fields,
            predicate: Some(pred_comp),
        });
        Ok(Completion::Value(Value::PredicateSet(Rc::new(
            PredicateSet { shape },
        ))))
    }

    #[inline(never)]
    pub(super) fn eval_enum_def_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        symbols: &[String],
        span: Span,
    ) -> EvalResult {
        let mut set = BTreeSet::new();
        for sym in symbols {
            if !set.insert(sym.clone()) {
                return Err(self.trap_error(format!("duplicate enum symbol `{sym}`"), Some(span)));
            }
        }
        Ok(Completion::Value(Value::Nature(Nature::Enum(Rc::new(
            EnumDef {
                origin,
                symbols: set,
            },
        )))))
    }

    #[inline(never)]
    pub(super) fn eval_struct_def_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        slots: &[ast::StructSlot],
        predicate: Option<&PredicateClause>,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        for s in slots {
            if field_map.contains_key(&s.name) {
                return Err(self.trap_error(
                    format!("duplicate slot `{}` in struct", s.name),
                    Some(s.span),
                ));
            }
            let c = self.eval_value(&s.constraint)?;
            sets::require_set(self, &c, Some(s.constraint.span))?;
            field_map.insert(s.name.clone(), c);
        }
        let mut defaults_map = BTreeMap::new();
        for s in slots {
            if let Some(d_expr) = &s.default {
                let d_val = self.eval_value(d_expr)?;
                let c = field_map.get(&s.name).unwrap();
                self.stability.push(StabilityMode::Strict);
                let ok = sets::belongs(self, &d_val, c, Some(d_expr.span));
                let stab = self.stability.finish_strict(Some(d_expr.span));
                if !ok? {
                    return Err(self.trap_error(
                        format!(
                            "default value {d_val} for slot `{}` does not belong to its constraint {c}",
                            s.name
                        ),
                        Some(d_expr.span),
                    ));
                }
                stab?;
                defaults_map.insert(s.name.clone(), d_val);
            }
        }
        let pred_comp = match predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        let param_order: Vec<String> = slots
            .iter()
            .filter(|s| s.is_pos)
            .map(|s| s.name.clone())
            .collect();
        let def = Rc::new(StructDef::standard_with_order(
            origin,
            shape,
            Rc::new(Record(defaults_map)),
            param_order,
        ));
        Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
    }

    pub(super) fn eval_struct_descriptor_unvalidated(
        &mut self,
        slots: &[ast::StructSlot],
        predicate: Option<&PredicateClause>,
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
            let c = self.eval_value(&s.constraint)?;
            sets::require_set(self, &c, Some(s.constraint.span))?;
            field_map.insert(s.name.clone(), c);
            if s.is_pos {
                param_order.push(s.name.clone());
            }
        }
        let mut defaults_map = BTreeMap::new();
        for s in slots {
            if let Some(d_expr) = &s.default {
                let d_val = self.eval_value(d_expr)?;
                defaults_map.insert(s.name.clone(), d_val);
            }
        }
        let pred_comp = match predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        Ok((shape, Rc::new(Record(defaults_map)), param_order))
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    pub(super) fn eval_lambda_expr(
        &mut self,
        origin: crate::syntax::OriginId,
        params: &[ast::LambdaParam],
        param_predicate: Option<&PredicateClause>,
        result_constraint: Option<&ast::ResultClause>,
        body: &Stmt,
        free_vars: &[String],
        span: Span,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        let mut defaults_map = BTreeMap::new();
        let mut param_names = Vec::with_capacity(params.len());
        for p in params {
            self.env.check_declaration(
                &p.name,
                self.modules.is_boot_site(Some(p.span)),
                Some(p.span),
            )?;
            if field_map.contains_key(&p.name) {
                return Err(self.trap_error(
                    format!("duplicate parameter `{}` in lambda", p.name),
                    Some(p.span),
                ));
            }
            let c = match &p.constraint {
                Some(ce) => {
                    let cv = self.eval_value(ce)?;
                    sets::require_set(self, &cv, Some(ce.span))?;
                    cv
                }

                None => Value::UniversalSet,
            };
            if let Some(d_expr) = &p.default {
                let d_val = self.eval_value(d_expr)?;
                self.stability.push(StabilityMode::Strict);
                let ok = sets::belongs(self, &d_val, &c, Some(d_expr.span));
                let stab = self.stability.finish_strict(Some(d_expr.span));
                if !ok? {
                    return Err(self.trap_error(
                        format!(
                            "default value {d_val} for parameter `{}` does not belong to its constraint {c}",
                            p.name
                        ),
                        Some(d_expr.span),
                    ));
                }
                stab?;
                defaults_map.insert(p.name.clone(), d_val);
            }
            field_map.insert(p.name.clone(), c);
            param_names.push(p.name.clone());
        }
        let pred_comp = match param_predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let param_space = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        let evaluated_result_constraint =
            self.form_result_constraint(result_constraint, &param_space)?;
        let captures = self.capture_vars(free_vars, span)?;
        let param_order: Vec<String> = params
            .iter()
            .filter(|p| p.is_pos)
            .map(|p| p.name.clone())
            .collect();
        let comp = Rc::new(crate::model::Computation::UserLambda {
            origin,
            param_space,
            param_defaults: Rc::new(Record(defaults_map)),
            param_order,
            param_names,
            captures,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: evaluated_result_constraint,
            body: Rc::new(body.clone()),
        });
        Ok(Completion::Value(Value::Computation(comp)))
    }

    #[inline(never)]
    pub(super) fn eval_param_space_expr(
        &mut self,
        params: &[ast::LambdaParam],
        param_predicate: Option<&PredicateClause>,
    ) -> EvalResult {
        let mut field_map = BTreeMap::new();
        let mut order = Vec::new();
        for p in params {
            if field_map.contains_key(&p.name) {
                return Err(self.trap_error(
                    format!("duplicate parameter `{}` in parameter space", p.name),
                    Some(p.span),
                ));
            }
            let c = match &p.constraint {
                Some(ce) => {
                    let cv = self.eval_value(ce)?;
                    sets::require_set(self, &cv, Some(ce.span))?;
                    cv
                }
                None => Value::UniversalSet,
            };
            field_map.insert(p.name.clone(), c);
            if p.is_pos {
                order.push(p.name.clone());
            }
        }
        let mut defaults_map = BTreeMap::new();
        for p in params {
            if let Some(de) = &p.default {
                let dv = self.eval_value(de)?;
                let c = field_map.get(&p.name).unwrap().clone();
                self.stability.push(StabilityMode::Strict);
                let ok = sets::belongs(self, &dv, &c, Some(de.span));
                let stab = self.stability.finish_strict(Some(de.span));
                if !ok? {
                    return Err(self.trap_error(
                        format!(
                            "default value {dv} for parameter `{}` does not belong to its constraint {c}",
                            p.name
                        ),
                        Some(de.span),
                    ));
                }
                stab?;
                defaults_map.insert(p.name.clone(), dv);
            }
        }
        let pred_comp = match param_predicate {
            Some(p) => Some(self.build_predicate_lambda(&field_map, p)?),
            None => None,
        };
        let shape = Rc::new(Shape {
            fields: field_map,
            predicate: pred_comp,
        });
        Ok(Completion::Value(Value::ParamSpace(Rc::new(
            crate::model::ParamSpace {
                shape,
                order,
                defaults: Rc::new(Record(defaults_map)),
            },
        ))))
    }

    #[inline(never)]
    pub(super) fn eval_signature_arrow_expr(
        &mut self,
        lhs: &ast::Expr,
        rhs: &ast::ResultClause,
    ) -> EvalResult {
        let lhs_val = self.eval_value(lhs)?;
        let Value::ParamSpace(ps) = lhs_val else {
            return Err(self.trap_error(
                format!(
                    "`->` requires a `_param_space` on the left-hand side, got {}",
                    lhs_val.nature()
                ),
                Some(lhs.span),
            ));
        };
        if !ps.defaults.0.is_empty() {
            return Err(self.trap_error(
                "signature parameter space cannot have default values",
                Some(lhs.span),
            ));
        }
        let result = self.form_result_constraint(Some(rhs), &ps.shape)?;
        Ok(Completion::Value(Value::Signature(Rc::new(Signature {
            input: ps.shape.clone(),
            param_order: ps.order.clone(),
            result,
        }))))
    }

    #[inline(never)]
    pub(super) fn eval_procedure_signature_expr(&mut self, params: &ast::Expr) -> EvalResult {
        let val = self.eval_value(params)?;
        let Value::ParamSpace(ps) = val else {
            return Err(self.trap_error(
                format!(
                    "procedure signature `fn(...)` requires a `_param_space`, got {}",
                    val.nature()
                ),
                Some(params.span),
            ));
        };
        if !ps.defaults.0.is_empty() {
            return Err(self.trap_error(
                "procedure signature parameter space cannot have default values",
                Some(params.span),
            ));
        }
        Ok(Completion::Value(Value::Signature(Rc::new(Signature {
            input: ps.shape.clone(),
            param_order: ps.order.clone(),
            result: None,
        }))))
    }

    pub(super) fn form_result_constraint(
        &mut self,
        clause: Option<&ast::ResultClause>,
        input: &Rc<Shape>,
    ) -> Result<Option<ResultConstraint>, Signal> {
        let Some(clause) = clause else {
            return Ok(None);
        };
        if !clause.dependent {
            let value = self.eval_value(&clause.expr)?;
            sets::require_set(self, &value, Some(clause.span))?;
            return Ok(Some(ResultConstraint::Fixed(value)));
        }
        let computation = Rc::new(crate::model::Computation::UserLambda {
            origin: clause.origin,
            param_space: input.clone(),
            param_defaults: Rc::new(Record::empty()),
            param_order: Vec::new(),
            param_names: input.fields.keys().cloned().collect(),
            captures: self.capture_vars(&clause.captures, clause.span)?,
            lexical_finals: self.env.lexical_finals(),
            result_constraint: None,
            body: Rc::new(Stmt {
                span: clause.span,
                kind: StmtKind::Expr(clause.expr.clone()),
            }),
        });
        if self.result_formation_depth > 0 {
            self.pending_result_purity
                .push((computation.clone(), clause.span));
        } else if !crate::eval::analysis::is_comp_pure(self, &computation) {
            return Err(self.trap_error(
                "dependent result expression must be pure",
                Some(clause.span),
            ));
        }
        Ok(Some(ResultConstraint::Dependent(DependentResult::new(
            computation,
        ))))
    }
}
