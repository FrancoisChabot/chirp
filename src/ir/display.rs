use std::fmt::Write;

use crate::ir::types::{
    BasicBlock, GuardOp, Instance, IrResultClause, Op, Template, Terminator, ValId,
};
use crate::syntax::ast::{BinaryOp, UnaryOp};

fn fmt_val(v: ValId) -> String {
    format!("v{}", v.0)
}

fn fmt_vals(vs: &[ValId]) -> String {
    vs.iter()
        .map(|v| fmt_val(*v))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fmt_binop(op: BinaryOp) -> &'static str {
    match op {
        BinaryOp::Or => "||",
        BinaryOp::And => "&&",
        BinaryOp::Eq => "==",
        BinaryOp::Ne => "!=",
        BinaryOp::Lt => "<",
        BinaryOp::Le => "<=",
        BinaryOp::Gt => ">",
        BinaryOp::Ge => ">=",
        BinaryOp::In => "∈",
        BinaryOp::NotIn => "∉",
        BinaryOp::Union => "∪",
        BinaryOp::Diff => "\\",
        BinaryOp::Intersect => "∩",
        BinaryOp::RangeHalf => "..",
        BinaryOp::RangeClosed => "..=",
        BinaryOp::Add => "+",
        BinaryOp::Sub => "-",
        BinaryOp::Mul => "*",
        BinaryOp::Div => "/",
        BinaryOp::Mod => "%",
    }
}

fn fmt_unop(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::Not => "!",
        UnaryOp::Neg => "-",
        UnaryOp::Complement => "~",
        UnaryOp::DerefSet => "@",
        UnaryOp::Deref => "*",
        UnaryOp::CmpEq => "==",
        UnaryOp::CmpNe => "!=",
        UnaryOp::CmpLt => "<",
        UnaryOp::CmpLe => "<=",
        UnaryOp::CmpGt => ">",
        UnaryOp::CmpGe => ">=",
    }
}

fn fmt_guard(g: &GuardOp) -> String {
    match g {
        GuardOp::Belongs {
            val,
            set,
            stable_required,
            context,
        } => format!(
            "guard_belongs({}, {}, stable={}, {:?})",
            fmt_val(*val),
            fmt_val(*set),
            stable_required,
            context
        ),
        GuardOp::RequireSet { val } => format!("guard_set({})", fmt_val(*val)),
        GuardOp::RequireBool { val } => format!("guard_bool({})", fmt_val(*val)),
        GuardOp::Value { val } => format!("guard_value({})", fmt_val(*val)),
        GuardOp::HasField {
            obj,
            field,
            allow_trait,
            allow_enum,
        } => {
            format!(
                "guard_has_field({}, .{field}, allow_trait={allow_trait}, allow_enum={allow_enum})",
                fmt_val(*obj)
            )
        }
        GuardOp::CanDeref { val } => format!("guard_can_deref({})", fmt_val(*val)),
        GuardOp::CanIndex { base, index } => {
            format!("guard_can_index({}, {})", fmt_val(*base), fmt_val(*index))
        }
        GuardOp::ArithDomain { op, left, right } => format!(
            "guard_arith({}, {}, {})",
            fmt_binop(*op),
            fmt_val(*left),
            fmt_val(*right)
        ),
        GuardOp::Orderable { left, right } => {
            format!("guard_orderable({}, {})", fmt_val(*left), fmt_val(*right))
        }
        GuardOp::SeqIndex { base, index } => {
            format!("guard_seq_index({}, {})", fmt_val(*base), fmt_val(*index))
        }
        GuardOp::EnumSetItem {
            source,
            item,
            loop_id,
        } => format!(
            "guard_enum_set_item({}, {}, loop={})",
            fmt_val(*source),
            fmt_val(*item),
            fmt_val(*loop_id)
        ),
        GuardOp::PromiseBelongs { val, set } => {
            format!(
                "guard_promise_belongs({}, {})",
                fmt_val(*val),
                fmt_val(*set)
            )
        }
        GuardOp::Promise { cond } => format!("guard_promise({})", fmt_val(*cond)),
    }
}

fn fmt_op(op: &Op) -> String {
    match op {
        Op::Const(v) => format!("const {v}"),
        Op::NoValue => "no_value".to_string(),
        Op::LoadGlobal(name) => format!("load_global {name}"),
        Op::DefineGlobal {
            name,
            value,
            constraint,
            is_mut,
            is_final,
            is_pub,
        } => {
            let mut mods = Vec::new();
            if *is_pub {
                mods.push("pub");
            }
            if *is_final {
                mods.push("final");
            }
            if *is_mut {
                mods.push("mut");
            }
            let m = if mods.is_empty() {
                String::new()
            } else {
                format!("{} ", mods.join(" "))
            };
            match constraint {
                Some(c) => format!(
                    "define_global {m}{name}: {} = {}",
                    fmt_val(*c),
                    fmt_val(*value)
                ),
                None => format!("define_global {m}{name} = {}", fmt_val(*value)),
            }
        }
        Op::StoreGlobal { name, value } => format!("store_global {name} = {}", fmt_val(*value)),
        Op::CheckGlobalMut { name } => format!("check_global_mut {name}"),
        Op::Copy(v) => format!("copy {}", fmt_val(*v)),
        Op::Binary { op, left, right } => {
            format!("{} {} {}", fmt_val(*left), fmt_binop(*op), fmt_val(*right))
        }
        Op::Unary { op, operand } => format!("{}{}", fmt_unop(*op), fmt_val(*operand)),
        Op::GetField { obj, field } => format!("{}.{field}", fmt_val(*obj)),
        Op::Index { base, index } => format!("{}[{}]", fmt_val(*base), fmt_val(*index)),
        Op::MakeRecord(fields) => {
            let inner = fields
                .iter()
                .map(|(k, v)| format!("{k} = {}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("record {{ {inner} }}")
        }
        Op::UpdateRecord { base, overrides } => {
            let inner = overrides
                .iter()
                .map(|(k, v)| format!("{k} = {}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("record {{ ...{}, {inner} }}", fmt_val(*base))
        }
        Op::SetField { base, field, value } => {
            format!(
                "set_field({}.{field} = {})",
                fmt_val(*base),
                fmt_val(*value)
            )
        }
        Op::SetIndex { base, index, value } => {
            format!(
                "set_index({}[{}] = {})",
                fmt_val(*base),
                fmt_val(*index),
                fmt_val(*value)
            )
        }
        Op::MakeSeq(items) => format!("seq [{}]", fmt_vals(items)),
        Op::MakeEnumeratedSet(items) => format!("set {{{}}}", fmt_vals(items)),
        Op::MakeLabelSet(name) => format!("label .{name}"),
        Op::MakeEnum { symbols, .. } => format!("enum {{{}}}", symbols.join(", ")),
        Op::MakeTupleShape(items) => format!("has [{}]", fmt_vals(items)),
        Op::MakeShape { fields, predicate } => {
            let inner = fields
                .iter()
                .map(|(k, v)| format!("{k}: {}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            let pred = if predicate.is_some() { " | <pred>" } else { "" };
            format!("has {{ {inner}{pred} }}")
        }
        Op::MakePredicateSet { var, domain, .. } => match domain {
            Some(d) => format!("pred_set {{ {var}: {} | <pred> }}", fmt_val(*d)),
            None => format!("pred_set {{ {var} | <pred> }}"),
        },
        Op::MakeStruct {
            slots, predicate, ..
        } => {
            let inner = slots
                .iter()
                .map(|s| {
                    let pos = if s.is_pos { "pos " } else { "" };
                    match s.default {
                        Some(d) => format!(
                            "{pos}{}: {} = {}",
                            s.name,
                            fmt_val(s.constraint),
                            fmt_val(d)
                        ),
                        None => format!("{pos}{}: {}", s.name, fmt_val(s.constraint)),
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let pred = if predicate.is_some() { " | <pred>" } else { "" };
            format!("struct {{ {inner}{pred} }}")
        }
        Op::MakeTrait { def, captures, .. } => {
            let caps = captures
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("trait({}) [{caps}]", def.self_param)
        }
        Op::MakeParamSpace { params, predicate } => {
            let inner = params
                .iter()
                .map(|p| {
                    let pos = if p.is_pos { "pos " } else { "" };
                    let c = p
                        .constraint
                        .map(|v| format!(": {}", fmt_val(v)))
                        .unwrap_or_default();
                    let d = p
                        .default
                        .map(|v| format!(" = {}", fmt_val(v)))
                        .unwrap_or_default();
                    format!("{pos}{}{c}{d}", p.name)
                })
                .collect::<Vec<_>>()
                .join(", ");
            let pred = if predicate.is_some() { " | <pred>" } else { "" };
            format!("param_space ({inner}{pred})")
        }
        Op::MakeSignature {
            param_space,
            result,
        } => match result {
            Some(IrResultClause::Fixed(r)) => {
                format!("sig {} -> {}", fmt_val(*param_space), fmt_val(*r))
            }
            Some(IrResultClause::Dependent { .. }) => {
                format!("sig {} -> <dep>", fmt_val(*param_space))
            }
            None => format!("fn({})", fmt_val(*param_space)),
        },
        Op::MakeMutual { def, captures, .. } => {
            let names = def
                .entries
                .iter()
                .map(|e| e.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let caps = captures
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("mutual {{{names}}} [{caps}]")
        }
        Op::MakeClosure {
            origin, captures, ..
        } => {
            let caps = captures
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("closure {origin} [{caps}]")
        }
        Op::DynamicCall {
            callee,
            unnamed,
            named,
            belongs_range_receiver,
            pure_eval,
        } => {
            let mut parts: Vec<String> = unnamed.iter().map(|v| fmt_val(*v)).collect();
            for (k, v) in named {
                parts.push(format!("{k}={}", fmt_val(*v)));
            }
            let mut suffix = String::new();
            if let Some(recv) = belongs_range_receiver {
                suffix.push_str(&format!(" [belongs_range={}]", fmt_val(*recv)));
            }
            if *pure_eval {
                suffix.push_str(" [pure]");
            }
            format!(
                "dyn_call {}({}){suffix}",
                fmt_val(*callee),
                parts.join(", ")
            )
        }
        Op::SpreadCall {
            callee,
            base,
            overrides,
            belongs_range_receiver,
        } => {
            let mut parts = vec![format!("...{}", fmt_val(*base))];
            for (k, v) in overrides {
                parts.push(format!("{k}={}", fmt_val(*v)));
            }
            let suffix = match belongs_range_receiver {
                Some(recv) => format!(" [belongs_range={}]", fmt_val(*recv)),
                None => String::new(),
            };
            format!(
                "spread_call {}({}){suffix}",
                fmt_val(*callee),
                parts.join(", ")
            )
        }
        Op::EnumStart { source, check_set } => {
            format!("enum_start({}, check_set={check_set})", fmt_val(*source))
        }
        Op::EnumLive { cursor } => format!("enum_live({})", fmt_val(*cursor)),
        Op::EnumRead { cursor } => format!("enum_read({})", fmt_val(*cursor)),
        Op::EnumNext { cursor } => format!("enum_next({})", fmt_val(*cursor)),
        Op::ImplTrait {
            trait_val,
            target_val,
            entries,
        } => {
            let inner = entries
                .iter()
                .map(|(k, v)| format!("{k} = {}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "impl {} for {} {{ {inner} }}",
                fmt_val(*trait_val),
                fmt_val(*target_val)
            )
        }
        Op::CheckDecl { name } => format!("check_decl {name}"),
        Op::CheckLabel { label } => format!("check_label #{label}"),
        Op::StabilityPush => "stability_push".to_string(),
        Op::StabilityMergeTop => "stability_merge_top".to_string(),
        Op::StabilityMergeShortCircuit {
            rhs,
            keep_left_when,
        } => format!(
            "stability_merge_sc({}, keep_left_when={keep_left_when})",
            fmt_val(*rhs)
        ),
        Op::DirectCall {
            instance,
            captures,
            args,
        } => {
            format!(
                "direct_call I{}(caps=[{}], args=[{}])",
                instance.0,
                fmt_vals(captures),
                fmt_vals(args)
            )
        }
        Op::NativeCall { id, args } => {
            let parts = args
                .iter()
                .map(|(k, v)| format!("{k}={}", fmt_val(*v)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("native_call {}({parts})", id.name())
        }
        Op::Guard(g) => fmt_guard(g),
        Op::TrapError { message } => format!("trap_error {message:?}"),
        Op::Panic { message } => format!("panic {}", fmt_val(*message)),
        Op::RegistryBarrier => "registry_barrier".to_string(),
    }
}

fn fmt_block(out: &mut String, bb: &BasicBlock, constraints: Option<&[crate::model::Value]>) {
    let params = bb
        .params
        .iter()
        .map(|p| {
            let mut s = fmt_val(p.val);
            if let Some(name) = &p.name {
                let _ = write!(s, "({name})");
            }
            if let Some(dc) = p.declared_constraint {
                let _ = write!(s, " : {}", fmt_val(dc));
            }
            if let Some(cs) = constraints {
                if let Some(c) = cs.get(p.val.0 as usize) {
                    let _ = write!(s, " [∈ {c}]");
                }
            }
            s
        })
        .collect::<Vec<_>>()
        .join(", ");
    let hdr = if bb.is_loop_header {
        " [loop_header]"
    } else {
        ""
    };
    let _ = writeln!(out, "  bb{}({params}){hdr}:", bb.id.0);
    for inst in &bb.insts {
        match inst.result {
            Some(res) => {
                let c_note = constraints
                    .and_then(|cs| cs.get(res.0 as usize))
                    .map(|c| format!("   // ∈ {c}"))
                    .unwrap_or_default();
                let _ = writeln!(out, "    {} = {}{c_note}", fmt_val(res), fmt_op(&inst.op));
            }
            None => {
                let _ = writeln!(out, "    {}", fmt_op(&inst.op));
            }
        }
    }
    match &bb.term {
        Terminator::Jump { target, args } => {
            let _ = writeln!(out, "    jump bb{}({})", target.0, fmt_vals(args));
        }
        Terminator::Branch {
            cond,
            then_bb,
            then_args,
            else_bb,
            else_args,
        } => {
            let _ = writeln!(
                out,
                "    branch {} ? bb{}({}) : bb{}({})",
                fmt_val(*cond),
                then_bb.0,
                fmt_vals(then_args),
                else_bb.0,
                fmt_vals(else_args)
            );
        }
        Terminator::Return(Some(v)) => {
            let _ = writeln!(out, "    return {}", fmt_val(*v));
        }
        Terminator::Return(None) => {
            let _ = writeln!(out, "    return");
        }
        Terminator::Unreachable => {
            let _ = writeln!(out, "    unreachable");
        }
    }
}

pub fn dump_template(t: &Template) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "template T{} `{}` (captures=[{}], params=[{}]):",
        t.id.0,
        t.name,
        t.capture_names.join(", "),
        t.param_names.join(", ")
    );
    for bb in &t.blocks {
        fmt_block(&mut out, bb, None);
    }
    out
}

pub fn dump_instance(inst: &Instance) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "instance I{} (from T{} `{}`, mode={:?}, refined={}):",
        inst.id.0, inst.key.template.0, inst.name, inst.key.registry_mode, inst.refined
    );
    if inst.refined {
        let _ = writeln!(
            out,
            "  summary: result ∈ {}, produces_value={}, pure={}, terminating={}, error_guards={}, traps={}, promises={}, open_registry={}",
            inst.summary.result_constraint,
            inst.summary.produces_value,
            inst.summary.is_pure,
            inst.summary.is_terminating,
            inst.summary.remaining_error_guards,
            inst.summary.remaining_trap_errors,
            inst.summary.remaining_promises,
            inst.summary.relies_on_open_registry
        );
    }
    for bb in &inst.blocks {
        fmt_block(
            &mut out,
            bb,
            if inst.refined {
                Some(&inst.val_constraints)
            } else {
                None
            },
        );
    }
    out
}
