use super::*;

impl Evaluator {
    pub(super) fn eval_binary(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
    ) -> EvalResult {
        // Short-circuit boolean operators first (with registry-stability absence isolation).
        if op == BinaryOp::And {
            let cur_mode = self.stability.mode();
            self.stability.push(cur_mode);
            let lv_res = self.eval_value(left);
            let frame_l = self.stability.pop();
            let lv = lv_res?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if !lb {
                self.stability.merge_absences(frame_l.open_absences);
                return Ok(Completion::Value(Value::Bool(false)));
            }
            self.stability.push(cur_mode);
            let rv_res = self.eval_value(right);
            let frame_r = self.stability.pop();
            let rv = rv_res?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            if rb {
                self.stability.merge_absences(frame_l.open_absences);
            }
            self.stability.merge_absences(frame_r.open_absences);
            return Ok(Completion::Value(Value::Bool(rb)));
        }
        if op == BinaryOp::Or {
            let cur_mode = self.stability.mode();
            self.stability.push(cur_mode);
            let lv_res = self.eval_value(left);
            let frame_l = self.stability.pop();
            let lv = lv_res?;
            let lb = sets::check_is_bool(self, &lv, Some(left.span))?;
            if lb {
                self.stability.merge_absences(frame_l.open_absences);
                return Ok(Completion::Value(Value::Bool(true)));
            }
            self.stability.push(cur_mode);
            let rv_res = self.eval_value(right);
            let frame_r = self.stability.pop();
            let rv = rv_res?;
            let rb = sets::check_is_bool(self, &rv, Some(right.span))?;
            if !rb {
                self.stability.merge_absences(frame_l.open_absences);
            }
            self.stability.merge_absences(frame_r.open_absences);
            return Ok(Completion::Value(Value::Bool(rb)));
        }

        let lv = self.eval_value(left)?;
        let rv = self.eval_value(right)?;

        match op {
            BinaryOp::Eq => Ok(Completion::Value(Value::Bool(same(&lv, &rv)))),
            BinaryOp::Ne => Ok(Completion::Value(Value::Bool(!same(&lv, &rv)))),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let ord = sets::orderable_cmp(self, &lv, &rv, Some(span))?;
                let b = match op {
                    BinaryOp::Lt => ord == std::cmp::Ordering::Less,
                    BinaryOp::Le => ord != std::cmp::Ordering::Greater,
                    BinaryOp::Gt => ord == std::cmp::Ordering::Greater,
                    BinaryOp::Ge => ord != std::cmp::Ordering::Less,
                    _ => unreachable!(),
                };
                Ok(Completion::Value(Value::Bool(b)))
            }

            BinaryOp::In => {
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::Bool(sets::belongs(
                    self,
                    &lv,
                    &rv,
                    Some(span),
                )?)))
            }

            BinaryOp::NotIn => {
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::Bool(!sets::belongs(
                    self,
                    &lv,
                    &rv,
                    Some(span),
                )?)))
            }

            BinaryOp::Union => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Union(lv, rv),
                ))))
            }

            BinaryOp::Diff => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                let comp = Value::ComposedSet(Rc::new(ComposedSet::Complement(rv)));
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Intersection(lv, comp),
                ))))
            }

            BinaryOp::Intersect => {
                sets::require_set(self, &lv, Some(left.span))?;
                sets::require_set(self, &rv, Some(right.span))?;
                Ok(Completion::Value(Value::ComposedSet(Rc::new(
                    ComposedSet::Intersection(lv, rv),
                ))))
            }

            BinaryOp::RangeHalf | BinaryOp::RangeClosed => {
                if !same_nature(&lv.nature(), &rv.nature()) {
                    return Err(self.trap_error(
                        format!(
                            "range bounds must have the same nature, got {} and {}",
                            lv.nature(),
                            rv.nature()
                        ),
                        Some(span),
                    ));
                }
                if !sets::is_orderable_nature(self, &lv.nature()) {
                    return Err(self.trap_error(
                        format!(
                            "range bounds nature {} does not implement `_Orderable`",
                            lv.nature()
                        ),
                        Some(span),
                    ));
                }
                let kind = if op == BinaryOp::RangeClosed {
                    RangeKind::Closed
                } else {
                    RangeKind::HalfOpen
                };
                Ok(Completion::Value(Value::RangeSet(Rc::new(
                    RangeSet::two_bounded(lv, rv, kind),
                ))))
            }

            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                self.eval_binary_arith(op, lv, rv, span)
            }
            BinaryOp::And | BinaryOp::Or => unreachable!(),
        }
    }

    pub(super) fn eval_compound_op(
        &mut self,
        op: BinaryOp,
        lv: Value,
        rv: Value,
        span: Span,
    ) -> EvalResult {
        match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod => {
                self.eval_binary_arith(op, lv, rv, span)
            }
            _ => unreachable!("invalid compound assignment operator"),
        }
    }

    fn eval_binary_arith(&mut self, op: BinaryOp, lv: Value, rv: Value, span: Span) -> EvalResult {
        let (trait_opt, trait_name, method_name) = match op {
            BinaryOp::Add => (self.registry.add_trait.clone(), "_Add", "add"),
            BinaryOp::Sub => (self.registry.sub_trait.clone(), "_Sub", "sub"),
            BinaryOp::Mul => (self.registry.mul_trait.clone(), "_Mul", "mul"),
            BinaryOp::Div => (self.registry.div_trait.clone(), "_Div", "div"),
            BinaryOp::Mod => (self.registry.rem_trait.clone(), "_Rem", "rem"),
            _ => unreachable!("non-arithmetic binary operator"),
        };

        // Pre-bootstrap or built-in `int` fast path when `int` implements the registered trait.
        if let Value::Int(a) = &lv {
            let int_enabled = match &trait_opt {
                Some(tr) => self.registry.implements(tr, &Nature::Int),
                None => true,
            };
            if int_enabled {
                if let Value::Int(b) = &rv {
                    let out = match op {
                        BinaryOp::Add => a.add(b),
                        BinaryOp::Sub => a.sub(b),
                        BinaryOp::Mul => a.mul(b),
                        BinaryOp::Div => a.div(b).ok_or_else(|| {
                            self.trap_error("integer division by zero", Some(span))
                        })?,
                        BinaryOp::Mod => a.rem(b).ok_or_else(|| {
                            self.trap_error("integer remainder by zero", Some(span))
                        })?,
                        _ => unreachable!(),
                    };
                    return Ok(Completion::Value(Value::Int(out)));
                }
                let expected = match op {
                    BinaryOp::Div | BinaryOp::Mod => "`int \\ {0}`",
                    _ => "`int`",
                };
                return Err(self.trap_error(
                    format!(
                        "`int` {trait_name} right-hand operand must belong to {expected}, got {}",
                        rv.nature()
                    ),
                    Some(span),
                ));
            }
        }

        let Some(tr) = trait_opt else {
            return Err(self.trap_error(
                format!(
                    "arithmetic operator requires `int` operands, got {} and {}",
                    lv.nature(),
                    rv.nature()
                ),
                Some(span),
            ));
        };

        let nat = lv.nature();
        let Some(impl_sv) = self.registry.get_implementation(&tr, &nat) else {
            return Err(self.trap_error(
                format!("nature {nat} does not implement `{trait_name}`"),
                Some(span),
            ));
        };
        let op_fn = impl_sv
            .members
            .get(method_name)
            .ok_or_else(|| {
                self.trap_error(
                    format!("`{trait_name}` implementation missing `{method_name}`"),
                    Some(span),
                )
            })?
            .clone();

        let mut args = BTreeMap::new();
        args.insert("self".to_string(), lv);
        args.insert("rhs".to_string(), rv);
        let arg_rec = Value::Record(Rc::new(Record(args)));

        match call::invoke_value_direct(self, &op_fn, arg_rec, Some(span))? {
            Completion::Value(v) => Ok(Completion::Value(v)),
            Completion::NoValue => Err(self.trap_error(
                format!("`{trait_name}.{method_name}` completed without yielding a value"),
                Some(span),
            )),
        }
    }

    pub(super) fn eval_unary_neg(&mut self, val: Value, span: Span) -> EvalResult {
        let trait_opt = self.registry.neg_trait.clone();

        // Pre-bootstrap or built-in `int` fast path when `int` implements `_Neg`.
        if let Value::Int(a) = &val {
            let int_enabled = match &trait_opt {
                Some(tr) => self.registry.implements(tr, &Nature::Int),
                None => true,
            };
            if int_enabled {
                return Ok(Completion::Value(Value::Int(a.neg())));
            }
        }

        let Some(tr) = trait_opt else {
            return Err(self.trap_error(
                format!("unary `-` requires an `int`, got {}", val.nature()),
                Some(span),
            ));
        };

        let nat = val.nature();
        let Some(impl_sv) = self.registry.get_implementation(&tr, &nat) else {
            return Err(self.trap_error(
                format!("nature {nat} does not implement `_Neg`"),
                Some(span),
            ));
        };
        let op_fn = impl_sv
            .members
            .get("neg")
            .ok_or_else(|| self.trap_error("`_Neg` implementation missing `neg`", Some(span)))?
            .clone();

        let mut args = BTreeMap::new();
        args.insert("self".to_string(), val);
        let arg_rec = Value::Record(Rc::new(Record(args)));

        match call::invoke_value_direct(self, &op_fn, arg_rec, Some(span))? {
            Completion::Value(v) => Ok(Completion::Value(v)),
            Completion::NoValue => {
                Err(self.trap_error("`_Neg.neg` completed without yielding a value", Some(span)))
            }
        }
    }

    pub(super) fn eval_deref(&mut self, value: Value, span: Span) -> EvalResult {
        if !enumeration::live(self, &value, Some(span))? {
            return Err(self.trap_error(
                format!("cannot dereference value {value} (can_deref returned false)"),
                Some(span),
            ));
        }
        enumeration::read(self, &value, Some(span)).map(Completion::Value)
    }

    pub(super) fn eval_member(
        &self,
        obj: &Value,
        field: &str,
        span: Span,
    ) -> Result<Value, Signal> {
        match obj {
            Value::Trait(tr) => Ok(Value::TraitDispatcher(tr.clone(), Rc::from(field))),
            Value::Record(r) => r.0.get(field).cloned().ok_or_else(|| {
                self.trap_error(format!("record has no field `{field}`"), Some(span))
            }),
            Value::StructValue(sv) => sv.members.get(field).cloned().ok_or_else(|| {
                self.trap_error(
                    format!(
                        "struct-value of {} has no member `{field}`",
                        Nature::Struct(sv.def.clone())
                    ),
                    Some(span),
                )
            }),
            Value::Nature(Nature::Enum(ed)) => {
                if ed.symbols.contains(field) {
                    Ok(Value::EnumValue(Rc::new(EnumValue {
                        def: ed.clone(),
                        symbol: field.to_string(),
                    })))
                } else {
                    Err(self.trap_error(format!("enum has no symbol `{field}`"), Some(span)))
                }
            }

            other => Err(self.trap_error(
                format!(
                    "cannot access member `.{field}` on value of nature {}",
                    other.nature()
                ),
                Some(span),
            )),
        }
    }
}
