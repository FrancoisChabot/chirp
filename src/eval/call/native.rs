use super::*;
use crate::eval::enumeration;

/// Core native dispatch (populated with full `__chirp_boot` intrinsics in Phase 5).
pub(super) fn invoke_native(
    eval: &mut Evaluator,
    id: NativeId,
    _captures: &[Value],
    arg_record: Value,
    span: Option<Span>,
) -> EvalResult {
    let Value::Record(rec) = &arg_record else {
        return Err(eval.trap_error("expected record argument for native call", span));
    };
    if eval.pure_eval_depth > 0
        && !id.is_pure()
        && !matches!(
            id,
            NativeId::ComputeInvoke
                | NativeId::NaturesMakeStruct
                | NativeId::NaturesMakeEnum
                | NativeId::TraitsMake
        )
    {
        return Err(eval.trap_error(
            format!(
                "side-effecting operation `{}` is not permitted during pure evaluation",
                id.name()
            ),
            span,
        ));
    }
    match id {
        NativeId::ValuesSame => {
            let l = rec.0.get("left").unwrap();
            let r = rec.0.get("right").unwrap();
            Ok(Completion::Value(Value::Bool(same(l, r))))
        }

        NativeId::NaturesNatureOf => {
            let v = rec.0.get("v").or_else(|| rec.0.values().next()).unwrap();
            Ok(Completion::Value(Value::Nature(v.nature())))
        }
        NativeId::NaturesNatureKind => {
            let Some(Value::Nature(nature)) = rec.0.get("n") else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let symbol = match nature {
                Nature::Struct(_) => "structure",
                Nature::Enum(_) => "enumeration",
                Nature::Finite(_) => "minted",
                _ => "builtin",
            };
            Ok(Completion::Value(Value::EnumValue(Rc::new(EnumValue {
                def: Nature::kind_enum(),
                symbol: symbol.to_owned(),
            }))))
        }

        NativeId::NaturesConstructionArgs => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            Ok(Completion::Value(Value::Shape(Rc::new(
                construction_args_shape(eval, n, span)?,
            ))))
        }

        NativeId::NaturesConstructionDefaults => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            Ok(Completion::Value(Value::Record(Rc::new(
                construction_defaults_record(eval, n, span)?,
            ))))
        }

        NativeId::NaturesConstructionOrder => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let order = construction_order(eval, n, span)?;
            Ok(Completion::Value(param_order_to_seq_value(&order)))
        }

        NativeId::CallableDefaultParamOrder => {
            Ok(Completion::Value(Value::Seq(Rc::from(Vec::new()))))
        }
        NativeId::NaturesResultSpace => {
            let nat = rec.0.get("self").or_else(|| rec.0.get("nature")).unwrap();
            let Value::Nature(n) = nat else {
                return Err(eval.trap_error("expected a nature", span));
            };
            if !n.is_struct() && !matches!(n, Nature::Nature) {
                return Err(eval.trap_error(
                    format!("nature {n} is not callable and has no result space"),
                    span,
                ));
            }
            if let Some(Value::EnumeratedSet(es)) = rec.0.get("params") {
                if es.0.is_empty() {
                    return Ok(Completion::Value(Value::EnumeratedSet(Rc::new(
                        crate::model::EnumeratedSet::empty(),
                    ))));
                }
            }
            Ok(Completion::Value(Value::Nature(n.clone())))
        }

        NativeId::NaturesConstruct => {
            let nat = rec.0.get("self").or_else(|| rec.0.get("nature")).unwrap();
            let params = rec.0.get("params").unwrap();
            let Value::Nature(n) = nat else {
                return Err(eval.trap_error("expected a nature", span));
            };
            construct_nature(eval, n, params, span).map(Completion::Value)
        }

        NativeId::SetsNaturesInSet => {
            let s = rec.0.values().next().unwrap();
            sets::natures_in_set(eval, s, eval.config.proof_budget, span).map(Completion::Value)
        }
        NativeId::SetsEnumerable => {
            let value = rec.0.values().next().unwrap();
            enumeration::is_enumerable(eval, value, span).map(|b| Completion::Value(Value::Bool(b)))
        }

        NativeId::SetsFinite => {
            let value = rec.0.values().next().unwrap();
            enumeration::is_finite(eval, value, span).map(|b| Completion::Value(Value::Bool(b)))
        }

        NativeId::EnumerationCan
        | NativeId::EnumerationFinite
        | NativeId::EnumerationStart
        | NativeId::CursorCanAdvance
        | NativeId::BuiltinCursorCanDeref
        | NativeId::BuiltinCursorDeref
        | NativeId::BuiltinCursorNext => {
            enumeration::invoke_builtin(eval, id, &rec.0["self"], span).map(Completion::Value)
        }
        NativeId::SetsIsSet => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(sets::is_set(eval, v))))
        }
        NativeId::MathIntLe => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_le`", span));
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }

        NativeId::MathCharLe => {
            let (Some(Value::Char(l)), Some(Value::Char(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("expected `char` arguments for `math.char_le`", span));
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }

        NativeId::MathStringLe => {
            let (Some(Value::String(l)), Some(Value::String(r))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(
                    eval.trap_error("expected `string` arguments for `math.string_le`", span)
                );
            };
            Ok(Completion::Value(Value::Bool(l <= r)))
        }

        NativeId::MathIntAdd => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_add`", span));
            };
            Ok(Completion::Value(Value::Int(l.add(r))))
        }

        NativeId::MathIntSub => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_sub`", span));
            };
            Ok(Completion::Value(Value::Int(l.sub(r))))
        }

        NativeId::MathIntMul => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_mul`", span));
            };
            Ok(Completion::Value(Value::Int(l.mul(r))))
        }

        NativeId::MathIntDiv => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_div`", span));
            };
            let q = l
                .div(r)
                .ok_or_else(|| eval.trap_error("integer division by zero", span))?;
            Ok(Completion::Value(Value::Int(q)))
        }

        NativeId::MathIntRem => {
            let (Some(Value::Int(l)), Some(Value::Int(r))) = (rec.0.get("self"), rec.0.get("rhs"))
            else {
                return Err(eval.trap_error("expected `int` arguments for `math.int_rem`", span));
            };
            let rem = l
                .rem(r)
                .ok_or_else(|| eval.trap_error("integer remainder by zero", span))?;
            Ok(Completion::Value(Value::Int(rem)))
        }

        NativeId::MathIntNeg => {
            let Some(Value::Int(v)) = rec.0.get("self") else {
                return Err(eval.trap_error("expected `int` argument for `math.int_neg`", span));
            };
            Ok(Completion::Value(Value::Int(v.neg())))
        }

        NativeId::StrLen => {
            let Some(Value::String(s)) = rec.0.get("src") else {
                return Err(eval.trap_error("expected `string` argument for `str.len`", span));
            };
            let len = crate::model::bigint::ChirpInt::from_u64(s.len() as u64);
            Ok(Completion::Value(Value::Int(len)))
        }

        NativeId::StrCanIndex => {
            let (Some(Value::String(s)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.can_index`", span));
            };
            let ok = matches!(
                idx,
                Value::Int(i) if i.to_usize_checked().is_some_and(|n| n < s.len())
            );
            Ok(Completion::Value(Value::Bool(ok)))
        }

        NativeId::StrIndex => {
            let (Some(Value::String(s)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.index`", span));
            };
            let Value::Int(idx_int) = idx_val else {
                return Err(eval.trap_error(
                    format!("string index must be an `int`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(idx) = idx_int.to_usize_checked() else {
                return Err(eval.trap_error(format!("index {idx_int} out of bounds"), span));
            };
            let Some(cp) = s.get(idx) else {
                return Err(eval.trap_error(
                    format!("index {idx} out of bounds for string of length {}", s.len()),
                    span,
                ));
            };
            Ok(Completion::Value(Value::Char(cp)))
        }

        NativeId::StrSlice => {
            let (Some(Value::String(s)), Some(Value::Int(start_int)), Some(Value::Int(end_int))) =
                (rec.0.get("src"), rec.0.get("start"), rec.0.get("end"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.slice`", span));
            };
            let (Some(start), Some(end)) =
                (start_int.to_usize_checked(), end_int.to_usize_checked())
            else {
                return Err(eval.trap_error("`str.slice` bounds out of range", span));
            };
            if start > end || end > s.len() {
                return Err(eval.trap_error(
                    format!(
                        "`str.slice` bounds {start}..{end} out of bounds for string of length {}",
                        s.len()
                    ),
                    span,
                ));
            }
            let sliced =
                crate::model::ChirpString::from_codepoints(s.as_slice()[start..end].to_vec());
            Ok(Completion::Value(Value::String(sliced)))
        }

        NativeId::StrConcat => {
            let (Some(Value::String(left)), Some(Value::String(right))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("invalid arguments for `str.concat`", span));
            };
            let mut out = Vec::with_capacity(left.len() + right.len());
            out.extend_from_slice(left.as_slice());
            out.extend_from_slice(right.as_slice());
            Ok(Completion::Value(Value::String(
                crate::model::ChirpString::from_codepoints(out),
            )))
        }

        NativeId::StrFromChars => {
            let Some(Value::Seq(items)) = rec.0.get("chars") else {
                return Err(eval.trap_error("invalid argument for `str.from_chars`", span));
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items.iter() {
                let Value::Char(cp) = item else {
                    return Err(
                        eval.trap_error("`str.from_chars` requires a `_seq_of(char)`", span)
                    );
                };
                out.push(*cp);
            }
            Ok(Completion::Value(Value::String(
                crate::model::ChirpString::from_codepoints(out),
            )))
        }

        NativeId::StrDisplay => {
            let Some(val) = rec.0.get("value") else {
                return Err(eval.trap_error("invalid argument for `str.display`", span));
            };
            Ok(Completion::Value(Value::String(
                crate::model::ChirpString::from_str(&val.to_string()),
            )))
        }

        NativeId::SeqCanIndex => {
            let (Some(Value::Seq(items)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.can_index`", span));
            };
            let ok = matches!(
                idx,
                Value::Int(i) if i.to_usize_checked().is_some_and(|n| n < items.len())
            );
            Ok(Completion::Value(Value::Bool(ok)))
        }

        NativeId::SeqIndex => {
            let (Some(Value::Seq(items)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.index`", span));
            };
            let Value::Int(idx_int) = idx_val else {
                return Err(eval.trap_error(
                    format!("sequence index must be an `int`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(idx) = idx_int.to_usize_checked() else {
                return Err(eval.trap_error(format!("index {idx_int} out of bounds"), span));
            };
            let Some(item) = items.get(idx) else {
                return Err(eval.trap_error(
                    format!(
                        "index {idx} out of bounds for sequence of length {}",
                        items.len()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(item.clone()))
        }

        NativeId::SeqLen => {
            let Some(Value::Seq(items)) = rec.0.get("s") else {
                return Err(eval.trap_error("invalid argument for `_seq_len`", span));
            };
            Ok(Completion::Value(Value::Int(
                crate::model::ChirpInt::from_i64(items.len() as i64),
            )))
        }

        NativeId::SeqOf => {
            let Some(elem) = rec.0.get("elem") else {
                return Err(eval.trap_error("invalid argument for `_seq_of`", span));
            };
            sets::require_set(eval, elem, span)?;
            Ok(Completion::Value(Value::SeqOfSet(Rc::new(
                crate::model::SeqOfSet(elem.clone()),
            ))))
        }

        NativeId::SeqPush => {
            let (Some(Value::Seq(items)), Some(value)) = (rec.0.get("xs"), rec.0.get("value"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.push`", span));
            };
            let mut out = Vec::with_capacity(items.len() + 1);
            out.extend_from_slice(items);
            out.push(value.clone());
            Ok(Completion::Value(Value::Seq(Rc::from(out))))
        }

        NativeId::SeqConcat => {
            let (Some(Value::Seq(left)), Some(Value::Seq(right))) =
                (rec.0.get("left"), rec.0.get("right"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.concat`", span));
            };
            let mut out = Vec::with_capacity(left.len() + right.len());
            out.extend_from_slice(left);
            out.extend_from_slice(right);
            Ok(Completion::Value(Value::Seq(Rc::from(out))))
        }

        NativeId::SeqSlice => {
            let (Some(Value::Seq(items)), Some(Value::Int(start_int)), Some(Value::Int(end_int))) =
                (rec.0.get("xs"), rec.0.get("start"), rec.0.get("end"))
            else {
                return Err(eval.trap_error("invalid arguments for `seq.slice`", span));
            };
            let (Some(start), Some(end)) =
                (start_int.to_usize_checked(), end_int.to_usize_checked())
            else {
                return Err(eval.trap_error("`seq.slice` bounds out of range", span));
            };
            if start > end || end > items.len() {
                return Err(eval.trap_error(
                    format!(
                        "`seq.slice` bounds {start}..{end} out of bounds for sequence of length {}",
                        items.len()
                    ),
                    span,
                ));
            }
            Ok(Completion::Value(Value::Seq(Rc::from(
                items[start..end].to_vec(),
            ))))
        }

        NativeId::UnicodeIsXidStart
        | NativeId::UnicodeIsXidContinue
        | NativeId::UnicodeIsWhitespace
        | NativeId::UnicodeIsAlphabetic
        | NativeId::UnicodeIsNumeric
        | NativeId::UnicodeIsLowercase
        | NativeId::UnicodeIsUppercase
        | NativeId::UnicodeIsControl => {
            let Some(Value::Char(cp)) = rec.0.get("c") else {
                return Err(eval.trap_error(
                    format!("invalid argument for `{}`", id.name()),
                    span,
                ));
            };
            let result = cp.as_char().is_some_and(|ch| match id {
                NativeId::UnicodeIsXidStart => unicode_ident::is_xid_start(ch),
                NativeId::UnicodeIsXidContinue => unicode_ident::is_xid_continue(ch),
                NativeId::UnicodeIsWhitespace => ch.is_whitespace(),
                NativeId::UnicodeIsAlphabetic => ch.is_alphabetic(),
                NativeId::UnicodeIsNumeric => ch.is_numeric(),
                NativeId::UnicodeIsLowercase => ch.is_lowercase(),
                NativeId::UnicodeIsUppercase => ch.is_uppercase(),
                NativeId::UnicodeIsControl => ch.is_control(),
                _ => unreachable!(),
            });
            Ok(Completion::Value(Value::Bool(result)))
        }

        NativeId::CharCodePoint => {
            let Some(Value::Char(cp)) = rec.0.get("c") else {
                return Err(eval.trap_error("invalid argument for `char.code_point`", span));
            };
            Ok(Completion::Value(Value::Int(
                crate::model::ChirpInt::from_i64(i64::from(cp.as_u32())),
            )))
        }

        NativeId::CharFromCodePoint => {
            let Some(Value::Int(cp_int)) = rec.0.get("cp") else {
                return Err(eval.trap_error("invalid argument for `char.from_code_point`", span));
            };
            let Some(raw) = cp_int
                .to_usize_checked()
                .and_then(|n| u32::try_from(n).ok())
            else {
                return Err(eval.trap_error(
                    format!("`char.from_code_point` value {cp_int} is not a Unicode scalar value"),
                    span,
                ));
            };
            let Some(ch) = char::from_u32(raw) else {
                return Err(eval.trap_error(
                    format!("`char.from_code_point` value {cp_int} is not a Unicode scalar value"),
                    span,
                ));
            };
            Ok(Completion::Value(Value::Char(
                crate::model::CodePoint::from_char(ch),
            )))
        }

        NativeId::LabelsName => {
            let Some(Value::LabelSet(label)) = rec.0.get("label") else {
                return Err(eval.trap_error("invalid argument for `_label_name`", span));
            };
            Ok(Completion::Value(Value::String(
                crate::model::ChirpString::from_str(&label.0),
            )))
        }

        NativeId::RecordsLabels => {
            let Some(Value::Record(r)) = rec.0.get("record") else {
                return Err(eval.trap_error("invalid argument for `_record_labels`", span));
            };
            let labels: Vec<Value> =
                r.0.keys()
                    .map(|k| Value::LabelSet(Rc::new(crate::model::LabelSet(k.clone()))))
                    .collect();
            Ok(Completion::Value(Value::Seq(Rc::from(labels))))
        }

        NativeId::RecordsHas => {
            let (Some(Value::Record(r)), Some(Value::LabelSet(label))) =
                (rec.0.get("record"), rec.0.get("label"))
            else {
                return Err(eval.trap_error("invalid arguments for `_record_has`", span));
            };
            Ok(Completion::Value(Value::Bool(r.0.contains_key(&label.0))))
        }

        NativeId::RecordsGet => {
            let (Some(Value::Record(r)), Some(Value::LabelSet(label))) =
                (rec.0.get("record"), rec.0.get("label"))
            else {
                return Err(eval.trap_error("invalid arguments for `_record_get`", span));
            };
            let Some(v) = r.0.get(&label.0) else {
                return Err(eval.trap_error(format!("record has no key `{}`", label.0), span));
            };
            Ok(Completion::Value(v.clone()))
        }

        NativeId::RecordsWith => {
            let (Some(Value::Record(r)), Some(Value::LabelSet(label)), Some(val)) =
                (rec.0.get("record"), rec.0.get("label"), rec.0.get("value"))
            else {
                return Err(eval.trap_error("invalid arguments for `_record_with`", span));
            };
            let mut fields = r.0.clone();
            fields.insert(label.0.clone(), val.clone());
            Ok(Completion::Value(Value::Record(Rc::new(Record(fields)))))
        }

        NativeId::ShapesFields => {
            let Some(Value::Shape(sh)) = rec.0.get("shape") else {
                return Err(eval.trap_error("invalid argument for `_shape_fields`", span));
            };
            Ok(Completion::Value(Value::Record(Rc::new(Record(
                sh.fields.clone(),
            )))))
        }

        NativeId::ParamsStripDefaults => {
            let Some(Value::ParamSpace(ps)) = rec.0.get("p") else {
                return Err(eval.trap_error("invalid argument for `_strip_defaults`", span));
            };
            Ok(Completion::Value(Value::ParamSpace(Rc::new(
                crate::model::ParamSpace {
                    shape: ps.shape.clone(),
                    order: ps.order.clone(),
                    defaults: Rc::new(Record::empty()),
                },
            ))))
        }

        NativeId::TraitCanIndex => {
            let (Some(Value::Trait(tr)), Some(idx)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `trait.can_index`", span));
            };
            let ok = if let Value::Nature(nat) = idx {
                let has_impl = eval.get_trait_implementation(tr, nat, span)?.is_some();
                if !has_impl && !eval.registry.is_pair_absence_permanent(tr, nat) {
                    eval.stability.record_open_absence(tr);
                }
                has_impl
            } else {
                false
            };
            Ok(Completion::Value(Value::Bool(ok)))
        }

        NativeId::TraitIndex => {
            let (Some(Value::Trait(tr)), Some(idx_val)) = (rec.0.get("self"), rec.0.get("index"))
            else {
                return Err(eval.trap_error("invalid arguments for `trait.index`", span));
            };
            let Value::Nature(nat) = idx_val else {
                return Err(eval.trap_error(
                    format!("trait index must be a `_nature`, got {}", idx_val.nature()),
                    span,
                ));
            };
            let Some(sv) = eval.get_trait_implementation(tr, nat, span)? else {
                return Err(eval.trap_error(
                    format!(
                        "nature {nat} does not implement trait@{}",
                        tr.factory.origin()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(Value::StructValue(sv)))
        }

        NativeId::SetsDescribeRange => {
            let Some(Value::RangeSet(range)) = rec.0.get("r") else {
                return Err(eval.trap_error("expected a range", span));
            };
            let describe_endpoint = |bound: Option<&RangeBound>| {
                let record = match bound {
                    Some(bound) => Record(BTreeMap::from([
                        ("value".to_owned(), bound.value.clone()),
                        ("inclusive".to_owned(), Value::Bool(bound.inclusive)),
                    ])),
                    None => Record::empty(),
                };
                Value::Record(Rc::new(record))
            };
            let descriptor = Record(BTreeMap::from([
                ("lower".to_owned(), describe_endpoint(range.lower.as_ref())),
                ("upper".to_owned(), describe_endpoint(range.upper.as_ref())),
            ]));
            Ok(Completion::Value(Value::Record(Rc::new(descriptor))))
        }

        NativeId::ComputePromise => {
            let cond = rec.0.values().next().unwrap();
            match cond {
                Value::Bool(true) => Ok(Completion::NoValue),
                Value::Bool(false) => Err(eval.trap_panic("promise failed", span)),
                other => Err(eval.trap_error(
                    format!("`_promise` requires a bool, got {}", other.nature()),
                    span,
                )),
            }
        }

        NativeId::ComputePanic => {
            let msg = rec.0.get("message").unwrap();
            match msg {
                Value::String(s) => Err(eval.trap_panic(s.to_string(), span)),
                other => Err(eval.trap_error(
                    format!("`_panic` requires a string, got {}", other.nature()),
                    span,
                )),
            }
        }

        NativeId::IoPrint => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().print(&v.to_string());
            Ok(Completion::NoValue)
        }

        NativeId::IoWrite => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().write(&v.to_string());
            Ok(Completion::NoValue)
        }

        NativeId::IoEprint => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().eprint(&v.to_string());
            Ok(Completion::NoValue)
        }

        NativeId::IoEwrite => {
            let v = rec.0.values().next().unwrap();
            eval.io.borrow_mut().ewrite(&v.to_string());
            Ok(Completion::NoValue)
        }

        NativeId::OriginsMint => Ok(Completion::Value(Value::Origin(eval.mint_origin(span)))),
        NativeId::ShapesMake => {
            let fields = rec.0.get("fields").unwrap().clone();
            let inv_raw = rec.0.get("invariant").unwrap().clone();
            let inv = if same(
                &inv_raw,
                &crate::boot::intrinsics::absent_invariant_sentinel(),
            ) {
                None
            } else {
                Some(inv_raw)
            };
            let sh = eval.make_shape(fields, inv, span)?;
            Ok(Completion::Value(Value::Shape(sh)))
        }

        NativeId::NaturesMakeStruct => {
            let shape = rec.0.get("shape").unwrap().clone();
            let defaults = rec.0.get("defaults").unwrap().clone();
            let order_val = rec.0.get("order").cloned();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_struct", span)?;
            let def = eval.make_struct(shape, defaults, order_val, Some(origin), span)?;
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }

        NativeId::NaturesMakeEnum => {
            let symbols = rec.0.get("symbols").unwrap().clone();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_enum", span)?;
            let def = eval.make_enum(symbols, Some(origin), span)?;
            Ok(Completion::Value(Value::Nature(Nature::Enum(def))))
        }

        NativeId::TraitsMake => {
            let factory = rec.0.get("factory").unwrap().clone();
            let origin_val = rec.0.get("origin").unwrap();
            let origin = eval.resolve_origin_arg(origin_val, "_make_trait", span)?;
            let tr = eval.make_trait(factory, Some(origin), span)?;
            Ok(Completion::Value(Value::Trait(tr)))
        }

        NativeId::TraitsInterface => {
            let tr_val = rec.0.values().next().unwrap().clone();
            let Value::Trait(_) = &tr_val else {
                return Err(eval.trap_error(
                    format!("`_interface_of` expects a trait, got {}", tr_val.nature()),
                    span,
                ));
            };
            let mut fields = BTreeMap::new();
            fields.insert("nature".to_string(), Value::Nature(Nature::Nature));
            let curried = Computation::Native {
                id: NativeId::TraitsInterfaceCurried,
                origin: crate::syntax::OriginId::Builtin(200),
                param_space: Rc::new(Shape {
                    fields,
                    predicate: None,
                }),
                param_defaults: Rc::new(Record::empty()),
                param_order: vec!["nature".to_string()],
                captures: vec![tr_val],
            };
            Ok(Completion::Value(Value::Computation(Rc::new(curried))))
        }

        NativeId::TraitsInterfaceCurried => {
            let nat_val = rec.0.values().next().unwrap();
            let Value::Nature(nat) = nat_val else {
                return Err(
                    eval.trap_error(format!("expected a nature, got {}", nat_val.nature()), span)
                );
            };
            let Value::Trait(tr) = &_captures[0] else {
                unreachable!()
            };
            let def = eval.resolve_interface(tr, nat, span)?;
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }

        NativeId::TraitsImplement => {
            let tr_val = rec.0.get("trait").unwrap();
            let on_val = rec.0.get("on").unwrap();
            let impl_val = rec.0.get("impl").unwrap().clone();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implement` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = on_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implement` `on` must be a nature, got {}",
                        on_val.nature()
                    ),
                    span,
                ));
            };
            eval.implement_trait(tr, nat, impl_val, span)?;
            Ok(Completion::NoValue)
        }

        NativeId::TraitsSeal => {
            let tr_val = rec.0.values().next().unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!("`_seal_trait` expects a trait, got {}", tr_val.nature()),
                    span,
                ));
            };
            eval.seal_trait(tr, span)?;
            Ok(Completion::NoValue)
        }

        NativeId::TraitsExclude => {
            let tr_val = rec.0.get("trait").unwrap();
            let on_val = rec.0.get("on").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_exclude` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = on_val else {
                return Err(eval.trap_error(
                    format!("`_exclude` `on` must be a nature, got {}", on_val.nature()),
                    span,
                ));
            };
            eval.exclude_trait(tr, nat, span)?;
            Ok(Completion::NoValue)
        }

        NativeId::TraitsImplements => {
            let tr_val = rec.0.get("trait").unwrap();
            let nat_val = rec.0.get("on").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implements` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = nat_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implements` `on` must be a nature, got {}",
                        nat_val.nature()
                    ),
                    span,
                ));
            };
            let implemented = eval.registry.implements(tr, nat);
            if !implemented && !eval.registry.is_pair_absence_permanent(tr, nat) {
                eval.stability.record_open_absence(tr);
            }
            Ok(Completion::Value(Value::Bool(implemented)))
        }

        NativeId::TraitsImplementation => {
            let tr_val = rec.0.get("trait").unwrap();
            let nat_val = rec.0.get("on").unwrap();
            let Value::Trait(tr) = tr_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implementation` `trait` must be a trait, got {}",
                        tr_val.nature()
                    ),
                    span,
                ));
            };
            let Value::Nature(nat) = nat_val else {
                return Err(eval.trap_error(
                    format!(
                        "`_implementation` `on` must be a nature, got {}",
                        nat_val.nature()
                    ),
                    span,
                ));
            };
            let Some(sv) = eval.get_trait_implementation(tr, nat, span)? else {
                return Err(eval.trap_error(
                    format!(
                        "nature {nat} does not implement trait@{}",
                        tr.factory.origin()
                    ),
                    span,
                ));
            };
            Ok(Completion::Value(Value::StructValue(sv)))
        }

        NativeId::ComputeInvoke => {
            let target = rec.0.get("self").unwrap().clone();
            let params = rec.0.get("params").unwrap().clone();
            invoke_value_direct(eval, &target, params, span)
        }

        NativeId::ComputeLambdaParamSpace => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let ps = comp.try_param_space().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Shape(ps)))
        }

        NativeId::ComputeLambdaParamDefaults => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let defs = comp.try_param_defaults().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(Value::Record(defs)))
        }

        NativeId::ComputeLambdaParamOrder => {
            let target = rec.0.values().next().unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            let order = comp.try_param_order().ok_or_else(|| {
                eval.trap_error(
                    "cannot inspect unresolved recursive computation during Phase 1",
                    span,
                )
            })?;
            Ok(Completion::Value(param_order_to_seq_value(&order)))
        }

        NativeId::ComputeLambdaResultSpace => {
            let target = rec.0.get("self").unwrap();
            let params = rec.0.get("params").unwrap();
            let Value::Computation(comp) = target else {
                return Err(eval.trap_error("expected a lambda", span));
            };
            analysis::lambda_result_space(eval, comp, params, span).map(Completion::Value)
        }

        NativeId::ComputeMakeSignature
        | NativeId::ComputeMakeDependentSignature
        | NativeId::ComputeMakeProcedureSignature => {
            let name = id.name();
            let Some(Value::Shape(input)) = rec.0.get("input") else {
                return Err(eval.trap_error(format!("`{name}` `input` must be a shape"), span));
            };
            let param_order =
                parse_and_validate_param_order(eval, &rec.0["order"], input, name, span)?;
            let result = match id {
                NativeId::ComputeMakeSignature => {
                    let set = rec.0["result"].clone();
                    sets::require_set(eval, &set, span)?;
                    Some(ResultConstraint::Fixed(set))
                }

                NativeId::ComputeMakeDependentSignature => {
                    let Value::Computation(result_fn) = &rec.0["result_fn"] else {
                        return Err(eval.trap_error("`result_fn` must be a lambda", span));
                    };
                    if !result_fn
                        .try_param_space()
                        .is_some_and(|space| crate::model::same::same_shape(&space, input))
                        || !result_fn
                            .try_param_defaults()
                            .is_some_and(|defaults| defaults.0.is_empty())
                        || !analysis::is_comp_pure(eval, result_fn)
                    {
                        return Err(eval.trap_error(
                            "`result_fn` must be a pure lambda with the declared input shape and no defaults",
                            span,
                        ));
                    }
                    Some(ResultConstraint::Dependent(
                        crate::model::DependentResult::new(result_fn.clone()),
                    ))
                }

                _ => None,
            };
            Ok(Completion::Value(Value::Signature(Rc::new(
                crate::model::Signature {
                    input: input.clone(),
                    param_order,
                    result,
                },
            ))))
        }

        NativeId::IntrinsicSetInterfaceFactory => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let set_trait = eval
                .registry
                .set_trait
                .clone()
                .expect("intrinsic `_Set` trait must be initialized");
            let def = crate::boot::intrinsics::make_set_interface(n, &set_trait);
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }

        NativeId::IntrinsicCallableInterfaceFactory => {
            let v = rec.0.values().next().unwrap();
            let Value::Nature(n) = v else {
                return Err(eval.trap_error("expected a nature", span));
            };
            let set_trait = eval
                .registry
                .set_trait
                .clone()
                .expect("intrinsic `_Set` trait must be initialized");
            let def = crate::boot::intrinsics::make_callable_interface(n, &set_trait);
            Ok(Completion::Value(Value::Nature(Nature::Struct(def))))
        }

        NativeId::IntrinsicCallableInvokePred => {
            let self_val = rec.0.get("self").unwrap();
            let params_val = rec.0.get("params").unwrap();
            let (ps, _) = resolve_callable_params(eval, self_val, span)?;
            let ok = sets::belongs(eval, params_val, &Value::Shape(ps), span)?;
            Ok(Completion::Value(Value::Bool(ok)))
        }

        NativeId::ComputeIsPure => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(analysis::is_pure(eval, v))))
        }
        NativeId::ComputeIsTerminating => {
            let v = rec.0.values().next().unwrap();
            Ok(Completion::Value(Value::Bool(analysis::is_terminating(
                eval, v,
            ))))
        }

        NativeId::Import => {
            let key_val = rec.0.get("key").unwrap();
            let fmt_val = rec.0.get("format").unwrap();
            let (Value::String(ks), Value::String(fs)) = (key_val, fmt_val) else {
                return Err(eval.trap_error("`_import` arguments must be strings", span));
            };
            let key = ks.to_string();
            let fmt = fs.to_string();
            crate::boot::intrinsics::exec_import(eval, &key, &fmt, span)
        }

        NativeId::SystemRegister => {
            let key_val = rec.0.get("key").unwrap();
            let val = rec.0.get("value").unwrap().clone();
            let Value::String(ks) = key_val else {
                return Err(eval.trap_error("`system.register` key must be a string", span));
            };
            crate::boot::intrinsics::exec_system_register(eval, &ks.to_string(), val, span)
        }

        NativeId::NaturesMintFinite => {
            let count_val = rec.0.values().next().unwrap();
            crate::boot::intrinsics::exec_mint_finite(eval, count_val, span)
        }
        NativeId::ComputeParamSpace => crate::boot::intrinsics::exec_param_space(eval, rec, span),
        NativeId::ComputeIsPredicate => Ok(crate::boot::intrinsics::exec_is_predicate(eval, rec)?),
        NativeId::ComputeIsRangeProducer => {
            Ok(crate::boot::intrinsics::exec_is_range_producer(eval, rec)?)
        }
        NativeId::IoInput => crate::boot::intrinsics::exec_io_input(eval, span),
        NativeId::IoReadStdin => crate::boot::intrinsics::exec_io_read_stdin(eval, span),
        NativeId::TestingExpect => {
            let Some(Value::Bool(cond)) = rec.0.get("cond") else {
                return Err(eval.trap_error("`_expect` requires a bool", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expectation_checks += 1;
                if !*cond {
                    return Err(eval.trap_expectation_failure("condition evaluated to false", span));
                }
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingExpectStdout => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_expect_stdout` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations
                    .expected_stdout
                    .get_or_insert_with(String::new)
                    .push_str(&s.to_string());
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingExpectStderr => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_expect_stderr` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations
                    .expected_stderr
                    .get_or_insert_with(String::new)
                    .push_str(&s.to_string());
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingExpectExit => {
            let Some(Value::Int(ci)) = rec.0.get("code") else {
                return Err(eval.trap_error("`_expect_exit` requires an integer in `u8`", span));
            };
            let Some(code) = ci.to_usize_checked().and_then(|n| u8::try_from(n).ok()) else {
                return Err(eval.trap_error("`_expect_exit` code must belong to `u8`", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expected_exit = Some(code);
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingExpectTestFailure => {
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expect_test_failure = true;
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingExpectWarning => {
            let Some(Value::String(s)) = rec.0.get("code") else {
                return Err(eval.trap_error("`_expect_warning` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.expectations.has_expectations = true;
                eval.expectations.expected_warnings.push(s.to_string());
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingInjectStdin => {
            let Some(Value::String(s)) = rec.0.get("text") else {
                return Err(eval.trap_error("`_inject_stdin` requires a string", span));
            };
            if eval.config.testing_enabled {
                eval.io.borrow_mut().inject_stdin(&s.to_string());
            }
            Ok(Completion::NoValue)
        }

        NativeId::TestingReplaceArgs => {
            let Some(Value::Seq(items)) = rec.0.get("args") else {
                return Err(eval.trap_error("`_replace_args` requires a `_seq_of(string)`", span));
            };
            let mut next_args = Vec::with_capacity(items.len());
            for item in items.iter() {
                let Value::String(s) = item else {
                    return Err(
                        eval.trap_error("`_replace_args` requires a `_seq_of(string)`", span)
                    );
                };
                next_args.push(s.to_string());
            }
            if eval.config.testing_enabled {
                eval.config.args = next_args;
            }
            Ok(Completion::NoValue)
        }

        NativeId::SysArgs => {
            let items: Vec<Value> = eval
                .config
                .args
                .iter()
                .map(|arg| Value::String(crate::model::ChirpString::from_str(arg)))
                .collect();
            Ok(Completion::Value(Value::Seq(Rc::from(items))))
        }

        NativeId::SysProgramFile => {
            let s = eval.config.program_file.as_deref().unwrap_or("");
            Ok(Completion::Value(Value::String(
                crate::model::ChirpString::from_str(s),
            )))
        }

        NativeId::SysExit => {
            let Some(Value::Int(ci)) = rec.0.get("code") else {
                return Err(eval.trap_error("`_sys_exit` requires an integer in `u8`", span));
            };
            let Some(code) = ci.to_usize_checked().and_then(|n| u8::try_from(n).ok()) else {
                return Err(eval.trap_error("`_sys_exit` code must belong to `u8`", span));
            };
            Err(Signal::Exit(code))
        }

        NativeId::BuiltinSetBelongs => {
            crate::boot::intrinsics::exec_builtin_set_belongs(eval, rec, span)
        }
        NativeId::BuiltinSetBelongsRange => {
            crate::boot::intrinsics::exec_builtin_set_belongs_range(eval, rec, span)
        }
        NativeId::ComputePredicates | NativeId::ComputeRangeProducers => {
            let _ = same_nature;
            Err(eval.trap_error(
                format!(
                    "native intrinsic `{}` is a set value, not a callable",
                    id.name()
                ),
                span,
            ))
        }
    }
}
